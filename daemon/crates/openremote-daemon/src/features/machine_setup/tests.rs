use std::path::Path;

use super::flow::{System, installed};
use super::hosts::{Host, SshFolder};
use super::ssh::{HostKey, Keys, Outcome, Target, Trouble, args_for_test, trouble};
use super::*;

fn folder(files: &[(&str, &str)]) -> (tempfile::TempDir, SshFolder) {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".ssh");
    std::fs::create_dir_all(dir.join("config.d")).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    (home, SshFolder::new(dir))
}

fn names(hosts: &[Host]) -> Vec<(&str, &str)> {
    hosts
        .iter()
        .map(|host| (host.name.as_str(), host.address.as_str()))
        .collect()
}

#[test]
fn the_config_gives_names_users_and_ports_the_way_ssh_reads_them() {
    let (_home, folder) = folder(&[
        (
            "config",
            "# mine\nInclude config.d/*.conf\nInclude missing\n\n\
             Host web web2 *.internal !old\n  HostName %h.example.com\n  User deploy\n\
             Host=nas\n\tHostName = \"192.168.1.20\"\n\tPort 2222\n  IdentityFile ~/.ssh/nas\n\
             Host github.com\n  User git\n\
             Host code\n  HostName gitlab.com\n\
             Host six\n  HostName fe80::1\n  Port 2200\n\
             Match exec \"touch /tmp/ran\"\n  User nobody\n\
             Host bad;name -oProxyCommand=x\n\
             Host *\n  User me\n  Port 22\n",
        ),
        ("config.d/work.conf", "Host work\n  HostName 10.0.0.5\n"),
        ("config.d/notes.txt", "Host never\n"),
    ]);
    assert_eq!(
        names(&folder.hosts().unwrap()),
        [
            ("work", "me@10.0.0.5"),
            ("web", "deploy@web.example.com"),
            ("web2", "deploy@web2.example.com"),
            ("nas", "me@192.168.1.20:2222"),
            ("six", "me@[fe80::1]:2200"),
        ]
    );
}

#[test]
fn a_config_that_includes_itself_ends() {
    let (_home, folder) = folder(&[("config", "Include config\nHost web\n")]);
    assert_eq!(names(&folder.hosts().unwrap()), [("web", "web")]);
}

#[test]
fn no_config_is_no_hosts() {
    let (_home, folder) = folder(&[]);
    assert!(folder.hosts().unwrap().is_empty());
}

