//! What happened on GitHub, asked through the user's own `gh` sign-in.
//!
//! A webhook needs an address the internet can reach, which most computers do
//! not have, so RMA asks. Each list is asked for every two minutes at most,
//! however many routines wait on it, with the tag of the last answer: GitHub
//! then says "nothing new" without counting it. What GitHub asks of its
//! callers (wait so long, ask no faster) holds for all lists.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use openremote_bots::{EventKind, Happening};
use serde_json::Value;

use crate::github::{GhCommandOutput, GhInvocation, GhRunner, GithubError};

const EVERY_MS: i64 = 2 * 60 * 1_000;
const SLOWEST_MS: i64 = 30 * 60 * 1_000;
/// How long a missing or signed-out `gh` is left alone.
const NO_ACCESS_MS: i64 = 5 * 60 * 1_000;
const TIMEOUT: Duration = Duration::from_secs(30);
const PAGE: usize = 50;
const SMALLEST_PAGE: usize = 5;
/// The list of my issues is read to its end, up to this many pages.
const MAX_PAGES: usize = 10;
/// Of an issue's or a pull request's own words.
const MAX_BODY_CHARS: usize = 2_000;

/// One list on GitHub.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Source {
    pub kind: EventKind,
    /// Lower case. Empty for the account's own list.
    repository: String,
}

impl Source {
    pub fn new(kind: EventKind, repository: Option<&str>) -> Self {
        let repository = repository.unwrap_or_default().to_ascii_lowercase();
        Self { kind, repository }
    }

    /// Who is signed in decides what is new here: it is their list, or what
    /// they opened themselves does not count.
    fn is_about_me(&self) -> bool {
        self.kind != EventKind::CheckFailed
    }

    fn path(&self, size: usize, page: usize) -> String {
        let repo = &self.repository;
        match self.kind {
            EventKind::CheckFailed => {
                format!("repos/{repo}/actions/runs?status=completed&per_page={size}")
            }
            EventKind::PrOpened => {
                format!("repos/{repo}/pulls?state=all&sort=created&direction=desc&per_page={size}")
            }
            EventKind::IssueOpened => {
                format!("repos/{repo}/issues?state=all&sort=created&direction=desc&per_page={size}")
            }
            _ => format!("issues?filter=assigned&state=open&per_page={size}&page={page}"),
        }
    }
}

/// Why RMA could not look.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Trouble {
    NotInstalled,
    SignedOut,
    /// The repository is not there for this account.
    Unseen,
    /// GitHub asked to be left alone until then.
    Wait(i64),
    Offline,
    Unreadable,
    /// Another account was signed in while RMA looked.
    Switched,
}

impl Trouble {
    /// The word the console knows it by.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotInstalled => "gh_missing",
            Self::SignedOut => "gh_signed_out",
            _ => "github_unreachable",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::NotInstalled => "It needs the GitHub CLI (gh) on this computer.",
            Self::SignedOut => {
                "GitHub is signed out on this computer. Run gh auth login in a terminal."
            }
            Self::Unseen => "GitHub does not show this repository to your account.",
            Self::Wait(_) => "GitHub asked RMA to wait. It looks again soon.",
            Self::Offline => "GitHub could not be reached. RMA tries again.",
            Self::Unreadable => "GitHub's answer could not be read. RMA tries again.",
            Self::Switched => "Another GitHub account was signed in. RMA looks again.",
        }
    }
}

/// A wait, by this computer's clock. Setting that back makes no wait longer.
#[derive(Clone, Copy, Default)]
struct Pause {
    from: i64,
    until: i64,
}

impl Pause {
    fn goes_on(&mut self, now: i64) -> bool {
        if now < self.from {
            self.until -= self.from - now;
            self.from = now;
        }
        now < self.until
    }
}

#[derive(Default)]
struct List {
    /// Who was signed in when it was read, where that matters.
    me: Option<String>,
    etag: Option<String>,
    seen: Vec<Happening>,
    /// Read to its end.
    whole: bool,
    pause: Pause,
    failures: u32,
    size: Option<usize>,
}

/// What a list holds now.
#[derive(Clone, Debug)]
pub(super) struct Sight {
    pub seen: Vec<Happening>,
    pub whole: bool,
    /// Who is signed in, where that matters.
    pub me: Option<String>,
}

