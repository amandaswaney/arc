//! Icons growing under the pointer, the nearest most.

/// How much larger the icon right under the pointer gets.
pub const GROWTH: f32 = 0.35;
/// How far the effect reaches, in buttons.
const REACH: f32 = 2.0;
/// One frame, and how much the effect comes or goes in it.
pub const FRAME_MS: u32 = 15;
const STEP: f32 = 0.125;

/// The effect on one dock: the pointer's place along it (DIP), and how far
/// the effect has come in (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lens {
    pub at: f32,
    pub strength: f32,
    pub on: bool,
}

impl Lens {
    /// How large the icon centred at `centre` is, buttons being `cell` long.
    pub fn scale(&self, centre: f32, cell: f32) -> f32 {
        let d = ((centre - self.at) / cell).abs() / REACH;
        if d >= 1.0 || self.strength <= 0.0 {
            return 1.0;
        }
        let near = (d * std::f32::consts::FRAC_PI_2).cos();
        1.0 + GROWTH * self.eased() * near * near
    }

    /// Starts and ends gently.
    fn eased(&self) -> f32 {
        self.strength * self.strength * (3.0 - 2.0 * self.strength)
    }

    /// The next frame; `None` when the effect is fully in or out. A `pace`
    /// over 1 takes longer (see `BarSpeed`).
    pub fn step(self, pace: f32) -> Option<Lens> {
        let to = if self.on { 1.0 } else { 0.0 };
        let by = STEP / pace.max(0.1);
        let strength = if self.on { (self.strength + by).min(1.0) } else { (self.strength - by).max(0.0) };
        (self.strength != to).then_some(Lens { strength, ..self })
    }
}

/// How much larger the icon right under the pointer gets on a dock whose
/// icons push each other apart.
pub const SPREAD: f32 = 1.6;
/// How far that reaches, in icons to each side.
const SPREAD_REACH: f32 = 3.0;

/// 1 under the pointer, 0 from `d` = 1 on.
fn falloff(d: f32) -> f32 {
    let d = d.abs().min(1.0);
    1.0 - 3.0 * d * d + 2.0 * d * d * d
}

/// Its integral from 0 to `u`.
fn pushed(u: f32) -> f32 {
    let d = u.abs().min(1.0);
    (d - d * d * d + d * d * d * d / 2.0).copysign(u)
}

/// A dock as an elastic band, stretched around the pointer: icons there grow
/// and push the others aside, and both its ends move out as far, so that it
/// stays centred. Nothing ever overlaps or jumps, as each place follows from
/// the pointer's alone. (The sums are Muelle's, MIT; see THIRD-PARTY.md.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    at: f32,
    reach: f32,
    strength: f32,
    /// Keeps the middle where it is.
    centre: f32,
}

impl Spread {
    /// For a dock from `start` on, `len` long at rest, its icons `pitch` apart.
    pub fn new(lens: &Lens, start: f32, len: f32, pitch: f32) -> Spread {
        let mut s = Spread { at: lens.at.clamp(start, start + len.max(0.0)), reach: SPREAD_REACH * pitch.max(1.0), strength: (SPREAD - 1.0) * lens.eased(), centre: 0.0 };
        s.centre = -(s.shift(start) + s.shift(start + len)) / 2.0;
        s
    }

    /// The most either end moves out.
    pub fn room(pitch: f32) -> f32 {
        ((SPREAD - 1.0) * SPREAD_REACH * pitch / 2.0).ceil()
    }

    fn shift(&self, x: f32) -> f32 {
        self.strength * self.reach * pushed((x - self.at) / self.reach) + self.centre
    }

    /// Where the point that rests at `x` is now.
    pub fn place(&self, x: f32) -> f32 {
        x + self.shift(x)
    }

    /// How large an icon that rests around `centre` is now.
    pub fn scale(&self, centre: f32) -> f32 {
        1.0 + self.strength * falloff((centre - self.at) / self.reach)
    }

    pub fn is_flat(&self) -> bool {
        self.strength <= 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PITCH: f32 = 58.0;

    fn icons(at: f32, strength: f32) -> (Spread, Vec<(f32, f32)>) {
        let s = Spread::new(&Lens { at, strength, on: true }, 100.0, 11.0 * PITCH + 20.0, PITCH);
        let v = (0..11).map(|i| 110.0 + PITCH * (i as f32 + 0.5)).map(|c| (s.place(c), s.scale(c))).collect();
        (s, v)
    }

    #[test]
    fn spread_icons_never_overlap_and_the_dock_stays_centred() {
        for at in (100..760).step_by(7) {
            for strength in [0.3, 1.0] {
                let (s, v) = icons(at as f32, strength);
                for w in v.windows(2) {
                    let gap = (w[1].0 - w[1].1 * 24.0) - (w[0].0 + w[0].1 * 24.0);
                    assert!(gap > 5.0, "{at}: {gap}");
                }
                let (left, right) = (100.0 - s.place(100.0), s.place(758.0) - 758.0);
                assert!((left - right).abs() < 0.01 && left >= 0.0 && left <= Spread::room(PITCH), "{at}: {left} {right}");
            }
        }
    }

    #[test]
    fn at_rest_nothing_moves_and_under_the_pointer_it_is_largest() {
        let (s, v) = icons(300.0, 0.0);
        assert!(s.is_flat() && v.iter().all(|(_, k)| *k == 1.0));
        assert_eq!(s.place(123.0), 123.0);
        let centre = 110.0 + PITCH * 4.5;
        assert!((icons(centre, 1.0).1[4].1 - SPREAD).abs() < 1e-4);
        assert_eq!(icons(centre, 1.0).1[9].1, 1.0, "far ones stay as they are");
    }

    #[test]
    fn the_icon_under_the_pointer_grows_most_and_far_ones_not_at_all() {
        let l = Lens { at: 100.0, strength: 1.0, on: true };
        assert!((l.scale(100.0, 36.0) - (1.0 + GROWTH)).abs() < 1e-5);
        let (near, next) = (l.scale(136.0, 36.0), l.scale(160.0, 36.0));
        assert!(near > next && next > 1.0);
        assert_eq!(l.scale(200.0, 36.0), 1.0);
        assert_eq!(Lens { strength: 0.0, ..l }.scale(100.0, 36.0), 1.0);
    }

    fn run(mut l: Lens, pace: f32) -> (f32, i32) {
        let mut n = 0;
        while let Some(next) = l.step(pace) {
            (l, n) = (next, n + 1);
        }
        (l.strength, n)
    }

    #[test]
    fn it_comes_and_goes_in_steps_and_then_rests() {
        assert_eq!(run(Lens { at: 0.0, strength: 0.0, on: true }, 1.0), (1.0, 8));
        assert_eq!(run(Lens { at: 0.0, strength: 1.0, on: false }, 1.0), (0.0, 8));
    }

    #[test]
    fn a_calm_dock_zooms_in_more_steps_and_a_quick_one_in_fewer() {
        let steps = |pace| run(Lens { at: 0.0, strength: 0.0, on: true }, pace);
        assert_eq!(steps(1.5).0, 1.0);
        assert!(steps(1.5).1 > 8 && steps(0.6).1 < 8, "{:?} {:?}", steps(1.5), steps(0.6));
    }
}
