//! Who visits the notch while nothing goes on, and when. What they do is in
//! res/scenes.json: pieces (small SVGs), a tree of them, and where each goes.

use std::sync::OnceLock;

use serde::Deserialize;

/// Somebody comes on the hour. Is something else in the notch then, they try
/// again each minute for so long (minutes).
const LATE: u32 = 10;

/// Whether this is a minute to come in. A PC that slept may ask at any time.
pub fn is_time(minute: u32) -> bool {
    minute < LATE
}

/// How long until somebody comes, or tries to again (ms); `came`: just now.
pub fn wait_ms(minute: u32, second: u32, came: bool) -> u32 {
    if !came && minute < LATE - 1 {
        return 60_000;
    }
    // A moment after the hour: timers may be a little early.
    ((60 - minute.min(59)) * 60 - second.min(59)) * 1000 + 400
}

/// From now to the next full hour (ms).
pub fn until_the_hour() -> u32 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    wait_ms(now.minute(), now.second(), true)
}

/// The last moment stays so long before the clock comes back (ms).
pub const LINGER_MS: u32 = 1400;
/// The size scenes are drawn for (units).
pub const SIZE: (f32, f32) = (280.0, 64.0);
/// How much the scene keeps clear at its left, so the clock has room at the right (units).
const LEFT: f32 = 12.0;

/// How a scene fits in the closed notch's body, `w` x `h` (DIP): the size of
/// one unit, and where the scene starts.
pub fn fit(w: f32, h: f32) -> (f32, f32) {
    let k = (h / SIZE.1).min(w / (SIZE.0 + LEFT + 6.0));
    (k, LEFT * k)
}

#[derive(Deserialize, Debug)]
pub struct Scene {
    pub id: String,
    pub when: When,
    pub secs: f32,
    pub pieces: Vec<Piece>,
    pub tree: Node,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum When {
    #[serde(rename = "year")]
    Year,
    #[serde(rename = "oct")]
    October,
    #[serde(rename = "winter")]
    Winter,
}

impl When {
    fn in_month(self, month: u32) -> bool {
        match self {
            When::Year => true,
            When::October => month == 10,
            When::Winter => month >= 11,
        }
    }
}

#[derive(Deserialize, Debug)]
pub struct Piece {
    /// x, y, width and height in the units of what it hangs on.
    pub r: [f32; 4],
    /// How much larger it is drawn than that.
    pub z: f32,
    pub svg: String,
}

/// Time (0 to 1), x, y, degrees, width and height (1 = as drawn), and how much
/// of it shows.
#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Key(pub f32, pub f32, pub f32, pub f32, pub f32, pub f32, #[serde(default = "whole")] pub f32);

fn whole() -> f32 {
    1.0
}

/// A piece (`i`), the time (`clock`), or what moves with everything on it.
#[derive(Deserialize, Debug, Default)]
pub struct Node {
    #[serde(default)]
    pub i: Option<usize>,
    #[serde(default)]
    pub clock: Option<u8>,
    #[serde(default)]
    pub k: Vec<Key>,
    #[serde(default)]
    pub c: Vec<Node>,
}

/// All of them. Read only once somebody comes.
pub fn all() -> &'static [Scene] {
    static ALL: OnceLock<Vec<Scene>> = OnceLock::new();
    ALL.get_or_init(|| {
        serde_json::from_str(include_str!("../res/scenes.json")).unwrap_or_else(|e| {
            crate::log::debug(&format!("the scenes can't be read: {e}"));
            Vec::new()
        })
    })
}

/// Who comes next in `month`: another than `last`, and in October and winter
/// every second time one of the season's.
pub fn next(all: &[Scene], month: u32, last: Option<usize>, turn: usize) -> Option<usize> {
    let season: Vec<usize> = (0..all.len()).filter(|i| all[*i].when != When::Year && all[*i].when.in_month(month)).collect();
    let year: Vec<usize> = (0..all.len()).filter(|i| all[*i].when == When::Year).collect();
    let from = if season.is_empty() || turn % 2 == 1 { year } else { season };
    if from.is_empty() {
        return None;
    }
    let i = from[turn / 2 % from.len()];
    if Some(i) == last && from.len() > 1 { Some(from[(turn / 2 + 1) % from.len()]) } else { Some(i) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_come_on_the_hour_and_try_again_for_ten_minutes() {
        assert_eq!(wait_ms(59, 30, true), 30_400);
        assert_eq!(wait_ms(0, 0, true), 3_600_400, "once an hour");
        assert_eq!(wait_ms(3, 20, false), 60_000, "music played: a minute later");
        assert_eq!(wait_ms(9, 0, false), 51 * 60_000 + 400, "too late for this hour");
        assert!(is_time(0) && is_time(9) && !is_time(10) && !is_time(59));
    }

    fn walk(n: &Node, f: &mut impl FnMut(&Node)) {
        f(n);
        n.c.iter().for_each(|c| walk(c, f));
    }

    #[test]
    fn every_scene_is_whole() {
        let ids: Vec<&str> = all().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["wolf", "fox", "wiz", "astro", "ghost", "bat", "pump", "santa", "snow"]);
        for s in all() {
            assert!((5.0..=10.0).contains(&s.secs), "{}", s.id);
            let (mut used, mut clocks) = (vec![0; s.pieces.len()], 0);
            walk(&s.tree, &mut |n| {
                if let Some(i) = n.i {
                    used[i] += 1;
                }
                clocks += usize::from(n.clock.is_some());
                assert!(n.i.is_some() || n.clock.is_some() || !n.k.is_empty(), "{}: nothing", s.id);
                // In order, from the start; what moves goes to the end.
                assert!(n.k.windows(2).all(|w| w[0].0 < w[1].0), "{}", s.id);
                if n.k.len() > 1 {
                    assert!(n.k[0].0 == 0.0 && n.k[n.k.len() - 1].0 == 1.0, "{}", s.id);
                }
                assert!(n.k.iter().all(|k| (0.0..=1.0).contains(&k.6)), "{}", s.id);
            });
            assert!(used.iter().all(|n| *n == 1), "{}: each piece once", s.id);
            assert_eq!(clocks, 1, "{}: the time shows", s.id);
            assert!(s.pieces.iter().all(|p| p.r[2] > 0.0 && p.r[3] > 0.0 && p.z > 0.0 && !p.svg.contains("class=")), "{}", s.id);
        }
    }

    #[test]
    fn the_seasons_visitors_keep_to_their_months() {
        let who = |month| {
            let mut last = None;
            (0..40).map(|t| { last = next(all(), month, last, t); all()[last.unwrap()].id.clone() }).collect::<std::collections::BTreeSet<_>>()
        };
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(who(5), set(&["wolf", "fox", "wiz", "astro"]));
        assert_eq!(who(10), set(&["wolf", "fox", "wiz", "astro", "ghost", "bat", "pump"]));
        assert_eq!(who(12), set(&["wolf", "fox", "wiz", "astro", "santa", "snow"]));
        assert_eq!(next(&[], 5, None, 0), None);
    }

    #[test]
    fn nobody_comes_twice_in_a_row() {
        for month in [1, 10, 12] {
            let mut last = None;
            for t in 0..50 {
                let n = next(all(), month, last, t);
                assert_ne!(n, last, "month {month}, turn {t}");
                last = n;
            }
        }
    }
}
