//! Where each window was with each set of screens. Plugged in again, a screen
//! gets its windows back. Kept in memory only, and looked at only when another
//! window comes to the front, never by a timer.

use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, IsWindow, SetWindowPlacement, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, WINDOWPLACEMENT, WPF_ASYNCWINDOWPLACEMENT};

use crate::layout::RectI;
use crate::monitors::MonitorInfo;

/// This long after the screens changed, Windows has moved everything (ms).
pub const SETTLES_MS: u32 = 2_500;
/// No more than this many sets of screens.
const SETS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    /// The window's place while it isn't maximised.
    normal: [i32; 4],
    maximised: bool,
}

#[derive(Default)]
pub struct Memory {
    sets: HashMap<String, HashMap<isize, Spot>>,
    /// The screens as they were when last looked at.
    now: String,
    screens: usize,
    /// Places before the last time windows were put back.
    before: Vec<(isize, Spot)>,
    settling: bool,
}

fn key(screens: &[MonitorInfo]) -> String {
    let mut v: Vec<String> = screens.iter().map(|m| format!("{}:{},{},{},{}", m.id, m.rect.left, m.rect.top, m.rect.right, m.rect.bottom)).collect();
    v.sort();
    v.join("|")
}

fn spot(h: isize) -> Option<(Spot, bool)> {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(HWND(h as *mut _), &mut p) }.ok()?;
    let r = p.rcNormalPosition;
    let minimised = p.showCmd == windows::Win32::UI::WindowsAndMessaging::SW_SHOWMINIMIZED.0 as u32;
    Some((Spot { normal: [r.left, r.top, r.right, r.bottom], maximised: p.showCmd == SW_SHOWMAXIMIZED.0 as u32 }, minimised))
}

fn put(h: isize, s: Spot) -> bool {
    let [left, top, right, bottom] = s.normal;
    let rc = RECT { left, top, right, bottom };
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, flags: WPF_ASYNCWINDOWPLACEMENT, rcNormalPosition: rc, showCmd: SW_SHOWNOACTIVATE.0 as u32, ..Default::default() };
    unsafe {
        // Maximised on another screen it goes there only from its normal size.
        let moved = SetWindowPlacement(HWND(h as *mut _), &p).is_ok();
        if s.maximised {
            p.showCmd = SW_SHOWMAXIMIZED.0 as u32;
            let _ = SetWindowPlacement(HWND(h as *mut _), &p);
        }
        moved
    }
}

/// Whether two places are the same but for a few pixels.
fn same(a: Spot, b: Spot) -> bool {
    a.maximised == b.maximised && a.normal.iter().zip(b.normal).all(|(x, y)| (x - y).abs() <= 8)
}

/// Whether `s` is on one of the `screens`: one may be elsewhere than last time.
fn on_a_screen(s: Spot, screens: &[RectI]) -> bool {
    let (x, y) = ((s.normal[0] + s.normal[2]) / 2, (s.normal[1] + s.normal[3]) / 2);
    screens.iter().any(|r| r.contains(x, y))
}

impl Memory {
    /// Notes where the windows are. Not while Windows moves them about.
    pub fn look(&mut self, screens: &[MonitorInfo], windows: impl Iterator<Item = isize>) {
        if self.settling {
            return;
        }
        self.now = key(screens);
        self.screens = screens.len();
        if self.sets.len() >= SETS && !self.sets.contains_key(&self.now) {
            self.sets.clear();
        }
        let set = self.sets.entry(self.now.clone()).or_default();
        let mut all = HashMap::new();
        for h in windows {
            match spot(h) {
                // Minimised, it keeps the place it had.
                Some((s, true)) => drop(all.insert(h, set.get(&h).copied().unwrap_or(s))),
                Some((s, false)) => drop(all.insert(h, s)),
                None => {}
            }
        }
        *set = all;
    }

    /// The screens changed: nothing is noted until `settled`.
    pub fn changing(&mut self) {
        self.settling = true;
    }

    /// Puts windows back where they were with these screens, when there are
    /// more of them than before. How many moved.
    pub fn settled(&mut self, screens: &[MonitorInfo]) -> usize {
        self.settling = false;
        let k = key(screens);
        let more = screens.len() > self.screens;
        let rects: Vec<RectI> = screens.iter().map(|m| m.rect).collect();
        let mut moved = Vec::new();
        if more && k != self.now && let Some(set) = self.sets.get(&k) {
            for (&h, &to) in set {
                let here = unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool();
                let Some((is, false)) = here.then(|| spot(h)).flatten() else { continue };
                if !same(is, to) && on_a_screen(to, &rects) && put(h, to) {
                    moved.push((h, is));
                }
            }
        }
        (self.now, self.screens) = (k, screens.len());
        let n = moved.len();
        if n > 0 {
            self.before = moved;
        }
        n
    }

    /// Back to where they were before `settled` moved them.
    pub fn undo(&mut self) {
        for (h, s) in std::mem::take(&mut self.before) {
            put(h, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(id: &str, left: i32) -> MonitorInfo {
        MonitorInfo { id: id.into(), rect: RectI { left, top: 0, right: left + 1920, bottom: 1080 }, scale: 1.0, primary: left == 0 }
    }

    #[test]
    fn the_same_screens_are_the_same_set_in_any_order() {
        assert_eq!(key(&[mon("a", 0), mon("b", 1920)]), key(&[mon("b", 1920), mon("a", 0)]));
        assert_ne!(key(&[mon("a", 0), mon("b", 1920)]), key(&[mon("a", 0), mon("b", -1920)]), "on the other side");
    }

    #[test]
    fn a_window_goes_back_only_to_a_screen_that_is_there() {
        let s = Spot { normal: [2000, 100, 2800, 700], maximised: false };
        assert!(on_a_screen(s, &[mon("a", 0).rect, mon("b", 1920).rect]) && !on_a_screen(s, &[mon("a", 0).rect]));
        assert!(same(s, Spot { normal: [2003, 98, 2801, 700], ..s }) && !same(s, Spot { maximised: true, ..s }));
    }

    #[test]
    fn fewer_screens_move_nothing() {
        let (two, one) = ([mon("a", 0), mon("b", 1920)], [mon("a", 0)]);
        let mut m = Memory::default();
        m.look(&two, std::iter::empty());
        m.changing();
        m.look(&one, std::iter::once(5));
        assert!(m.sets.len() == 1, "not while they move");
        assert_eq!(m.settled(&one), 0);
        assert_eq!((m.screens, m.settling), (1, false));
    }
}
