//! Linux child-process workload containment via `<data_dir>/runtime/child-env.sh`.
//!
//! When an agent runs builds or test suites on a shared VPS, a runaway compiler
//! or worker pool should be killed by the kernel before the daemon or harness
//! itself. Writing a small shell hook and pointing `BASH_ENV` and
//! `CLAUDE_ENV_FILE` at it sets `/proc/self/oom_score_adj` to `500` inside tool
//! subshells and caps `OMP_NUM_THREADS` / `PYTHON_CPU_COUNT` to the container's
//! Linux cgroup CPU quota (while keeping any lower explicit setting intact).

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use openremote_core::fsx;
use serde::{Deserialize, Serialize};

/// Default Linux OOM score adjustment applied to spawned tool subshells.
pub const DEFAULT_OOM_SCORE_ADJ: i16 = 500;

/// Lower bound for unprivileged positive OOM bias.
pub const MIN_OOM_SCORE_ADJ: i16 = 0;

/// Kernel maximum for `/proc/self/oom_score_adj`.
pub const MAX_OOM_SCORE_ADJ: i16 = 1000;

/// Relative path under the daemon's data directory where the script lives.
pub const SCRIPT_RELATIVE_PATH: &str = "runtime/child-env.sh";

/// Environment variables injected into spawned harnesses to source the hook.
pub const CHILD_ENV_KEYS: [&str; 2] = ["BASH_ENV", "CLAUDE_ENV_FILE"];

/// Settings rendered into `child-env.sh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinuxGuardConfig {
    /// Positive OOM bias (`0..=1000`). Higher dies earlier under memory pressure.
    pub oom_score_adj: i16,
    /// Whether to inspect cgroup v2 (`cpu.max`) / v1 (`cpu.cfs_quota_us`) and
    /// cap `OMP_NUM_THREADS` and `PYTHON_CPU_COUNT`.
    pub cap_threads_to_cgroup: bool,
    /// Optional explicit upper bound on threads (`>= 1`), combined with the
    /// cgroup quota by taking the minimum when both apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_threads_override: Option<u32>,
}

impl Default for LinuxGuardConfig {
    fn default() -> Self {
        Self {
            oom_score_adj: DEFAULT_OOM_SCORE_ADJ,
            cap_threads_to_cgroup: true,
            max_threads_override: None,
        }
    }
}

impl LinuxGuardConfig {
    /// Returns a copy with `oom_score_adj` clamped to `0..=1000` and any zero
    /// thread override normalized to `Some(1)`.
    pub fn sanitized(self) -> Self {
        Self {
            oom_score_adj: self
                .oom_score_adj
                .clamp(MIN_OOM_SCORE_ADJ, MAX_OOM_SCORE_ADJ),
            cap_threads_to_cgroup: self.cap_threads_to_cgroup,
            max_threads_override: self.max_threads_override.map(|n| n.max(1)),
        }
    }
}

/// Canonical path to `child-env.sh` inside `data_dir`.
pub fn script_path(data_dir: &Path) -> PathBuf {
    data_dir.join("runtime").join("child-env.sh")
}