struct Login {
    name: String,
    etag: Option<String>,
    at: i64,
}

/// What RMA knows of GitHub between two looks. Not kept over a restart: the
/// first look then asks without a tag.
#[derive(Default)]
pub(super) struct Watch {
    lists: HashMap<Source, List>,
    /// While it lasts, nothing is asked, for this reason.
    quiet: Pause,
    quiet_for: Option<Trouble>,
    login: Option<Login>,
}

impl Watch {
    /// Keep only the lists somebody waits on.
    pub fn keep(&mut self, wanted: &[Source]) {
        self.lists.retain(|source, _| wanted.contains(source));
    }

    /// Whether to look now. `new`: a routine has not seen this list yet.
    pub fn is_due(&mut self, source: &Source, new: bool, now: i64) -> bool {
        let Some(list) = self.lists.get_mut(source) else {
            return true;
        };
        !list.pause.goes_on(now) || (new && list.failures == 0)
    }

    /// Asks for a list, or says why not. `None`: a passing trouble not worth
    /// a word yet.
    pub async fn look(
        &mut self,
        gh: &dyn GhRunner,
        source: &Source,
        now: i64,
    ) -> Result<Sight, Option<Trouble>> {
        if let Some(trouble) = self.quiet(now) {
            return Err(Some(trouble));
        }
        let read = self.read(gh, source, now).await;
        let list = self.lists.entry(source.clone()).or_default();
        match read {
            Ok(read) => {
                if let Some(new) = read.new {
                    list.etag = new.etag;
                    list.seen = new.seen;
                    list.whole = new.whole;
                }
                list.failures = 0;
                list.pause = Pause {
                    from: now,
                    until: now + EVERY_MS.max(read.ask_every_ms),
                };
                if let Some(until) = read.spent_until {
                    self.be_quiet(now, until, Trouble::Wait(until));
                }
                let list = &self.lists[source];
                Ok(Sight {
                    seen: list.seen.clone(),
                    whole: list.whole,
                    me: list.me.clone(),
                })
            }
            Err(trouble) => {
                list.failures += 1;
                let slower = EVERY_MS << list.failures.min(4);
                list.pause = Pause {
                    from: now,
                    until: now + slower.min(SLOWEST_MS),
                };
                let failures = list.failures;
                match trouble {
                    Trouble::NotInstalled | Trouble::SignedOut => {
                        self.be_quiet(now, now + NO_ACCESS_MS, trouble);
                    }
                    Trouble::Wait(until) => self.be_quiet(now, until, trouble),
                    _ => {}
                }
                let passing = matches!(
                    trouble,
                    Trouble::Offline | Trouble::Unreadable | Trouble::Switched
                );
                Err((!passing || failures > 1).then_some(trouble))
            }
        }
    }

    /// The list, and for one that depends on it, the account it was read with:
    /// asked before it and after it, since `gh` may be told to switch any time.
    async fn read(
        &mut self,
        gh: &dyn GhRunner,
        source: &Source,
        now: i64,
    ) -> Result<Read, Trouble> {
        let me = match source.is_about_me() {
            true => Some(self.login(gh, 0, now).await?),
            false => None,
        };
        let list = self.lists.entry(source.clone()).or_default();
        if list.me != me {
            // Nothing the other account was told holds for this one.
            *list = List {
                me: me.clone(),
                failures: list.failures,
                size: list.size,
                ..List::default()
            };
        }
        let size = list.size.unwrap_or(PAGE);
        let read = read_list(gh, source, size, list.etag.as_deref(), now).await;
        if matches!(read, Err(Trouble::Unreadable)) {
            // A page too large to read whole.
            list.size = Some((size / 2).max(SMALLEST_PAGE));
        }
        let read = read?;
        if me.is_some() && read.new.is_some() && Some(self.login(gh, 0, now).await?) != me {
            return Err(Trouble::Switched);
        }
        Ok(read)
    }

    fn quiet(&mut self, now: i64) -> Option<Trouble> {
        let lasts = self.quiet.goes_on(now);
        self.quiet_for.filter(|_| lasts)
    }

