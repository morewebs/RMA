//! How the Apps say that a limit is reached, and when it resets. They have no
//! common code for it, so their words are read. All of them are in the two
//! lists here: one that is missing is one line.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone};

/// The plan has nothing left until it resets.
const USED_UP: [&str; 16] = [
    "usage limit",
    "usage_limit",
    "usagelimit",
    "hour limit",
    "session limit",
    "daily limit",
    "weekly limit",
    "monthly limit",
    "out of extra usage",
    "limit exhausted",
    "quota exceeded",
    "quota_exceeded",
    "exceeded your current quota",
    "insufficient_quota",
    "insufficient quota",
    "budget exceeded",
];

/// Too many requests in a short time. It may be a used-up plan too: only the
/// plan's own numbers tell.
const TOO_FAST: [&str; 8] = [
    "rate limit",
    "rate_limit",
    "rate-limit",
    "ratelimit",
    "too many requests",
    "too_many_requests",
    "resource_exhausted",
    "resource exhausted",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    UsedUp,
    TooFast,
}

pub(crate) fn said(text: &str) -> Option<Said> {
    let text = text.to_ascii_lowercase();
    if USED_UP.iter().any(|words| text.contains(words)) || hit_a_named_limit(&text) {
        Some(Said::UsedUp)
    } else if TOO_FAST.iter().any(|words| text.contains(words)) || has_status_429(&text) {
        Some(Said::TooFast)
    } else {
        None
    }
}

/// "You've hit your Opus limit". What a chat can hold is another limit.
fn hit_a_named_limit(text: &str) -> bool {
    ["hit your ", "reached your "]
        .iter()
        .filter_map(|start| text.split_once(start))
        .filter_map(|(_, rest)| rest.split_once("limit"))
        .any(|(name, _)| {
            name.len() < 40
                && !["context", "token", "length"]
                    .iter()
                    .any(|w| name.contains(w))
        })
}

/// `429` on its own, not a part of some other number.
fn has_status_429(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "429")
}

const RESET_AFTER: [&str; 5] = ["reset", "try again", "available again", "renews", "retry"];
/// No plan resets later than this: a later time was read wrong.
const LATEST: i64 = 40 * 24 * 60 * 60 * 1000;

/// When the text says that the limit resets, in milliseconds. A time without
/// a zone is `here`'s, where the App runs.
pub(crate) fn reset_in<Z: TimeZone>(text: &str, now: &DateTime<Z>) -> Option<i64> {
    let ms = now.timestamp_millis();
    let sane = |at: &i64| *at > ms && *at < ms + LATEST;
    if let Some(at) = epoch(text).filter(sane) {
        return Some(at);
    }
    let low = text.to_ascii_lowercase();
    let mut after: Vec<usize> = RESET_AFTER
        .iter()
        .flat_map(|mark| low.match_indices(mark).map(|(at, _)| at + mark.len()))
        .collect();
    after.sort_unstable();
    after
        .into_iter()
        .find_map(|at| when(&text[at..], now).filter(sane))
}

/// Seconds since 1970, as in `Claude AI usage limit reached|1766854800`.
fn epoch(text: &str) -> Option<i64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|run| match run.len() {
            10 => run.parse::<i64>().ok().map(|s| s * 1000),
            13 => run.parse().ok(),
            _ => None,
        })
        .next()
}

