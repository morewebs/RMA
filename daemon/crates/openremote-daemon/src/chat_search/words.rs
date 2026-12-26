//! What counts as the same word, how well a message matches, and the piece of
//! it to show.

/// Fewer characters than this find nothing: one letter is in every message.
const SHORTEST: usize = 2;
const LONGEST: usize = 200;
const MOST_WORDS: usize = 12;
/// How much of a message is shown before the match, and in all.
const BEFORE: usize = 40;
const SHOWN: usize = 180;

/// A message as a person reads it on one line: no Markdown marks around the
/// words, and every run of spaces and lines as one space.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' {
            continue;
        }
        if c == '*' && chars.peek() == Some(&'*') {
            chars.next();
            continue;
        }
        if !c.is_whitespace() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Marks that change how a word is drawn or read aloud, never which word it is.
fn is_mark(c: char) -> bool {
    matches!(u32::from(c),
        0xAD | 0x300..=0x36F
        // Hebrew points.
        | 0x591..=0x5BD | 0x5BF | 0x5C1 | 0x5C2 | 0x5C4 | 0x5C5 | 0x5C7
        // Arabic vowel marks, the letter mark and the stretch between letters.
        | 0x610..=0x61A | 0x61C | 0x640 | 0x64B..=0x65F | 0x670
        | 0x6D6..=0x6DC | 0x6DF..=0x6E4 | 0x6E7 | 0x6E8 | 0x6EA..=0x6ED
        // Joiners, direction marks and variation selectors.
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2069 | 0xFE00..=0xFE0F | 0xFEFF)
}

/// One lowercase letter without its accent, and one form for the letters that
/// Arabic and Persian keyboards write differently.
fn base(c: char) -> &'static str {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ß' => "ss",
        'ś' | 'ŝ' | 'ş' | 'š' => "s",
        'ţ' | 'ť' => "t",
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        // Yeh and kaf, then alef, waw and heh under a hamza or a madda.
        '\u{64A}' | '\u{649}' | '\u{626}' => "\u{6CC}",
        '\u{643}' | '\u{6AA}' => "\u{6A9}",
        '\u{622}' | '\u{623}' | '\u{625}' | '\u{671}' => "\u{627}",
        '\u{624}' => "\u{648}",
        '\u{6C0}' | '\u{6D5}' => "\u{647}",
        _ => "",
    }
}

/// `c` as it is compared, a piece at a time; nothing for a mark.
fn fold_char(c: char, mut put: impl FnMut(char)) {
    if c.is_ascii() {
        return put(c.to_ascii_lowercase());
    }
    for c in c.to_lowercase() {
        if is_mark(c) {
            continue;
        }
        let code = u32::from(c);
        match (base(c), code) {
            // Persian and Arabic digits.
            ("", 0x6F0..=0x6F9 | 0x660..=0x669) => {
                put(char::from(b'0' + u8::try_from(code & 0xF).unwrap_or(0)));
            }
            ("", _) => put(c),
            (plain, _) => plain.chars().for_each(&mut put),
        }
    }
}

/// Text as it is compared: see `fold_char`.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        fold_char(c, |c| out.push(c));
    }
    out
}

/// What somebody typed in the search field.
#[derive(Clone, Debug)]
pub struct Query {
    phrase: String,
    words: Vec<String>,
}

impl Query {
    /// None when it is too short to look for.
    pub fn new(typed: &str) -> Option<Self> {
        let typed: String = typed.chars().take(LONGEST).collect();
        let phrase = fold(&plain(&typed)).trim().to_string();
        if phrase.chars().count() < SHORTEST {
            return None;
        }
        let mut words: Vec<String> = Vec::new();
        for word in phrase.split_whitespace().take(MOST_WORDS) {
            if !words.iter().any(|known| known == word) {
                words.push(word.to_string());
            }
        }
        Some(Self { phrase, words })
    }

    /// How well folded text matches, 0 the best: the words as typed standing
    /// on their own, then starting a word, then every word starting one, then
    /// the words as typed inside another word, then every word anywhere.
    pub fn rank(&self, folded: &str) -> Option<u8> {
        let as_typed = Fit::best(folded, &self.phrase);
        match as_typed {
            Some((Fit::Whole, _)) => return Some(0),
            Some((Fit::Start, _)) => return Some(1),
            _ => {}
        }
        if self.words.len() < 2 {
            return as_typed.map(|_| 3);
        }
        let mut worst = Fit::Whole;
        for word in &self.words {
            let (fit, _) = Fit::best(folded, word)?;
            worst = worst.max(fit);
        }
        Some(match (worst, as_typed) {
            (Fit::Whole | Fit::Start, _) => 2,
            (Fit::Inside, Some(_)) => 3,
            (Fit::Inside, None) => 4,
        })
    }