/// Renders the POSIX-compatible `child-env.sh` helper using LF line endings on
/// every host OS. The script never calls `exit`, so sourcing it cannot abort a
/// tool subshell when `/proc` or `/sys/fs/cgroup` is read-only or absent.
pub fn render_child_env_script(config: LinuxGuardConfig) -> String {
    let cfg = config.sanitized();
    let mut script = String::new();
    script.push_str("#!/bin/sh\n");
    script.push_str("# Managed by OpenRemote: keep child tool runs from exhausting the host.\n");
    script.push_str("# Sourced via BASH_ENV and CLAUDE_ENV_FILE; never exits the caller shell.\n");
    script.push_str(&format!(
        "if [ -w /proc/self/oom_score_adj ]; then\n  printf '%s\\n' '{}' > /proc/self/oom_score_adj 2>/dev/null || true\nfi\n",
        cfg.oom_score_adj
    ));

    if cfg.cap_threads_to_cgroup || cfg.max_threads_override.is_some() {
        script.push_str("_or_cap=''\n");
        if cfg.cap_threads_to_cgroup {
            script.push_str(
                "if [ -r /sys/fs/cgroup/cpu.max ]; then\n\
  read -r _or_quota _or_period < /sys/fs/cgroup/cpu.max 2>/dev/null || true\n\
  case \"$_or_quota:$_or_period\" in\n\
    ''|max:*|*:|:*|*[!0-9:]*) ;;\n\
    *)\n\
      if [ \"$_or_quota\" -gt 0 ] 2>/dev/null && [ \"$_or_period\" -gt 0 ] 2>/dev/null; then\n\
        _or_cap=$(( (_or_quota + _or_period - 1) / _or_period ))\n\
      fi\n\
      ;;\n\
  esac\n\
elif [ -r /sys/fs/cgroup/cpu/cpu.cfs_quota_us ] && [ -r /sys/fs/cgroup/cpu/cpu.cfs_period_us ]; then\n\
  read -r _or_quota < /sys/fs/cgroup/cpu/cpu.cfs_quota_us 2>/dev/null || true\n\
  read -r _or_period < /sys/fs/cgroup/cpu/cpu.cfs_period_us 2>/dev/null || true\n\
  case \"$_or_quota:$_or_period\" in\n\
    ''|*:|:*|*[!0-9:]*) ;;\n\
    *)\n\
      if [ \"$_or_quota\" -gt 0 ] 2>/dev/null && [ \"$_or_period\" -gt 0 ] 2>/dev/null; then\n\
        _or_cap=$(( (_or_quota + _or_period - 1) / _or_period ))\n\
      fi\n\
      ;;\n\
  esac\n\
fi\n",
            );
        }
        if let Some(limit) = cfg.max_threads_override {
            script.push_str(&format!(
                "if [ -z \"$_or_cap\" ] || [ \"$_or_cap\" -gt {limit} ] 2>/dev/null; then\n  _or_cap={limit}\nfi\n"
            ));
        }
        script.push_str(
            "if [ -n \"$_or_cap\" ] && [ \"$_or_cap\" -ge 1 ] 2>/dev/null; then\n\
  case \"${OMP_NUM_THREADS:-}\" in\n\
    ''|*[!0-9]*) export OMP_NUM_THREADS=\"$_or_cap\" ;;\n\
    *) if [ \"$OMP_NUM_THREADS\" -gt \"$_or_cap\" ] 2>/dev/null; then export OMP_NUM_THREADS=\"$_or_cap\"; fi ;;\n\
  esac\n\
  case \"${PYTHON_CPU_COUNT:-}\" in\n\
    ''|*[!0-9]*) export PYTHON_CPU_COUNT=\"$_or_cap\" ;;\n\
    *) if [ \"$PYTHON_CPU_COUNT\" -gt \"$_or_cap\" ] 2>/dev/null; then export PYTHON_CPU_COUNT=\"$_or_cap\"; fi ;;\n\
  esac\n\
fi\n\
unset _or_cap _or_quota _or_period\n",
        );
    }

    script
}

/// Ensures `<data_dir>/runtime/child-env.sh` exists with the rendered content
/// and owner-only executable permissions (`0o700` on Unix). Avoids rewriting
/// when identical bytes are already on disk.
pub fn ensure_child_env_script(
    data_dir: &Path,
    config: LinuxGuardConfig,
) -> std::io::Result<PathBuf> {
    let path = script_path(data_dir);
    if let Some(parent) = path.parent() {
        fsx::create_private_dir(parent)?;
    }
    let rendered = render_child_env_script(config);
    let desired = rendered.as_bytes();

    let unchanged = match fs::read(&path) {
        Ok(existing) => existing == desired,
        Err(_) => false,
    };
    if !unchanged {
        fsx::write_private(&path, desired)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }

    Ok(path)
}

/// Environment variable pairs instructing bash and Claude tool subshells to
/// source `script_path`. Always returns the pairs so callers and tests on any
/// platform can inspect the exact contract.
pub fn env_vars_for_child(script_path: &Path) -> Vec<(&'static str, OsString)> {
    let value = script_path.as_os_str().to_owned();
    CHILD_ENV_KEYS
        .iter()
        .map(|&key| (key, value.clone()))
        .collect()
}