/// The user's rule: nothing of their SSH setup is read before they press the
/// button for it, and then no key.
#[tokio::test]
async fn nothing_in_the_ssh_folder_is_opened_before_the_hosts_are_asked_for() {
    let (home, _) = folder(&[
        (
            "config",
            "Include config.d/work\nHost web\n  IdentityFile ~/.ssh/id_ed25519\n",
        ),
        ("config.d/work", "Host work\n"),
        ("id_ed25519", "a private key"),
        ("known_hosts", ""),
    ]);
    let dir = home.path().join(".ssh");
    let setup = Arc::new(Setup::new(Some(dir.clone()), Box::new(|| None)));
    let opened = || {
        setup
            .folder
            .as_ref()
            .unwrap()
            .opened
            .lock()
            .unwrap()
            .clone()
    };

    assert_eq!(
        list(Extension(Arc::clone(&setup))).await.status(),
        StatusCode::OK
    );
    assert!(opened().is_empty(), "{:?}", opened());

    let answer = read_hosts(Extension(Arc::clone(&setup))).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(
        opened(),
        [dir.join("config"), dir.join("config.d").join("work")]
    );
    let list = list(Extension(Arc::clone(&setup))).await;
    let body = axum::body::to_bytes(list.into_body(), 10_000)
        .await
        .unwrap();
    assert_eq!(&body[..], br#"{"runs":[]}"#, "the hosts are not kept");
}

#[test]
fn a_confirmed_key_is_added_on_a_line_of_its_own() {
    let (home, folder) = folder(&[("known_hosts", "a ssh-ed25519 AAAA")]);
    folder.remember("b ssh-ed25519 BBBB\n").unwrap();
    folder.remember("c ssh-ed25519 CCCC").unwrap();
    assert_eq!(
        std::fs::read_to_string(home.path().join(".ssh/known_hosts")).unwrap(),
        "a ssh-ed25519 AAAA\nb ssh-ed25519 BBBB\nc ssh-ed25519 CCCC\n"
    );
}

#[test]
fn an_address_can_only_be_an_address() {
    for (said, tail) in [
        ("web", &["--", "web", "true"][..]),
        ("me@web.example", &["--", "me@web.example", "true"]),
        ("me@web:2222", &["-p", "2222", "--", "me@web", "true"]),
        (
            "ssh://me@web:2222/",
            &["-p", "2222", "--", "me@web", "true"],
        ),
        (
            "me@[fe80::1%eth0]:22",
            &["-p", "22", "--", "me@fe80::1%eth0", "true"],
        ),
        ("fe80::1", &["--", "fe80::1", "true"]),
        ("CORP\\me@win", &["--", "CORP\\me@win", "true"]),
    ] {
        let target = Target::read(said).unwrap_or_else(|| panic!("{said}"));
        let args = args_for_test(&target, &Keys::Known { confirmed: None });
        assert!(
            args.ends_with(&tail.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
            "{args:?}"
        );
    }
    for said in [
        "",
        "-oProxyCommand=x",
        "me@-oProxyCommand=x",
        "-me@web",
        "web;reboot",
        "we b",
        "$(id)",
        "web`id`",
        "a|b",
        "web:0",
        "web:port",
        "[web]",
        "me@",
        "web\nx",
        "web'",
        "a/b",
        "*",
    ] {
        assert_eq!(Target::read(said), None, "{said:?}");
    }
}

#[test]
fn a_host_key_is_always_checked_and_a_look_never_signs_in() {
    let web = Target::read("web").unwrap();
    let file = Path::new("/tmp/a folder/known_hosts");
    let has = |keys: Keys, said: &str| args_for_test(&web, &keys).iter().any(|arg| arg == said);
    for confirmed in [None, Some(file)] {
        assert!(has(Keys::Known { confirmed }, "StrictHostKeyChecking=yes"));
        assert!(has(Keys::Known { confirmed }, "BatchMode=yes"));
    }
    assert!(has(
        Keys::Known {
            confirmed: Some(file)
        },
        "UserKnownHostsFile=\"/tmp/a folder/known_hosts\" ~/.ssh/known_hosts"
    ));
    for said in [
        "UserKnownHostsFile=\"/tmp/a folder/known_hosts\"",
        "PreferredAuthentications=none",
        "PubkeyAuthentication=no",
        "IdentityAgent=none",
    ] {
        assert!(has(Keys::Look { into: file }, said), "{said}");
    }
}

#[test]
fn what_ssh_says_is_told_apart() {
    for (said, want) in [
        (
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key for web has changed\nHost key verification failed.",
            Trouble::KeyChanged,
        ),
        (
            "No ED25519 host key is known for web and you have requested strict checking.\nHost key verification failed.",
            Trouble::UnknownKey,
        ),
        ("me@web: Permission denied (publickey).", Trouble::Refused),
        (
            "me@web: Permission denied (publickey,password).",
            Trouble::Password,
        ),
        (
            "me@web: Permission denied (publickey,keyboard-interactive).",
            Trouble::Password,
        ),
        (
            "Received disconnect: Too many authentication failures",
            Trouble::Refused,
        ),
        (
            "ssh: connect to host web port 22: Connection refused",
            Trouble::Unreachable,
        ),
        (
            "ssh: Could not resolve hostname web: Name or service not known",
            Trouble::Unreachable,
        ),
        ("Bad configuration option: x", Trouble::Other),
    ] {
        assert_eq!(trouble(said), want, "{said}");
    }
}

#[test]
fn a_key_is_shown_the_way_ssh_keygen_shows_it() {
    // GitHub publishes this key and its fingerprint.
    let key = HostKey::read(
        "# new\ngithub.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    )
    .unwrap();
    assert_eq!(key.kind, "ed25519");
    assert_eq!(
        key.fingerprint,
        "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"
    );
    assert_eq!(HostKey::read(""), None);
}

#[test]
fn a_system_is_known_by_what_it_calls_itself() {
    let read = |said: &str| System::from_uname(said).map(|found| found.map_err(|e| e.problem));
    assert_eq!(read("Welcome!\nLinux aarch64\n"), Some(Ok(System::Linux)));
    assert_eq!(read("Darwin arm64"), Some(Ok(System::Mac)));
    assert_eq!(
        read("MINGW64_NT-10.0-26100 x86_64"),
        Some(Ok(System::Windows))
    );
    assert_eq!(read("Linux armv7l"), Some(Err(Some(Problem::Unsupported))));
    assert_eq!(read("FreeBSD amd64"), Some(Err(Some(Problem::Unsupported))));
    assert_eq!(read(""), None);
    assert_eq!(read("The term 'uname' is not recognized"), None);
}

#[test]
fn what_a_host_runs_quotes_every_value() {
    let installer = account::Installer {
        from: "https://rma.sh/".into(),
        environment: vec![("OPENREMOTE_CLOUD_API", "https://a.example/it's".into())],
    };
    let unix = System::Linux.script("mwe_1", &installer);
    assert!(
        unix.starts_with("RMA_CODE='mwe_1'; export RMA_CODE\n"),
        "{unix}"
    );
    assert!(
        unix.contains(r"OPENREMOTE_CLOUD_API='https://a.example/it'\''s'"),
        "{unix}"
    );
    assert!(
        unix.contains("curl -fsSL 'https://rma.sh/install.sh'"),
        "{unix}"
    );
    let windows = System::Windows.script("mwe_1", &installer);
    assert!(windows.starts_with("$env:RMA_CODE='mwe_1'; "), "{windows}");
    assert!(
        windows.contains("$env:OPENREMOTE_CLOUD_API='https://a.example/it''s'"),
        "{windows}"
    );
    assert_eq!(windows.lines().count(), 1, "PowerShell reads line by line");
}

#[test]
fn an_installer_is_believed_only_with_a_device() {
    let end = |code: i32, stdout: &str| {
        installed(&Outcome {
            code: Some(code),
            stdout: stdout.into(),
            stderr: "noise\nrma: the reason\n".into(),
        })
    };
    let id = "0197f3a0-0000-7000-8000-000000000001";
    let device = DeviceId::parse(id).unwrap();
    assert_eq!(end(0, &format!("RMA_DEVICE={id}\n")), Ok((device, false)));
    let before = format!("RMA_JOINED=before\r\nRMA_DEVICE={id}\r\n");
    assert_eq!(end(0, &before), Ok((device, true)));
    assert!(end(0, "Done").is_err());
    for (code, problem) in [
        (10, Some(Problem::Unsupported)),
        (11, Some(Problem::Sudo)),
        (12, Some(Problem::NotRunning)),
        (13, None),
        (90, None),
        (1, None),
    ] {
        let why = end(code, "").unwrap_err();
        assert_eq!(
            (why.problem, why.detail.as_deref()),
            (problem, Some("the reason"))
        );
        assert_eq!(why.message.is_some(), problem.is_none(), "{code}");
    }
}

#[cfg(unix)]
mod with_a_host {
    use std::time::Duration;

    use futures_util::future::BoxFuture;

    use super::super::account::{Account, Installer, Seen};
    use super::*;

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);

    impl Account for Fake {
        fn code(&self, platform: &'static str) -> BoxFuture<'_, Result<String, String>> {
            self.0.lock().unwrap().push(format!("code {platform}"));
            Box::pin(async { Ok("mwe_code".into()) })
        }
        fn installer(&self) -> Installer {
            Installer {
                from: "https://rma.sh".into(),
                environment: Vec::new(),
            }
        }
        fn seen(&self, _: DeviceId) -> Seen {
            Seen::Online
        }
        fn install<'a>(&'a self, _: DeviceId, app: &'a str) -> BoxFuture<'a, Result<(), String>> {
            self.0.lock().unwrap().push(format!("install {app}"));
            Box::pin(async { Err("it has no room".into()) })
        }
    }

    struct Bench {
        home: tempfile::TempDir,
        setup: Arc<Setup>,
        fake: Arc<Fake>,
        account: Arc<dyn Account>,
    }

    fn bench() -> Bench {
        let home = tempfile::tempdir().unwrap();
        let ssh = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/features/machine_setup/fake-ssh.sh"
        );
        let setup = Setup::new(
            Some(home.path().join(".ssh")),
            Box::new(move || Some(ssh.into())),
        );
        let fake = Arc::new(Fake::default());
        Bench {
            home,
            setup: Arc::new(setup),
            account: Arc::clone(&fake) as Arc<dyn Account>,
            fake,
        }
    }

    impl Bench {
        fn begin(&self, hosts: &[&str]) {
            let hosts = hosts.iter().map(|host| host.to_string()).collect();
            begin(&self.setup, &self.account, hosts, &["claude".to_string()]);
        }

        async fn settled(&self, host: &str) -> Run {
            for _ in 0..400 {
                let runs = self.setup.runs().clone();
                let run = runs.into_iter().find(|run| run.host == host).unwrap();
                if matches!(run.state, Step::Ready | Step::Failed | Step::ConfirmHost) {
                    return run;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("{host} did not settle");
        }
    }

    #[tokio::test]
    async fn each_host_ends_its_own_way_and_only_what_is_reached_gets_a_code() {
        let bench = bench();
        let ends = [
            ("password.example", Problem::Password),
            ("refused.example", Problem::Refused),
            ("away.example", Problem::Unreachable),
            ("old.example", Problem::Unsupported),
            ("sudo.example", Problem::Sudo),
        ];
        let mut hosts: Vec<&str> = ends.iter().map(|(host, _)| *host).collect();
        hosts.push("web.example");
        bench.begin(&hosts);
        for (host, problem) in ends {
            let run = bench.settled(host).await;
            assert_eq!(
                (run.state, run.problem),
                (Step::Failed, Some(problem)),
                "{host}"
            );
        }
        let web = bench.settled("web.example").await;
        // An App that did not install does not undo the machine.
        assert_eq!(web.state, Step::Ready);
        assert!(web.device_id.is_some());
        let mut asked = bench.fake.0.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, ["code linux", "code linux", "install claude"]);
        let opened = bench
            .setup
            .folder
            .as_ref()
            .unwrap()
            .opened
            .lock()
            .unwrap()
            .clone();
        assert!(
            opened.is_empty(),
            "only ssh reads the user's SSH files: {opened:?}"
        );
    }

    #[tokio::test]
    async fn a_new_host_waits_for_the_users_word_on_its_key() {
        let bench = bench();
        bench.begin(&["new.example"]);
        let run = bench.settled("new.example").await;
        assert_eq!(run.state, Step::ConfirmHost);
        assert_eq!(run.key_type.as_deref(), Some("ed25519"));
        let known = bench.home.path().join(".ssh/known_hosts");
        assert!(!known.exists(), "nothing is kept before the user says so");
        assert!(bench.fake.0.lock().unwrap().is_empty());

        let say = |fingerprint: String| confirm(&bench.setup, &bench.account, run.id, &fingerprint);
        assert_eq!(say("SHA256:other".into()).status(), StatusCode::CONFLICT);
        assert_eq!(
            say(run.fingerprint.clone().unwrap()).status(),
            StatusCode::OK
        );
        assert_eq!(bench.settled("new.example").await.state, Step::Ready);
        let kept = std::fs::read_to_string(known).unwrap();
        assert!(kept.starts_with("new.example ssh-ed25519 "), "{kept}");
    }

    #[tokio::test]
    async fn one_that_is_cancelled_is_gone_and_stays_gone() {
        let bench = bench();
        bench.begin(&["slow.example", "web.example"]);
        let slow = bench.setup.runs()[0].id;
        assert_eq!(
            cancel(Extension(Arc::clone(&bench.setup)), AxumPath(slow))
                .await
                .status(),
            StatusCode::OK
        );
        bench.settled("web.example").await;
        let left: Vec<String> = bench
            .setup
            .runs()
            .iter()
            .map(|run| run.host.clone())
            .collect();
        assert_eq!(left, ["web.example"]);
        // A new start takes the finished one off.
        bench.begin(&["refused.example"]);
        assert_eq!(bench.setup.runs().len(), 1);
    }
}