    /// The words around the best match, as pieces that are plain and matched
    /// in turn, the first one plain. `text` is what `plain` made.
    pub fn excerpt(&self, text: &str) -> Vec<String> {
        let mut folded = String::with_capacity(text.len());
        // Where in `text` each byte of `folded` came from.
        let mut from: Vec<usize> = Vec::with_capacity(text.len() + 1);
        for (at, c) in text.char_indices() {
            fold_char(c, |c| {
                folded.push(c);
                from.resize(folded.len(), at);
            });
        }
        from.push(text.len());
        let phrase = Fit::best(&folded, &self.phrase);
        let as_typed = matches!(phrase, Some((Fit::Whole | Fit::Start, _)))
            || (phrase.is_some() && self.words.len() < 2);
        let looked_for: Vec<&str> = if as_typed {
            vec![self.phrase.as_str()]
        } else {
            self.words.iter().map(String::as_str).collect()
        };
        let first = if as_typed {
            phrase
        } else {
            looked_for
                .iter()
                .filter_map(|word| Fit::best(&folded, word))
                .min()
        };
        let hit = first.map_or(0, |(_, at)| from[at]);
        let start = window_start(text, hit);
        let end = window_end(text, start);
        // The matches in the window, in `text`'s own bytes.
        let mut marks: Vec<(usize, usize)> = Vec::new();
        for word in looked_for {
            for (at, found) in folded.match_indices(word) {
                let (a, last) = (from[at], from[at + found.len() - 1]);
                let mut b = from[at + found.len()];
                if b == last {
                    b += text[b..].chars().next().map_or(0, char::len_utf8);
                }
                if a >= end {
                    break;
                }
                if a >= start {
                    marks.push((a, b.min(end)));
                }
            }
        }
        marks.sort_unstable();
        let mut pieces: Vec<String> = Vec::new();
        let mut plain = String::from(if start > 0 { "…" } else { "" });
        let mut at = start;
        for (a, b) in marks {
            let a = a.max(at);
            if b <= a {
                continue;
            }
            if a == at && !pieces.is_empty() {
                // Two matches side by side are one.
                if let Some(last) = pieces.last_mut() {
                    last.push_str(&text[a..b]);
                }
            } else {
                plain.push_str(&text[at..a]);
                pieces.push(std::mem::take(&mut plain));
                pieces.push(text[a..b].to_string());
            }
            at = b;
        }
        plain.push_str(&text[at..end]);
        if end < text.len() {
            plain.push('…');
        }
        pieces.push(plain);
        pieces
    }
}

/// Where the shown piece begins: a little before the match, at a word.
fn window_start(text: &str, hit: usize) -> usize {
    let Some((far, _)) = text[..hit].char_indices().rev().nth(BEFORE) else {
        return 0;
    };
    text[far..hit]
        .find(' ')
        .map_or(far, |space| far + space + 1)
}

/// Where it ends: at a word too, when one ends near there.
fn window_end(text: &str, start: usize) -> usize {
    let Some((far, _)) = text[start..].char_indices().nth(SHOWN) else {
        return text.len();
    };
    let far = start + far;
    let near = text[start..far].char_indices().rev().nth(BEFORE);
    let near = near.map_or(start, |(at, _)| start + at);
    text[near..far].rfind(' ').map_or(far, |space| near + space)
}

/// How a match sits among the letters around it, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Whole,
    Start,
    Inside,
}

impl Fit {
    /// The best place `word` stands in `text`, the first of equals.
    fn best(text: &str, word: &str) -> Option<(Self, usize)> {
        let mut best: Option<(Self, usize)> = None;
        for (at, _) in text.match_indices(word) {
            let joined = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            let fit = if joined(text[..at].chars().next_back()) {
                Self::Inside
            } else if joined(text[at + word.len()..].chars().next()) {
                Self::Start
            } else {
                return Some((Self::Whole, at));
            };
            if best.is_none_or(|(known, _)| fit < known) {
                best = Some((fit, at));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(typed: &str, text: &str) -> Option<u8> {
        Query::new(typed).unwrap().rank(&fold(&plain(text)))
    }

    fn excerpt(typed: &str, text: &str) -> Vec<String> {
        Query::new(typed).unwrap().excerpt(&plain(text))
    }

    #[test]
    fn a_whole_word_comes_before_a_start_and_a_start_before_the_middle() {
        assert_eq!(rank("foot", "On foot."), Some(0));
        assert_eq!(rank("foot", "The footer"), Some(1));
        assert_eq!(rank("map tile", "Tiles of the map"), Some(2));
        assert_eq!(rank("foot", "Barefoot"), Some(3));
        assert_eq!(rank("foot map", "Barefoot on the map"), Some(4));
        // Its letters are there, in order, but the word is not.
        assert_eq!(
            rank("foot", "for an action this build no longer has: t"),
            None
        );
        assert!(Query::new(" a ").is_none());
        assert!(Query::new("\u{200c}\u{200c}\u{200c}").is_none());
    }

    #[test]
    fn persian_is_found_however_it_was_typed() {
        // Arabic yeh and kaf, and the Persian ones.
        assert_eq!(rank("يک کتاب", "یك كتاب خوب"), Some(0));
        // With and without the joiner, vowel marks and the stretch.
        assert_eq!(rank("میخواهم", "من می\u{200c}خواهم"), Some(0));
        assert_eq!(rank("می\u{200c}خواهم", "من میخواهم"), Some(0));
        assert_eq!(rank("سلام", "سَـلام"), Some(0));
        assert_eq!(rank("۱۴۰۵", "سال 1405"), Some(0));
        assert_eq!(rank("cafe", "Café"), Some(0));
    }

    #[test]
    fn the_match_is_marked_in_the_persons_own_letters() {
        assert_eq!(
            excerpt("کتابها", "این كتاب\u{200c}ها را بخوان"),
            ["این ", "كتاب\u{200c}ها", " را بخوان"]
        );
        assert_eq!(
            excerpt("map", "The **map** and the maps"),
            ["The ", "map", " and the ", "map", "s"]
        );
        assert_eq!(excerpt("strasse", "Straße 5"), ["", "Straße", " 5"]);
        assert_eq!(excerpt("ab bc", "abc"), ["", "abc", ""]);
        let long = format!(
            "{} the needle {}",
            "before ".repeat(40),
            "after ".repeat(80)
        );
        let pieces = excerpt("needle", &long);
        assert_eq!(pieces[1], "needle");
        assert!(pieces[0].starts_with("…before ") && pieces[0].ends_with(" the "));
        assert!(pieces[2].ends_with('…'));
        assert!(pieces.concat().chars().count() < 200);
    }
}
