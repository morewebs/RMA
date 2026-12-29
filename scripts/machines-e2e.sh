#!/usr/bin/env bash
# Adds this computer to a stand-in Cloud over a real SSH server, and moves it
# between signed releases: daemon/crates/openremote-daemon/tests/e2e_machine_setup.rs
# says what is checked.
#
# It changes the computer it runs on (users, the SSH server, the SSH config of
# its user), so it only runs on a GitHub runner (.github/workflows/machines.yml).
#
#   scripts/machines-e2e.sh prepare   the releases and the SSH hosts
#   scripts/machines-e2e.sh run       the check itself
#   scripts/machines-e2e.sh logs      what RMA said, after a failure
set -euo pipefail

if [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "machines-e2e: this changes the computer it runs on, so it only runs on a GitHub runner" >&2
  exit 1
fi

repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$RUNNER_TEMP/machines"
exe=""
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) asset=openremote-daemon-linux-x86_64 sums=SHA256SUMS ;;
  Linux-aarch64) asset=openremote-daemon-linux-aarch64 sums=SHA256SUMS ;;
  Darwin-*) asset=openremote-daemon-macos-universal sums=SHA256SUMS-cli-macos-universal ;;
  MINGW*) asset=openremote-daemon-windows-x64.exe sums=SHA256SUMS-cli-windows-x64 exe=.exe ;;
  *) echo "machines-e2e: not a system RMA runs on" >&2; exit 1 ;;
esac
if [ -n "$exe" ]; then work="$(cygpath -m "$work")"; fi
releases="$work/releases"

# ---- a key of this run's own, and the releases it signs ----

signing_key() {
  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
  if [ ! -f "$work/update.key" ]; then
    node "$repo/node_modules/@tauri-apps/cli/tauri.js" signer generate --ci -w "$work/update.key" > /dev/null
  fi
  TAURI_SIGNING_PRIVATE_KEY="$(cat "$work/update.key")"
  RMA_UPDATE_KEY="$(cat "$work/update.key.pub")"
  export TAURI_SIGNING_PRIVATE_KEY RMA_UPDATE_KEY
}

release() {
  local version="$1" program="$2" folder="$releases/v$1"
  mkdir -p "$folder"
  cp "$program" "$folder/$asset"
  chmod 0755 "$folder/$asset"
  ( cd "$folder" && if command -v sha256sum > /dev/null; then sha256sum "$asset"; else shasum -a 256 "$asset"; fi > "$sums" )
  node "$repo/scripts/delta.mjs" sign --version "$version" "$folder/$asset"
}

make_releases() {
  signing_key
  local built="$repo/daemon/target/debug/openremote-daemon$exe"
  for version in 9.0.1 9.0.2; do
    ( cd "$repo/daemon" && RMA_RELEASE="$version" cargo build -p openremote-daemon --locked )
    release "$version" "$built"
  done
  # Says that it is 9.0.3, and ends when it is started.
  cat > "$work/broken.rs" <<'RUST'
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("openremote-daemon 9.0.3");
    } else {
        eprintln!("this release is broken");
        std::process::exit(1);
    }
}
RUST
  rustc -o "$work/broken$exe" "$work/broken.rs"
  release 9.0.3 "$work/broken$exe"
  # Signed, but as another release.
  cp -R "$releases/v9.0.2" "$releases/v9.0.4"
}

# ---- the SSH hosts ----

make_keys() {
  mkdir -p "$HOME/.ssh"
  chmod 700 "$HOME/.ssh"
  for name in id stranger other-host; do
    [ -f "$work/$name" ] || ssh-keygen -q -t ed25519 -N "" -C "" -f "$work/$name"
  done
}

ssh_config() {
  local me="$1" port="$2" root="$3"
  cat >> "$HOME/.ssh/config" <<CONFIG
Host box wrong-key moved plain-box
  HostName 127.0.0.1
  Port $port

Host box
  User "$me"

Host moved
  User "$me"
  HostKeyAlias moved.example

Host wrong-key
  User "$me"
  IdentityFile "$work/stranger"

Host plain-box
  User plain

Host nowhere
  HostName 127.0.0.1
  Port 9
$root
Host * !wrong-key
  IdentityFile "$work/id"

Host *
  IdentitiesOnly yes
CONFIG
  echo "moved.example $(cut -d' ' -f1,2 "$work/other-host.pub")" >> "$HOME/.ssh/known_hosts"
  chmod 600 "$HOME/.ssh/config" "$HOME/.ssh/known_hosts"
}

