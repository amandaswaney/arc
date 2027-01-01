pub mod cards;
pub mod device;
pub mod image;
pub mod island;
pub mod lost;
pub mod panes;
pub mod rim;
pub mod sheet;
pub mod shoulder;
pub mod stage;

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::config::Rgba;

/// What a piece of glass holds, and so how dense it has to be at least.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Layer {
    /// Icons: as clear as the theme has it.
    Dock,
    /// The dock with a window or a bright picture behind it: its white words
    /// have to stand out there.
    DockOver,
    /// The closed notch: one short line of words.
    Notch,
    /// Menus, the open notch, Start: words to read.
    #[default]
    Panel,
}

impl Layer {
    /// The least opacity of its tint, with Windows' blur behind it or without.
    fn least(self, blur: bool) -> u8 {
        match (self, blur) {
            (Layer::Dock, true) => 0,
            (Layer::Dock, false) => 0x40,
            (Layer::DockOver, true) => 0x90,
            (Layer::DockOver, false) => 0xA0,
            (Layer::Notch, true) => 0x4D,
            (Layer::Notch, false) => 0x80,
            (Layer::Panel, true) => 0x72,
            (Layer::Panel, false) => 0xC8,
        }
    }
}

/// Windows' "Transparency effects" switch (Settings > Personalisation >
/// Colours). When it is off, Windows draws every blur as a flat colour.
pub fn transparency_enabled() -> bool {
    let mut v = 1u32;
    let mut len = size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut len),
        )
    };
    r.is_err() || v != 0
}

/// Whether Windows blurs what is behind a window of ours. It takes the
/// transparency effects and Windows 11, which draws that blur; Windows 10
/// draws none, whatever its settings say.
pub fn blur_behind() -> bool {
    blur_behind_on(transparency_enabled() && effects_drawn(), crate::winver::build())
}

/// Set once the glass was seen to be black though Windows said it blurs.
static BLACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Says that asking for the blur gave a black rectangle.
pub fn blur_is_black() {
    BLACK.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether glass that shows `glass` (mean brightness, 0 to 255) has lost what
/// is behind it, with `beside` right next to it. Its tint alone is never so dark.
pub fn lost_its_blur(glass: f32, beside: f32) -> bool {
    beside > 48.0 && glass < beside * 0.3
}

/// Whether Windows draws its effects just now: not on energy saver, nor on a
/// PC without the graphics for it. Asking for the blur then gives a solid,
/// nearly black rectangle, whatever the tint over it.
fn effects_drawn() -> bool {
    if BLACK.load(std::sync::atomic::Ordering::Relaxed) || crate::launch::on_energy_saver() {
        return false;
    }
    let asked = windows::UI::ViewManagement::UISettings::new().and_then(|s| s.AdvancedEffectsEnabled());
    asked.unwrap_or(true)
}

fn blur_behind_on(transparency: bool, build: u32) -> bool {
    transparency && build >= crate::winver::WINDOWS_11
}

/// The glass tint to use on `layer`. Without a blur it gets denser, to keep
/// words readable, unless the user chose how dense it is.
pub fn glass_tint(t: &crate::config::Theme, layer: Layer, blur: bool) -> Rgba {
    let Rgba(r, g, b, a) = t.tint;
    if t.chosen { t.tint } else { Rgba(r, g, b, a.max(layer.least(blur))) }
}

/// How far the island's tint leans towards the music's colour.
const MUSIC_MIX: f32 = 0.45;

/// The island's tint while music plays: leaning towards the music's colour,
/// just as see-through as `base`.
pub fn music_tint(base: Rgba, music: Rgba) -> Rgba {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * MUSIC_MIX).round() as u8;
    Rgba(mix(base.0, music.0), mix(base.1, music.1), mix(base.2, music.2), base.3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_11_blurs_and_only_with_transparency_on() {
        assert!(blur_behind_on(true, 22000) && blur_behind_on(true, 26100));
        assert!(!blur_behind_on(true, 19044), "Windows 10 draws no blur behind a window of ours, whatever its settings say");
        assert!(!blur_behind_on(false, 22631));
    }

    #[test]
    fn music_leans_the_tint_towards_its_colour_and_keeps_the_glass() {
        let base = Rgba(0x10, 0x10, 0x10, 0x99);
        let red = Rgba(0xF0, 0x20, 0x20, 0xFF);
        let t = music_tint(base, red);
        assert_eq!(t.3, base.3, "as see-through as before");
        assert!(t.0 > base.0 && t.0 < red.0 && t.1 > base.1 && t.1 < red.1 && t.2 > base.2 && t.2 < red.2, "{t:?}");
        // Red stays the strongest.
        assert!(t.0 > t.1 && t.0 > t.2);
        // White music (no picture) gives a light grey, never pure white.
        let w = music_tint(base, Rgba(0xFF, 0xFF, 0xFF, 0xFF));
        assert!(w.0 < 0xA0 && w.0 == w.1 && w.1 == w.2, "{w:?}");
    }

    #[test]
    fn black_glass_over_a_bright_picture_has_lost_its_blur() {
        assert!(lost_its_blur(6.0, 120.0) && lost_its_blur(10.0, 60.0));
        assert!(!lost_its_blur(90.0, 120.0), "a light tint over a blur");
        assert!(!lost_its_blur(4.0, 8.0), "over a dark picture nobody can tell");
    }

    #[test]
    fn the_dock_is_the_clearest_and_all_get_denser_without_blur() {
        let t = crate::config::Theme { tint: Rgba(9, 27, 35, 0x2E), ..Default::default() };
        let a = |l, blur| glass_tint(&t, l, blur).3;
        assert_eq!(a(Layer::Dock, true), 0x2E, "as the theme has it");
        for blur in [true, false] {
            assert!(a(Layer::Dock, blur) < a(Layer::Notch, blur) && a(Layer::Notch, blur) < a(Layer::Panel, blur));
        }
        for l in [Layer::Dock, Layer::Notch, Layer::Panel] {
            assert!(a(l, false) > a(l, true), "{l:?}");
        }
        let own = crate::config::Theme { chosen: true, ..t.clone() };
        assert_eq!(glass_tint(&own, Layer::Panel, false), own.tint, "the user's choice stays");
    }
}
pub mod picture;
