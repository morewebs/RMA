use std::path::{Path, PathBuf};

use openremote_core::{
    ChatMessage, Event, EventPayload, ImageRef, MessageRole, SessionId, TitleSource,
};

use super::arrive::usual_home;
use super::parcel::{self, Chat, Manifest, Picture, Work};
use super::repo::{self, How, folder_name, is_address, without_password};
use super::{Moves, history};

fn message(turn: u64, role: MessageRole, text: &str) -> EventPayload {
    let message = ChatMessage {
        id: format!("{turn}-{text}"),
        turn,
        role,
        text: text.into(),
        origin: None,
        by: None,
        images: Vec::new(),
        media: Vec::new(),
    };
    EventPayload::MessageAdded { message }
}

fn delta(turn: u64, text: &str) -> EventPayload {
    let text = text.into();
    EventPayload::MessageDelta { turn, text }
}

fn at_once(payloads: Vec<EventPayload>) -> Vec<Event> {
    let session_id = SessionId::new();
    let events = payloads.into_iter().enumerate();
    events
        .map(|(n, payload)| Event {
            seq: n as u64 + 1,
            session_id,
            at: Some(1000 + n as i64),
            actor_device_id: None,
            payload,
        })
        .collect()
}

fn words(events: &[history::Dated]) -> Vec<(Option<i64>, String)> {
    let said = events.iter().filter_map(|(at, payload)| match payload {
        EventPayload::MessageAdded { message } => Some((*at, message.text.clone())),
        _ => None,
    });
    said.collect()
}

#[test]
fn a_reply_that_was_only_streamed_goes_along_whole() {
    let sent = history::of(at_once(vec![
        message(1, MessageRole::User, "one"),
        delta(1, "Hel"),
        delta(1, "lo"),
        message(1, MessageRole::Assistant, "Hello"),
        message(2, MessageRole::User, "two"),
        delta(2, "It broke "),
        delta(2, "off"),
        message(3, MessageRole::User, "three"),
    ]));
    assert_eq!(
        words(&sent),
        [
            (Some(1000), "one".into()),
            (Some(1003), "Hello".into()),
            (Some(1004), "two".into()),
            (Some(1005), "It broke off".into()),
            (Some(1007), "three".into()),
        ]
    );
}

fn manifest(work: Option<Work>, pictures: Vec<Picture>) -> Manifest {
    Manifest {
        chat: Chat {
            id: SessionId::new(),
            harness: "claude".into(),
            model: Some("opus".into()),
            effort: None,
            permission_mode: None,
            fast: false,
            title: Some("Fix the tax".into()),
            title_source: Some(TitleSource::User),
            created_at: 1000,
            last_prompt_at: Some(1004),
            next_turn: 4,
        },
        from: "desk".into(),
        work,
        history: 0,
        pictures,
    }
}

#[test]
fn a_parcel_comes_out_as_it_went_in_and_a_damaged_one_does_not() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("chat.parcel");
    let bytes = b"not really a picture".to_vec();
    let (size, sha) = {
        std::fs::write(&path, &bytes).unwrap();
        parcel::measure(&path).unwrap()
    };
    let events = history::of(at_once(vec![message(1, MessageRole::User, "hi")]));
    let mime = "image/png".to_string();
    let mut sent = manifest(None, vec![Picture { sha, mime, size }]);
    parcel::write(&path, &mut sent, &events, |_| Ok(Some(bytes.clone()))).unwrap();

    let mut kept = Vec::new();
    let opened = parcel::open(&path, |_, bytes| {
        kept.push(bytes.to_vec());
        Ok(())
    });
    let opened = opened.unwrap();
    assert_eq!(kept, [bytes]);
    assert_eq!(opened.manifest.chat.title.as_deref(), Some("Fix the tax"));
    assert_eq!(words(&opened.events), [(Some(1000), "hi".into())]);

    let mut whole = std::fs::read(&path).unwrap();
    *whole.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &whole).unwrap();
    assert!(parcel::open(&path, |_, _| Ok(())).is_err());
    std::fs::write(&path, b"something else entirely").unwrap();
    assert!(parcel::open(&path, |_, _| Ok(())).is_err());
}