    fn be_quiet(&mut self, now: i64, until: i64, why: Trouble) {
        self.quiet = Pause { from: now, until };
        self.quiet_for = Some(why);
    }

    /// The name this computer is signed in to GitHub with, at most `max_age`
    /// old. Finding it signed in ends the wait a signed-out look began.
    pub async fn login(
        &mut self,
        gh: &dyn GhRunner,
        max_age_ms: i64,
        now: i64,
    ) -> Result<String, Trouble> {
        if let Some(login) = &self.login {
            if (0..max_age_ms).contains(&(now - login.at)) {
                return Ok(login.name.clone());
            }
        }
        if let Some(wait @ Trouble::Wait(_)) = self.quiet(now) {
            return Err(wait);
        }
        let known = self.login.take();
        let etag = known.as_ref().and_then(|login| login.etag.as_deref());
        let reply = ask(gh, "user", etag, now).await?;
        let login = match (reply.status, known) {
            (304, Some(known)) => Login { at: now, ..known },
            _ => {
                let user: Value =
                    serde_json::from_str(&reply.body).map_err(|_| Trouble::Unreadable)?;
                let name = user["login"].as_str().ok_or(Trouble::Unreadable)?;
                Login {
                    name: name.to_string(),
                    etag: reply.headers.get("etag").cloned(),
                    at: now,
                }
            }
        };
        let name = login.name.clone();
        self.login = Some(login);
        self.quiet_for = None;
        Ok(name)
    }
}

struct Read {
    /// None: GitHub says nothing changed.
    new: Option<NewList>,
    ask_every_ms: i64,
    /// This was the last request GitHub allows until then.
    spent_until: Option<i64>,
}

struct NewList {
    etag: Option<String>,
    seen: Vec<Happening>,
    whole: bool,
}

async fn read_list(
    gh: &dyn GhRunner,
    source: &Source,
    size: usize,
    etag: Option<&str>,
    now: i64,
) -> Result<Read, Trouble> {
    let first = ask(gh, &source.path(size, 1), etag, now).await?;
    let ask_every_ms = first.number("x-poll-interval").unwrap_or(0) * 1_000;
    let mut read = Read {
        new: None,
        ask_every_ms,
        spent_until: first.spent_until(now),
    };
    if first.status == 304 {
        return Ok(read);
    }
    let (mut seen, mut count) = happenings(source, &first.body)?;
    let mut page = 1;
    while source.kind == EventKind::IssueAssigned
        && count >= size
        && page < MAX_PAGES
        && read.spent_until.is_none()
    {
        page += 1;
        let next = ask(gh, &source.path(size, page), None, now).await?;
        read.spent_until = next.spent_until(now);
        let more = happenings(source, &next.body)?;
        seen.extend(more.0);
        count = more.1;
    }
    read.new = Some(NewList {
        etag: first.headers.get("etag").cloned(),
        seen,
        whole: count < size,
    });
    Ok(read)
}

struct Reply {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

impl Reply {
    fn number(&self, header: &str) -> Option<i64> {
        self.headers.get(header)?.parse().ok()
    }