/// Like `env_vars_for_child`, returning pairs only on Linux so Windows and
/// macOS spawns never inherit a Linux `/proc` shell hook.
pub fn env_vars_for_host(script_path: &Path) -> Vec<(&'static str, OsString)> {
    #[cfg(target_os = "linux")]
    {
        env_vars_for_child(script_path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = script_path;
        Vec::new()
    }
}

/// Parses cgroup v2 `/sys/fs/cgroup/cpu.max` (`"<quota|max> <period>"`) into a
/// whole-CPU ceiling (`>= 1`), matching the shell hook's arithmetic.
pub fn parse_cgroup_v2_cpu_max(content: &str) -> Option<u32> {
    let mut parts = content.split_whitespace();
    let quota_str = parts.next()?;
    let period_str = parts.next()?;
    if quota_str == "max" {
        return None;
    }
    let quota: u64 = quota_str.parse().ok()?;
    let period: u64 = period_str.parse().ok()?;
    ceil_cpu_quota(quota, period)
}

/// Parses cgroup v1 `cpu.cfs_quota_us` and `cpu.cfs_period_us` into a whole-CPU
/// ceiling (`>= 1`). Negative or zero quotas mean unlimited and return `None`.
pub fn parse_cgroup_v1_quota(quota_content: &str, period_content: &str) -> Option<u32> {
    let quota: i64 = quota_content.trim().parse().ok()?;
    let period: i64 = period_content.trim().parse().ok()?;
    if quota <= 0 || period <= 0 {
        return None;
    }
    ceil_cpu_quota(quota as u64, period as u64)
}

fn ceil_cpu_quota(quota: u64, period: u64) -> Option<u32> {
    if quota == 0 || period == 0 {
        return None;
    }
    let cpus = quota.saturating_add(period - 1) / period;
    Some(u32::try_from(cpus.max(1)).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "or-linux-guard-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn script_uses_lf_sets_oom_500_and_never_calls_exit() {
        let rendered = render_child_env_script(LinuxGuardConfig::default());
        assert!(rendered.starts_with("#!/bin/sh\n"));
        assert!(!rendered.contains('\r'));
        assert!(rendered.contains("'500' > /proc/self/oom_score_adj"));
        assert!(rendered.contains("/sys/fs/cgroup/cpu.max"));
        assert!(rendered.contains("/sys/fs/cgroup/cpu/cpu.cfs_quota_us"));
        assert!(rendered.contains("export OMP_NUM_THREADS=\"$_or_cap\""));
        assert!(rendered.contains("export PYTHON_CPU_COUNT=\"$_or_cap\""));
        assert!(!rendered.contains("\nexit "));
        assert!(!rendered.contains("; exit"));
    }

    #[test]
    fn config_sanitizes_oom_and_zero_thread_override() {
        let cfg = LinuxGuardConfig {
            oom_score_adj: -500,
            cap_threads_to_cgroup: false,
            max_threads_override: Some(0),
        }
        .sanitized();
        assert_eq!(cfg.oom_score_adj, 0);
        assert_eq!(cfg.max_threads_override, Some(1));

        let high = LinuxGuardConfig {
            oom_score_adj: 5000,
            ..LinuxGuardConfig::default()
        }
        .sanitized();
        assert_eq!(high.oom_score_adj, 1000);

        let rendered = render_child_env_script(cfg);
        assert!(rendered.contains("'0' > /proc/self/oom_score_adj"));
        assert!(!rendered.contains("/sys/fs/cgroup/cpu.max"));
        assert!(rendered.contains("_or_cap=1"));
    }

    #[test]
    fn ensure_script_creates_updates_and_builds_env_vars() {
        let dir = unique_temp_dir("write");
        let path = ensure_child_env_script(&dir, LinuxGuardConfig::default()).unwrap();
        assert_eq!(path, dir.join("runtime").join("child-env.sh"));
        let first = fs::read_to_string(&path).unwrap();
        assert!(first.contains("'500'"));

        // Second call with identical config stays valid and idempotent.
        let again = ensure_child_env_script(&dir, LinuxGuardConfig::default()).unwrap();
        assert_eq!(again, path);
        assert_eq!(fs::read_to_string(&path).unwrap(), first);

        // Changing config replaces the file atomically.
        let custom = LinuxGuardConfig {
            oom_score_adj: 750,
            cap_threads_to_cgroup: true,
            max_threads_override: Some(4),
        };
        ensure_child_env_script(&dir, custom).unwrap();
        let updated = fs::read_to_string(&path).unwrap();
        assert!(updated.contains("'750'"));
        assert!(updated.contains("_or_cap=4"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }

        let env = env_vars_for_child(&path);
        assert_eq!(env.len(), 2);
        assert_eq!(env[0], ("BASH_ENV", path.as_os_str().to_owned()));
        assert_eq!(env[1], ("CLAUDE_ENV_FILE", path.as_os_str().to_owned()));

        let host_env = env_vars_for_host(&path);
        #[cfg(target_os = "linux")]
        assert_eq!(host_env, env);
        #[cfg(not(target_os = "linux"))]
        assert!(host_env.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_cgroup_v2_and_v1_quotas() {
        assert_eq!(parse_cgroup_v2_cpu_max("max 100000\n"), None);
        assert_eq!(parse_cgroup_v2_cpu_max("200000 100000\n"), Some(2));
        assert_eq!(parse_cgroup_v2_cpu_max("150000 100000\n"), Some(2));
        assert_eq!(parse_cgroup_v2_cpu_max("50000 100000\n"), Some(1));
        assert_eq!(parse_cgroup_v2_cpu_max("0 100000\n"), None);
        assert_eq!(parse_cgroup_v2_cpu_max("garbage"), None);

        assert_eq!(parse_cgroup_v1_quota("-1\n", "100000\n"), None);
        assert_eq!(parse_cgroup_v1_quota("0", "100000"), None);
        assert_eq!(parse_cgroup_v1_quota("400000", "100000"), Some(4));
        assert_eq!(parse_cgroup_v1_quota("250000", "100000"), Some(3));
        assert_eq!(parse_cgroup_v1_quota("25000", "100000"), Some(1));
    }
}