#[test]
fn pictures_are_named_once() {
    let mut said = message(1, MessageRole::User, "look");
    if let EventPayload::MessageAdded { message } = &mut said {
        let picture = |blob: &str| ImageRef {
            blob: blob.into(),
            mime: "image/png".into(),
        };
        message.images = vec![picture("a"), picture("b"), picture("a")];
    }
    let names: Vec<String> = history::blobs(&[(None, said)]).into_keys().collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn an_address_goes_along_without_its_password() {
    for (had, sent) in [
        ("https://me:secret@host/a.git", "https://host/a.git"),
        ("https://token@host/a.git", "https://host/a.git"),
        ("ssh://git:pw@host/a.git", "ssh://git@host/a.git"),
        ("git@host:me/a.git", "git@host:me/a.git"),
        ("https://host/a@b.git", "https://host/a@b.git"),
    ] {
        assert_eq!(without_password(had), sent);
    }
}

#[test]
fn only_an_address_becomes_a_remote_there() {
    for good in [
        "https://host/a.git",
        "git@host:me/a.git",
        "ssh://git@host/a",
    ] {
        assert!(is_address(good), "{good}");
    }
    for bad in [
        "/srv/a.git",
        "C:\\a",
        "../a",
        "ext::sh -c id",
        "--upload-pack=id",
        "file:///a",
    ] {
        assert!(!is_address(bad), "{bad}");
    }
}

#[test]
fn a_folder_name_cannot_lead_anywhere_else() {
    for (raw, name) in [
        ("shop-api", "shop-api"),
        ("../../etc", "-..-etc"),
        ("..", "project"),
        ("", "project"),
        ("a:b", "a-b"),
        ("NUL", "project"),
        (".config", "config"),
    ] {
        assert_eq!(folder_name(raw), name);
    }
}

#[test]
fn a_new_project_goes_where_most_of_them_are() {
    let paths = ["/srv/a", "/home/me/b", "/srv/c"].map(PathBuf::from);
    assert_eq!(usual_home(&paths), Path::new("/srv"));
}

#[test]
fn a_move_asked_for_again_makes_the_same_chat() {
    let moves = Moves::default();
    let (chat, there) = (SessionId::new(), openremote_core::DeviceId::new());
    let first = moves.chat_there(chat, there, 7);
    assert_eq!(moves.chat_there(chat, there, 7), first);
    // The chat went on in between, so it is another one.
    let second = moves.chat_there(chat, there, 9);
    assert_ne!(second, first);
    moves.heard(&chat);
    assert_ne!(moves.chat_there(chat, there, 9), second);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=test@example.com", "-c", "user.name=Test"])
        .args(args)
        .output()
        .expect("git runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {said}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A project with one commit, and a data folder for each of two machines.
struct Two {
    _tmp: tempfile::TempDir,
    here: PathBuf,
    there: PathBuf,
    data: PathBuf,
}

impl Two {
    fn new() -> Self {
        let tmp = tempfile::TempDir::new().unwrap();
        let [here, there, data] = ["here/shop", "there", "data"].map(|name| tmp.path().join(name));
        for dir in [&here, &there, &data] {
            std::fs::create_dir_all(dir).unwrap();
        }
        git(&here, &["init", "-q", "-b", "main"]);
        git(&here, &["config", "core.autocrlf", "false"]);
        std::fs::write(here.join("a.txt"), "one\n").unwrap();
        std::fs::write(here.join("gone.txt"), "still here\n").unwrap();
        std::fs::write(here.join(".gitignore"), ".env\n").unwrap();
        git(&here, &["add", "-A"]);
        git(&here, &["commit", "-q", "-m", "first"]);
        Self {
            _tmp: tmp,
            here,
            there,
            data,
        }
    }

    fn unsaved(&self) {
        std::fs::write(self.here.join("a.txt"), "two\n").unwrap();
        std::fs::write(self.here.join("new.txt"), "new\n").unwrap();
        std::fs::write(self.here.join(".env"), "KEY=1\n").unwrap();
        std::fs::remove_file(self.here.join("gone.txt")).unwrap();
    }

    fn clone(&self) -> PathBuf {
        let to = self.there.join("clone");
        let (from, into) = (self.here.to_str().unwrap(), to.to_str().unwrap());
        let quiet = ["clone", "-q", "-c", "core.autocrlf=false", from, into];
        git(&self.there, &quiet);
        to
    }

    /// Moves what is here now to a machine that has `folders`.
    async fn go(&self, folders: Vec<PathBuf>, busy: bool) -> Result<repo::Placed, String> {
        let source = repo::survey(&self.here).await.unwrap();
        let lands = repo::find(&source.repo, &source.trail, folders, &self.there, |_| busy);
        let lands = lands.await?;
        let head = source.repo.head.clone();
        let changes = repo::changes(&self.data, &source.top, &head).await?;
        let work = Work {
            packed: changes.is_some() || lands.have.as_ref() != Some(&head),
            changes,
            have: lands.have.clone(),
            base_sha: None,
            base_branch: None,
            lfs: false,
            stays: 0,
            repo: source.repo,
        };
        let parcel = self.data.join("commits");
        let file = std::fs::File::create(&parcel).unwrap();
        if work.packed {
            repo::pack(&source.top, &work, file).await.unwrap();
        }
        let commits = std::fs::File::open(&parcel).unwrap();
        repo::place(&self.data, &work, lands, commits).await
    }

    fn arrived(&self, top: &Path) {
        assert_eq!(
            git(top, &["rev-parse", "HEAD"]),
            git(&self.here, &["rev-parse", "HEAD"])
        );
        assert_eq!(
            git(top, &["status", "--porcelain", "-uall"]),
            git(&self.here, &["status", "--porcelain", "-uall"])
        );
        assert_eq!(std::fs::read_to_string(top.join("a.txt")).unwrap(), "two\n");
        assert!(!top.join("gone.txt").exists());
        assert!(!top.join(".env").exists());
    }
}

#[tokio::test]
async fn a_look_says_what_goes_and_what_stays() {
    let two = Two::new();
    two.unsaved();
    let load = repo::survey(&two.here).await.unwrap().load;
    assert_eq!((load.changed, load.new), (2, 1));
    assert_eq!((load.stays, load.stays_total), (vec![".env".into()], 1));
    assert!(!load.lfs);
}

#[tokio::test]
async fn a_project_that_is_not_there_gets_a_folder_of_its_own() {
    let two = Two::new();
    two.unsaved();
    // Something else has the name.
    std::fs::create_dir(two.there.join("shop")).unwrap();
    let placed = two.go(Vec::new(), false).await.unwrap();
    assert_eq!(placed.how, How::New);
    assert_eq!(placed.top, two.there.join("shop-2"));
    assert_eq!(placed.branch.as_deref(), Some("main"));
    two.arrived(&placed.top);
    placed.take_back().await;
    assert!(!two.there.join("shop-2").exists());
    assert!(two.there.join("shop").exists());
}

#[tokio::test]
async fn a_project_in_the_same_state_takes_the_changes_in_place() {
    let two = Two::new();
    let clone = two.clone();
    two.unsaved();
    let placed = two.go(vec![clone.clone()], false).await.unwrap();
    assert_eq!((placed.how, &placed.top), (How::Folder, &clone));
    two.arrived(&clone);
    placed.take_back().await;
    assert_eq!(git(&clone, &["status", "--porcelain", "-uall"]), "");
    assert!(clone.join("gone.txt").exists());
}

#[tokio::test]
async fn a_project_that_is_in_use_or_differs_stays_as_it_is() {
    let two = Two::new();
    let clone = two.clone();
    std::fs::write(two.here.join("later.txt"), "later\n").unwrap();
    git(&two.here, &["add", "-A"]);
    git(&two.here, &["commit", "-q", "-m", "second"]);
    two.unsaved();
    std::fs::write(clone.join("a.txt"), "mine\n").unwrap();
    let before = git(&clone, &["rev-parse", "HEAD"]);

    let placed = two.go(vec![clone.clone()], false).await.unwrap();
    assert_eq!(placed.how, How::Worktree);
    two.arrived(&placed.top);
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), before);
    let mine = std::fs::read_to_string(clone.join("a.txt")).unwrap();
    assert_eq!(mine, "mine\n");
    placed.take_back().await;
    assert!(!placed.top.exists());
    let left = git(&clone, &["branch", "--format=%(refname:short)"]);
    assert_eq!(left, "main");
}

#[tokio::test]
async fn a_folder_another_chat_works_in_is_left_alone() {
    let two = Two::new();
    let clone = two.clone();
    two.unsaved();
    let placed = two.go(vec![clone.clone()], true).await.unwrap();
    assert_eq!(placed.how, How::Worktree);
    two.arrived(&placed.top);
}

#[tokio::test]
async fn a_project_in_the_middle_of_a_merge_does_not_move() {
    let two = Two::new();
    let head = git(&two.here, &["rev-parse", "HEAD"]);
    std::fs::write(two.here.join(".git/MERGE_HEAD"), head).unwrap();
    let refused = repo::survey(&two.here).await.err().unwrap();
    assert_eq!(refused.code(), "unfinished");
    let plain = tempfile::TempDir::new().unwrap();
    let refused = repo::survey(plain.path()).await.err().unwrap();
    assert_eq!(refused.code(), "no-git");
}