    fn spent_until(&self, now: i64) -> Option<i64> {
        if self.number("x-ratelimit-remaining")? > 0 {
            return None;
        }
        let reset = self.number("x-ratelimit-reset").map(|secs| secs * 1_000);
        Some(bearable(reset.unwrap_or(now), now))
    }
}

/// A wait no shorter than GitHub's own advice of a minute, and no longer than
/// its limits last, whatever this computer's clock says.
fn bearable(until: i64, now: i64) -> i64 {
    until.clamp(now + 60_000, now + 65 * 60 * 1_000)
}

/// One request. An answer of any status but success and "not changed" is a
/// trouble.
async fn ask(
    gh: &dyn GhRunner,
    path: &str,
    etag: Option<&str>,
    now: i64,
) -> Result<Reply, Trouble> {
    let mut args: Vec<String> = ["api", "-i", "-H", "Accept: application/vnd.github+json"]
        .map(str::to_string)
        .to_vec();
    if let Some(etag) = etag {
        args.extend(["-H".to_string(), format!("If-None-Match: {etag}")]);
    }
    args.push(path.to_string());
    let asked = GhInvocation {
        args,
        cwd: None,
        stdin: None,
        timeout: TIMEOUT,
    };
    let out = gh.run(asked).await.map_err(|e| match e {
        GithubError::GhNotInstalled => Trouble::NotInstalled,
        _ => Trouble::Offline,
    })?;
    // `gh` fails on "not changed" too, so its answer is read, not its code.
    let Some(reply) = read_reply(&out.stdout) else {
        return Err(without_an_answer(&out));
    };
    match reply.status {
        304 => Ok(reply),
        200..=299 if out.stdout_truncated => Err(Trouble::Unreadable),
        200..=299 => Ok(reply),
        401 => Err(Trouble::SignedOut),
        403 | 429 => {
            let told = reply.number("retry-after").map(|secs| now + secs * 1_000);
            let limited = reply.status == 429 || reply.body.contains("rate limit");
            match told.or_else(|| reply.spent_until(now)) {
                Some(until) => Err(Trouble::Wait(bearable(until, now))),
                None if limited => Err(Trouble::Wait(bearable(now, now))),
                None => Err(Trouble::Unseen),
            }
        }
        404 | 410 | 451 => Err(Trouble::Unseen),
        _ => Err(Trouble::Offline),
    }
}

/// `gh` said nothing GitHub answered: it is signed out, or offline.
fn without_an_answer(out: &GhCommandOutput) -> Trouble {
    let said = out.stderr.to_ascii_lowercase();
    match out.status_code == Some(4) || said.contains("gh auth login") {
        true => Trouble::SignedOut,
        false => Trouble::Offline,
    }
}

/// What `gh api -i` prints: a status line, the headers, an empty line, the
/// body.
fn read_reply(printed: &str) -> Option<Reply> {
    let (first, mut rest) = printed.split_once('\n')?;
    let status = first
        .strip_prefix("HTTP/")?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    let mut headers = HashMap::new();
    while let Some((line, after)) = rest.split_once('\n') {
        rest = after;
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    Some(Reply {
        status,
        headers,
        body: rest.to_string(),
    })
}

/// What a page says happened, and how many rows it had.
fn happenings(source: &Source, body: &str) -> Result<(Vec<Happening>, usize), Trouble> {
    let page: Value = serde_json::from_str(body).map_err(|_| Trouble::Unreadable)?;
    let rows = match source.kind {
        EventKind::CheckFailed => &page["workflow_runs"],
        _ => &page,
    };
    let rows = rows.as_array().ok_or(Trouble::Unreadable)?;
    let read = |row: &Value| match source.kind {
        EventKind::CheckFailed => failed_check(source, row),
        EventKind::PrOpened => opened(source, row, "pr"),
        EventKind::IssueOpened if row.get("pull_request").is_none() => opened(source, row, "issue"),
        EventKind::IssueAssigned if row.get("pull_request").is_none() => assigned(row),
        _ => None,
    };
    Ok((rows.iter().filter_map(read).collect(), rows.len()))
}

fn failed_check(source: &Source, run: &Value) -> Option<Happening> {
    let how = run["conclusion"].as_str()?;
    if !matches!(how, "failure" | "timed_out" | "startup_failure") {
        return None;
    }
    let id = run["id"].as_u64()?;
    let attempt = run["run_attempt"].as_u64().unwrap_or(1);
    let branch = run["head_branch"].as_str().unwrap_or_default();
    Some(Happening {
        key: format!("run:{id}:{attempt}"),
        subject: Some(format!("{}@{branch}", source.repository)),
        at_ms: moment(&run["updated_at"])?,
        facts: facts([
            ("repository", source.repository.as_str().into()),
            ("check", run["name"].clone()),
            ("title", run["display_title"].clone()),
            ("ended", how.into()),
            ("branch", branch.into()),
            ("commit", run["head_sha"].clone()),
            ("link", run["html_url"].clone()),
        ]),
        ..Happening::default()
    })
}

fn opened(source: &Source, row: &Value, what: &str) -> Option<Happening> {
    let number = row["number"].as_u64()?;
    let repo = &source.repository;
    Some(Happening {
        key: format!("{what}:{repo}#{number}"),
        subject: Some(format!("{repo}#{number}")),
        at_ms: moment(&row["created_at"])?,
        facts: facts([
            ("repository", repo.as_str().into()),
            ("number", number.to_string().into()),
            ("title", row["title"].clone()),
            ("author", row["user"]["login"].clone()),
            ("branch", row["head"]["ref"].clone()),
            ("text", row["body"].clone()),
            ("link", row["html_url"].clone()),
        ]),
        ..Happening::default()
    })
}

fn assigned(row: &Value) -> Option<Happening> {
    let number = row["number"].as_u64()?;
    let repo = row["repository"]["full_name"].as_str()?;
    Some(Happening {
        key: format!("assigned:{repo}#{number}"),
        subject: Some(format!("{repo}#{number}")),
        at_ms: moment(&row["updated_at"])?,
        facts: facts([
            ("repository", repo.into()),
            ("number", number.to_string().into()),
            ("title", row["title"].clone()),
            ("author", row["user"]["login"].clone()),
            ("text", row["body"].clone()),
            ("link", row["html_url"].clone()),
        ]),
        ..Happening::default()
    })
}

fn facts<const N: usize>(facts: [(&str, Value); N]) -> BTreeMap<String, String> {
    facts
        .into_iter()
        .filter_map(|(name, said)| {
            let said = said.as_str().filter(|said| !said.trim().is_empty())?;
            Some((
                name.to_string(),
                said.chars().take(MAX_BODY_CHARS).collect(),
            ))
        })
        .collect()
}

fn moment(when: &Value) -> Option<i64> {
    let when = chrono::DateTime::parse_from_rfc3339(when.as_str()?).ok()?;
    Some(when.timestamp_millis())
}

#[cfg(test)]
pub(super) mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;

    pub const NOW: i64 = 1_800_000_000_000;

    /// A `gh` that gives these answers in turn, and none after them.
    #[derive(Default)]
    pub struct FakeGh {
        /// Who is signed in. `None`: that is one of the answers too.
        pub me: Mutex<Option<String>>,
        pub answers: Mutex<Vec<Result<GhCommandOutput, GithubError>>>,
        pub asked: Mutex<Vec<Vec<String>>>,
    }

    impl FakeGh {
        pub fn answer(&self, status: &str, headers: &[(&str, &str)], body: &Value) {
            let headers: String = headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}\r\n"))
                .collect();
            let body = if body.is_null() {
                String::new()
            } else {
                body.to_string()
            };
            self.answers.lock().unwrap().push(Ok(GhCommandOutput {
                status_code: Some(i32::from(!status.starts_with('2'))),
                stdout: format!("HTTP/2.0 {status}\r\n{headers}\r\n{body}"),
                stderr: String::new(),
                stdout_truncated: false,
            }));
        }

        pub fn count(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }

    impl GhRunner for FakeGh {
        fn run<'a>(
            &'a self,
            invocation: GhInvocation,
        ) -> Pin<Box<dyn Future<Output = Result<GhCommandOutput, GithubError>> + Send + 'a>>
        {
            let me = self.me.lock().unwrap().clone();
            let me = me.filter(|_| invocation.args.last().is_some_and(|path| path == "user"));
            self.asked.lock().unwrap().push(invocation.args);
            if let Some(me) = me {
                return Box::pin(async move {
                    Ok(GhCommandOutput {
                        status_code: Some(0),
                        stdout: format!("HTTP/2.0 200 OK\r\n\r\n{{\"login\":\"{me}\"}}"),
                        stderr: String::new(),
                        stdout_truncated: false,
                    })
                });
            }
            let mut answers = self.answers.lock().unwrap();
            let next = match answers.is_empty() {
                true => Err(GithubError::CommandFailed("no answer is left".into())),
                false => answers.remove(0),
            };
            Box::pin(async move { next })
        }
    }