/// `s at 3pm (Europe/Paris)`, ` in 3 hours 20 minutes`, `s Jan 2, 5:30 PM`.
fn when<Z: TimeZone>(rest: &str, now: &DateTime<Z>) -> Option<i64> {
    // The rest of the word itself: "resets", "resets_at".
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '_');
    let words: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '"' | '·' | '∙'))
        .map(|word| word.trim_matches(|c| matches!(c, '.' | ';' | ':' | '!')))
        .filter(|word| !word.is_empty())
        .take(12)
        .collect();
    let mut length = Duration::zero();
    let (mut date, mut year, mut time) = (None, None, None);
    let mut zone: Option<chrono_tz::Tz> = None;
    let mut at = 0;
    while at < words.len() {
        let word = words[at].to_ascii_lowercase();
        let next = words.get(at + 1).map(|word| word.to_ascii_lowercase());
        let next = next.as_deref();
        if let Ok(exact) = DateTime::parse_from_rfc3339(words[at]) {
            return Some(exact.timestamp_millis());
        }
        if let Some(some) = span(&word) {
            length += some;
        } else if let Some(some) = next.and_then(|unit| span(&format!("{word}{unit}"))) {
            length += some;
            at += 1;
        } else if let Some(some) = clock(&word, next) {
            time = Some(some);
            if matches!(next, Some("am" | "pm")) {
                at += 1;
            }
        } else if let Some((month, day)) = month(&word).zip(next.and_then(day)) {
            date = Some((month, day));
            at += 1;
        } else if let Some(some) = word.parse().ok().filter(|y| (2020..2100).contains(y)) {
            year = Some(some);
        } else if let Ok(some) = words[at].parse() {
            zone = Some(some);
        } else if !matches!(
            word.as_str(),
            "at" | "in" | "on" | "after" | "and" | "about"
        ) {
            // Some other sentence, or a day this cannot tell.
            break;
        }
        at += 1;
    }
    if length > Duration::zero() {
        return Some(now.timestamp_millis() + length.num_milliseconds());
    }
    match zone {
        Some(zone) => on_clock(&now.with_timezone(&zone), date, year, time),
        None => on_clock(now, date, year, time),
    }
}

fn on_clock<Z: TimeZone>(
    now: &DateTime<Z>,
    date: Option<(u32, u32)>,
    year: Option<i32>,
    time: Option<NaiveTime>,
) -> Option<i64> {
    let today = now.date_naive();
    let read = |day: NaiveDate, time: NaiveTime| {
        let local = now.timezone().from_local_datetime(&day.and_time(time));
        local.earliest().map(|at| at.timestamp_millis())
    };
    match (date, time) {
        (Some((month, day)), time) => {
            let on = |year| NaiveDate::from_ymd_opt(year, month, day);
            let day = match year {
                Some(year) => on(year)?,
                None => on(today.year())
                    .filter(|day| *day >= today)
                    .or_else(|| on(today.year() + 1))?,
            };
            read(day, time.unwrap_or(NaiveTime::MIN))
        }
        (None, Some(time)) => read(today, time)
            .filter(|at| *at > now.timestamp_millis())
            .or_else(|| read(today.succ_opt()?, time)),
        (None, None) => None,
    }
}

/// `3h`, `3h20m`, `45seconds`.
fn span(word: &str) -> Option<Duration> {
    let mut total = Duration::zero();
    let mut rest = word;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let count: i64 = rest[..digits].parse().ok().filter(|n| *n < 100_000)?;
        rest = &rest[digits..];
        let end = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        total += match &rest[..end] {
            "d" | "day" | "days" => Duration::days(count),
            "h" | "hr" | "hrs" | "hour" | "hours" => Duration::hours(count),
            "m" | "min" | "mins" | "minute" | "minutes" => Duration::minutes(count),
            "s" | "sec" | "secs" | "second" | "seconds" => Duration::seconds(count),
            _ => return None,
        };
        rest = &rest[end..];
    }
    (total > Duration::zero()).then_some(total)
}