unix_hosts() {
  make_keys
  mkdir -p "$HOME/.ssh"
  cat "$work/id.pub" >> "$HOME/.ssh/authorized_keys"
  chmod 600 "$HOME/.ssh/authorized_keys"
  chmod go-w "$HOME"
  sudo mkdir -p /etc/ssh/sshd_config.d
  printf 'PasswordAuthentication no\nKbdInteractiveAuthentication no\nPermitRootLogin prohibit-password\n' |
    sudo tee /etc/ssh/sshd_config.d/00-machines.conf > /dev/null
  if [ "$(uname -s)" = Darwin ]; then
    sudo launchctl load -w /System/Library/LaunchDaemons/ssh.plist || true
    sudo launchctl kickstart -k system/com.openssh.sshd || true
    ssh_config "$(id -un)" 22 ""
  else
    command -v sshd > /dev/null || [ -x /usr/sbin/sshd ] || sudo apt-get install -y openssh-server
    sudo mkdir -p /root/.ssh /run/sshd
    sudo tee -a /root/.ssh/authorized_keys < "$work/id.pub" > /dev/null
    sudo chmod 700 /root/.ssh
    sudo chmod 600 /root/.ssh/authorized_keys
    # The runner's own folders are set for every user there. No server does that.
    sudo sed -i '/^XDG_/d' /etc/environment
    sudo useradd --create-home --shell /bin/bash plain
    # A user without a password is locked, and sshd lets nobody locked in.
    sudo usermod -p '*' plain
    sudo install -d -m 700 -o plain -g plain /home/plain/.ssh
    sudo install -m 600 -o plain -g plain "$work/id.pub" /home/plain/.ssh/authorized_keys
    sudo sshd -t
    sudo systemctl restart ssh
    ssh_config "$(id -un)" 22 "
Host root-box
  HostName 127.0.0.1
  User root
"
  fi
}

windows_hosts() {
  make_keys
  powershell -NoProfile -ExecutionPolicy Bypass -File "$repo/scripts/machines-e2e.ps1" -PublicKey "$work/id.pub"
  # ssh refuses a private key that others can read.
  for name in id stranger; do
    MSYS_NO_PATHCONV=1 icacls "$(cygpath -w "$work/$name")" /inheritance:r /grant:r "$USERNAME:F" > /dev/null
  done
  ssh_config "$USERNAME" 22 ""
}

fingerprints() {
  if [ -n "$exe" ]; then
    # Git Bash keeps the name as Windows spells it.
    cat "${PROGRAMDATA:-${ProgramData:-C:/ProgramData}}"/ssh/ssh_host_*_key.pub
  else
    cat /etc/ssh/ssh_host_*_key.pub
  fi | ssh-keygen -lf - | cut -d' ' -f2 | tr '\n' ' '
}

# ---- commands ----

case "${1:-}" in
  prepare)
    mkdir -p "$releases"
    make_releases
    if [ -n "$exe" ]; then windows_hosts; else unix_hosts; fi
    ;;
  run)
    signing_key
    unset TAURI_SIGNING_PRIVATE_KEY
    export OPENREMOTE_INSTALLERS=http://127.0.0.1:8931
    export OPENREMOTE_RELEASES="$OPENREMOTE_INSTALLERS/releases"
    export RMA_E2E_RELEASES="$releases"
    RMA_E2E_FINGERPRINTS="$(fingerprints)"
    export RMA_E2E_FINGERPRINTS
    # As the second release, so that nothing is built again for the check.
    export RMA_RELEASE=9.0.2
    cd "$repo/daemon"
    cargo test -p openremote-daemon --locked --test e2e_machine_setup -- --ignored --nocapture
    ;;
  logs)
    set +e
    if [ -n "$exe" ]; then
      powershell -NoProfile -Command 'Get-ScheduledTask "RMA Machine*" | ForEach-Object { $_; $_ | Get-ScheduledTaskInfo }; Get-ChildItem "$env:LOCALAPPDATA\RMA Machine" -Recurse -Depth 1; Get-Content "$env:LOCALAPPDATA\RMA Machine\log\*" -Tail 200; Get-WinEvent OpenSSH/Operational -MaxEvents 40 | Format-Table -Wrap TimeCreated, Message'
    else
      for home in "$HOME" /home/rma /home/plain; do
        root="$home/.local/share/openremote"
        sudo test -d "$root" || continue
        echo "== $root"
        sudo ls -la "$root" "$root/log"
        sudo sh -c "tail -n 200 '$root'/log/*; cat '$root/keep.json'"
      done
      command -v journalctl > /dev/null && sudo journalctl --no-pager -n 300 -u ssh -u systemd-logind -t openremote-daemon
      ps aux | grep '[o]penremote-daemon'
    fi
    true
    ;;
  *) echo "usage: scripts/machines-e2e.sh prepare|run|logs" >&2; exit 2 ;;
esac