    pub fn at(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap()
            .to_rfc3339()
    }

    pub fn run(id: u64, attempt: u64, how: &str, branch: &str, ms: i64) -> Value {
        json!({
            "id": id, "run_attempt": attempt, "conclusion": how, "name": "Tests",
            "display_title": "Fix the clock", "head_branch": branch, "head_sha": "abc",
            "html_url": "https://github.com/acme/app/actions/runs/1", "updated_at": at(ms)
        })
    }

    fn checks() -> Source {
        Source::new(EventKind::CheckFailed, Some("Acme/App"))
    }

    #[tokio::test]
    async fn an_unchanged_list_is_asked_for_with_its_tag() {
        let gh = FakeGh::default();
        let page = json!({ "workflow_runs": [
            run(1, 1, "failure", "main", NOW), run(2, 1, "success", "main", NOW)
        ] });
        gh.answer("200 OK", &[("ETag", "W/\"one\"")], &page);
        gh.answer("304 Not Modified", &[], &Value::Null);
        let mut watch = Watch::default();
        let first = watch.look(&gh, &checks(), NOW).await.unwrap();
        assert_eq!(first.seen.len(), 1);
        assert_eq!(first.seen[0].key, "run:1:1");
        assert_eq!(first.seen[0].facts["branch"], "main");
        assert!(!watch.is_due(&checks(), false, NOW + EVERY_MS - 1));
        assert!(watch.is_due(&checks(), true, NOW + 1), "one that is new");
        let later = NOW + EVERY_MS;
        assert!(watch.is_due(&checks(), false, later));
        let second = watch.look(&gh, &checks(), later).await.unwrap();
        assert_eq!(second.seen, first.seen);
        let asked = gh.asked.lock().unwrap();
        assert!(
            asked[0]
                .last()
                .unwrap()
                .starts_with("repos/acme/app/actions/runs?")
        );
        assert!(asked[1].contains(&"If-None-Match: W/\"one\"".to_string()));
    }