/// `3pm`, `3:05 pm`, `15:30`. A bare number is no time.
fn clock(word: &str, next: Option<&str>) -> Option<NaiveTime> {
    let (digits, half) = match (word.strip_suffix("am"), word.strip_suffix("pm")) {
        (Some(digits), _) => (digits, Some("am")),
        (_, Some(digits)) => (digits, Some("pm")),
        _ => (word, next.filter(|half| matches!(*half, "am" | "pm"))),
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (hour, minute.split(':').next()?.parse().ok()?),
        None if half.is_some() => (digits, 0),
        None => return None,
    };
    let hour: u32 = hour.parse().ok()?;
    let hour = match half {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some("pm") => hour % 12 + 12,
        Some(_) => hour % 12,
        None => hour,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

fn month(word: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let at = MONTHS
        .iter()
        .position(|month| word.len() >= 3 && (month.starts_with(word) || word == "sept"))?;
    Some(if word == "sept" { 9 } else { at as u32 + 1 })
}

fn day(word: &str) -> Option<u32> {
    let digits = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|end| word.strip_suffix(end))
        .unwrap_or(word);
    digits.parse().ok().filter(|day| (1..=31).contains(day))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_up_plan_is_told_from_a_short_slowdown() {
        for text in [
            "Claude AI usage limit reached|1766854800",
            "You've hit your limit · resets 3pm (Europe/London)",
            "You've hit your weekly limit · resets Dec 30, 5pm",
            "5-hour limit reached ∙ resets 3pm",
            "You've hit your Opus limit · resets 3pm",
            "You've hit your usage limit. Try again in 3 days 4 hours.",
            "OpenCode Go weekly usage limit reached. Switch to a free model, or turn on Extra Usage",
            "You exceeded your current quota, please check your plan and billing details.",
            r#"{"code":"subscription_sharing_usage_limit_exceeded"}"#,
        ] {
            assert_eq!(said(text), Some(Said::UsedUp), "{text}");
        }
        for text in [
            "rate limit (HTTP 429)",
            "Rate limited, try 2",
            "API Error: 429",
            "429 Too Many Requests",
            "RESOURCE_EXHAUSTED",
        ] {
            assert_eq!(said(text), Some(Said::TooFast), "{text}");
        }
        for text in [
            "overloaded (HTTP 529)",
            "prompt is too long: 214290 tokens",
            "Request req_4291 failed",
            "context window exceeded",
            "You've reached your context limit",
            "",
        ] {
            assert_eq!(said(text), None, "{text}");
        }
    }

    #[test]
    fn the_reset_is_read_the_way_each_app_writes_it() {
        let paris = chrono_tz::Europe::Paris;
        let at = |month, day, hour, minute| {
            let year = if month == 12 { 2026 } else { 2027 };
            paris
                .with_ymd_and_hms(year, month, day, hour, minute, 0)
                .unwrap()
                .timestamp_millis()
        };
        let now = paris.with_ymd_and_hms(2026, 12, 27, 14, 0, 0).unwrap();
        let in_minutes = |minutes: i64| now.timestamp_millis() + minutes * 60_000;
        let seconds = at(12, 27, 18, 0) / 1000;
        for (text, reset) in [
            (
                format!("Claude AI usage limit reached|{seconds}"),
                at(12, 27, 18, 0),
            ),
            (format!(r#"{{"resets_at":{seconds}}}"#), at(12, 27, 18, 0)),
            ("limit reached ∙ resets 3pm".into(), at(12, 27, 15, 0)),
            // The clock reads it tomorrow.
            ("resets at 1:30 pm".into(), at(12, 28, 13, 30)),
            ("resets 12am".into(), at(12, 28, 0, 0)),
            ("It resets at 15:30.".into(), at(12, 27, 15, 30)),
            ("resets 3pm (Europe/London)".into(), at(12, 27, 16, 0)),
            (
                "weekly limit · resets Dec 30, 5pm".into(),
                at(12, 30, 17, 0),
            ),
            ("resets Jan 2 at 9am".into(), at(1, 2, 9, 0)),
            (
                "Try again at Dec 30th, 2026 3:05 PM.".into(),
                at(12, 30, 15, 5),
            ),
            ("Try again in 3 hours 20 minutes.".into(), in_minutes(200)),
            ("try again in 1 day 2 hours".into(), in_minutes(26 * 60)),
            (
                "Please retry after 90s".into(),
                now.timestamp_millis() + 90_000,
            ),
            ("reset after 1h30m".into(), in_minutes(90)),
            ("resets 2026-12-27T15:00:00Z".into(), at(12, 27, 16, 0)),
        ] {
            assert_eq!(reset_in(&text, &now), Some(reset), "{text}");
        }
        for text in [
            "usage limit reached",
            // A day it cannot tell is not guessed.
            "resets Monday 9am",
            "resets soon",
            "try again later",
            "Claude AI usage limit reached|1000000000",
            "resets 25:99",
        ] {
            assert_eq!(reset_in(text, &now), None, "{text}");
        }
    }
}
