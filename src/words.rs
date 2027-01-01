//! The French word a character leaves in the notch: `data\\words.txt`, one per
//! line. Read only when one is due.

use std::path::PathBuf;

const FIRST: &str = include_str!("../res/words.txt");
/// How long a word stays after the visit (ms).
pub const SHOWS_MS: u32 = 6_000;
/// Longer ones don't fit in the closed notch.
const LONGEST: usize = 26;
/// A file larger than this is no list of words.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub word: String,
    pub meaning: String,
    pub example: String,
}

fn path() -> PathBuf {
    crate::config::data_dir().join("words.txt")
}

/// The user's list, written the first time so that it can be changed.
fn list() -> String {
    let p = path();
    let small = std::fs::metadata(&p).map(|m| m.len() <= MAX_BYTES);
    match small {
        Ok(true) => std::fs::read_to_string(&p).unwrap_or_else(|_| FIRST.into()),
        Ok(false) => FIRST.into(),
        Err(_) => {
            let _ = std::fs::write(&p, FIRST);
            FIRST.into()
        }
    }
}

/// Without the tags and entities Anki's cards may have.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.trim().trim_matches('"').chars() {
        match c {
            '<' => {
                tag = true;
                out.push(' ');
            }
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&#39;", "'").replace("&quot;", "\"").replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse(text: &str) -> Vec<Word> {
    let line = |l: &str| {
        let sep = if l.contains('\t') { '\t' } else { '|' };
        let mut v = l.split(sep).map(plain);
        let (word, meaning) = (v.next()?, v.next()?);
        let fits = !word.is_empty() && !meaning.is_empty() && word.chars().count() <= LONGEST;
        fits.then(|| Word { word, meaning, example: v.next().unwrap_or_default() })
    };
    text.trim_start_matches('\u{feff}').lines().filter(|l| !l.starts_with('#')).filter_map(line).collect()
}

/// One of them: each `turn` another, all of them once before any comes again.
fn pick(words: &[Word], turn: u64) -> Option<&Word> {
    let n = words.len() as u64;
    if n == 0 {
        return None;
    }
    // A step that shares no divisor with the count visits every one.
    let gcd = |mut a: u64, mut b: u64| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let step = (n * 2 / 5 + 1..).find(|s| gcd(*s, n) == 1)?;
    words.get((turn % n * (step % n) % n) as usize)
}

/// The next word, if there is a list with any.
pub fn next() -> Option<Word> {
    let words = parse(&list());
    let p = crate::config::data_dir().join("words-turn.txt");
    let turn = std::fs::read_to_string(&p).ok().and_then(|t| t.trim().parse::<u64>().ok()).unwrap_or(0);
    let _ = std::fs::write(&p, (turn + 1).to_string());
    pick(&words, turn).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_list_is_whole_and_every_word_has_a_meaning_and_an_example() {
        let w = parse(FIRST);
        assert!(w.len() > 590, "{}", w.len());
        assert!(w.iter().all(|w| !w.example.is_empty() && !w.word.contains("[[")));
        assert!(w.iter().any(|w| w.word == "le traversier" && w.meaning.starts_with("the ferry")));
    }

    #[test]
    fn an_anki_export_is_read_too() {
        let t = "#separator:tab\n#html:true\nl&#39;enjeu\t<b>the stake</b>,&nbsp;issue\tC'est un <i>enjeu</i> majeur.\nseul\nla loi | the law\n";
        let w = parse(t);
        assert_eq!(w.len(), 2);
        assert_eq!((w[0].word.as_str(), w[0].meaning.as_str(), w[0].example.as_str()), ("l'enjeu", "the stake ,issue".replace(" ,", " , ").as_str(), "C'est un enjeu majeur."));
        assert_eq!((w[1].word.as_str(), w[1].example.as_str()), ("la loi", ""));
    }

    #[test]
    fn every_word_comes_once_before_any_comes_again() {
        for n in [1usize, 2, 5, 600, 601] {
            let words: Vec<Word> = (0..n).map(|i| Word { word: i.to_string(), meaning: "m".into(), example: String::new() }).collect();
            let seen: std::collections::HashSet<_> = (0..n as u64).map(|t| pick(&words, t).unwrap().word.clone()).collect();
            assert_eq!(seen.len(), n);
        }
        assert_eq!(pick(&[], 3), None);
    }
}