    #[tokio::test]
    async fn github_is_left_alone_as_long_as_it_asks() {
        let gh = FakeGh::default();
        gh.answer("403 Forbidden", &[("Retry-After", "600")], &json!({}));
        let mut watch = Watch::default();
        let until = NOW + 600_000;
        let said = watch.look(&gh, &checks(), NOW).await.unwrap_err();
        assert_eq!(said, Some(Trouble::Wait(until)));
        let other = Source::new(EventKind::PrOpened, Some("acme/other"));
        assert!(watch.look(&gh, &other, until - 1).await.is_err());
        assert_eq!(gh.count(), 1, "nothing was asked meanwhile");
        *gh.me.lock().unwrap() = Some("me".to_string());
        gh.answer("200 OK", &[], &json!([]));
        assert!(watch.look(&gh, &other, until).await.is_ok());
    }

    #[tokio::test]
    async fn the_last_allowed_request_ends_the_asking_until_the_reset() {
        let gh = FakeGh::default();
        let reset = (NOW / 1_000 + 900).to_string();
        let headers = [
            ("X-RateLimit-Remaining", "0"),
            ("X-RateLimit-Reset", &*reset),
        ];
        gh.answer("200 OK", &headers, &json!({ "workflow_runs": [] }));
        let mut watch = Watch::default();
        assert!(watch.look(&gh, &checks(), NOW).await.is_ok());
        assert!(watch.look(&gh, &checks(), NOW + 899_000).await.is_err());
        assert_eq!(gh.count(), 1);
    }

    #[tokio::test]
    async fn a_clock_set_back_makes_no_wait_longer() {
        const DAY: i64 = 24 * 60 * 60 * 1_000;
        let gh = FakeGh::default();
        gh.answer("200 OK", &[], &json!({ "workflow_runs": [] }));
        let mut watch = Watch::default();
        assert!(watch.look(&gh, &checks(), NOW + DAY).await.is_ok());
        assert!(!watch.is_due(&checks(), false, NOW));
        assert!(watch.is_due(&checks(), false, NOW + EVERY_MS));

        gh.answer("403 Forbidden", &[("Retry-After", "600")], &json!({}));
        assert!(watch.look(&gh, &checks(), NOW + DAY).await.is_err());
        assert!(watch.look(&gh, &checks(), NOW).await.is_err());
        assert_eq!(gh.count(), 2, "GitHub's own wait is kept");
        gh.answer("200 OK", &[], &json!({ "workflow_runs": [] }));
        assert!(watch.look(&gh, &checks(), NOW + 600_000).await.is_ok());
    }

    #[tokio::test]
    async fn a_list_read_while_the_account_changed_is_read_again() {
        let gh = FakeGh::default();
        let mine = Source::new(EventKind::IssueAssigned, None);
        let user = |name: &str| json!({ "login": name });
        gh.answer("200 OK", &[], &user("ann"));
        gh.answer("200 OK", &[("ETag", "\"his\"")], &json!([]));
        gh.answer("200 OK", &[], &user("bob"));
        let mut watch = Watch::default();
        assert_eq!(watch.look(&gh, &mine, NOW).await.unwrap_err(), None);

        gh.answer("200 OK", &[("ETag", "\"bob\"")], &user("bob"));
        gh.answer("200 OK", &[("ETag", "\"list\"")], &json!([]));
        gh.answer("304 Not Modified", &[], &Value::Null);
        let later = NOW + 2 * EVERY_MS;
        let sight = watch.look(&gh, &mine, later).await.unwrap();
        assert_eq!(sight.me.as_deref(), Some("bob"));
        // An unchanged list and an unchanged account cost no more than that.
        gh.answer("304 Not Modified", &[], &Value::Null);
        gh.answer("304 Not Modified", &[], &Value::Null);
        let sight = watch.look(&gh, &mine, later + EVERY_MS).await.unwrap();
        assert_eq!(sight.me.as_deref(), Some("bob"));
        let asked = gh.asked.lock().unwrap();
        let tags = |nth: usize| asked[nth].iter().any(|arg| arg.starts_with("If-None"));
        assert_eq!(asked.len(), 8);
        assert!(!tags(4), "the list of the other account is forgotten");
        assert!(tags(5) && tags(6) && tags(7));
    }

    #[tokio::test]
    async fn being_offline_slows_down_and_is_said_the_second_time() {
        let gh = FakeGh::default();
        let mut watch = Watch::default();
        assert_eq!(watch.look(&gh, &checks(), NOW).await.unwrap_err(), None);
        assert!(!watch.is_due(&checks(), true, NOW + EVERY_MS));
        let later = NOW + 2 * EVERY_MS;
        assert!(watch.is_due(&checks(), false, later));
        let said = watch.look(&gh, &checks(), later).await.unwrap_err();
        assert_eq!(said, Some(Trouble::Offline));
        for _ in 0..10 {
            let _ = watch.look(&gh, &checks(), later).await;
        }
        assert!(watch.is_due(&checks(), false, later + SLOWEST_MS));
    }

    #[tokio::test]
    async fn signed_out_and_missing_are_told_apart() {
        let gh = FakeGh::default();
        gh.answers.lock().unwrap().push(Ok(GhCommandOutput {
            status_code: Some(4),
            stdout: String::new(),
            stderr: "To get started with GitHub CLI, please run:  gh auth login".into(),
            stdout_truncated: false,
        }));
        gh.answers
            .lock()
            .unwrap()
            .push(Err(GithubError::GhNotInstalled));
        gh.answer("200 OK", &[], &json!({ "login": "me" }));
        let mut watch = Watch::default();
        let said = watch.look(&gh, &checks(), NOW).await.unwrap_err();
        assert_eq!(said, Some(Trouble::SignedOut));
        assert_eq!(watch.login(&gh, 0, NOW).await, Err(Trouble::NotInstalled));
        // Signed in again: the next look does not wait.
        assert_eq!(watch.login(&gh, 0, NOW).await, Ok("me".to_string()));
        assert!(watch.quiet(NOW).is_none());
    }

    #[test]
    fn pull_requests_are_no_issues() {
        let row = |number: u64| {
            json!({
                "number": number, "title": "T", "user": { "login": "ann" },
                "created_at": at(NOW), "updated_at": at(NOW), "body": null,
                "repository": { "full_name": "acme/app" }
            })
        };
        let mut pull = row(2);
        pull["pull_request"] = json!({});
        let page = json!([row(1), pull]).to_string();
        for kind in [EventKind::IssueOpened, EventKind::IssueAssigned] {
            let source = Source::new(kind, Some("acme/app"));
            let (seen, count) = happenings(&source, &page).unwrap();
            assert_eq!((seen.len(), count), (1, 2));
            assert_eq!(seen[0].facts["author"], "ann");
        }
    }

    #[test]
    fn a_body_that_is_no_list_is_not_an_empty_list() {
        assert_eq!(
            happenings(&checks(), "{\"message\":\"?\"}").unwrap_err(),
            Trouble::Unreadable
        );
    }
}
