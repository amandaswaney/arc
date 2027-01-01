//! Plays a small scene on the notch (`characters.rs`). Its pieces are drawn
//! once, all on one surface; from then on Windows' compositor moves them, so
//! the app does nothing until the scene ends and all of it goes again.

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::UI::Composition::{CompositionDrawingSurface, CompositionEasingFunction, CompositionStretch, Compositor, ContainerVisual, Visual};
use windows::core::{HSTRING, Interface, Result};

use super::device::RenderDevice;
use crate::characters::{Key, Node, Scene};
use crate::config::Theme;
use crate::layout::RectF;
use crate::ui::painter::{Align, TextCache, TextStyle, draw_on};

/// The surface the pieces are on is this wide at most (px), unless one is wider.
const SHEET_W: f32 = 512.0;
/// Clear pixels between two pieces.
const APART: f32 = 2.0;
/// The time's place around the point the scene moves (units), and its text.
const CLOCK: (f32, f32) = (96.0, 40.0);
/// As large in the closed notch as the clock always is.
const CLOCK_TEXT: f32 = 27.0;

/// A scene on its way. The pieces go with it.
pub struct Stage {
    pub root: ContainerVisual,
    _sheet: CompositionDrawingSurface,
    _clock: CompositionDrawingSurface,
}

/// Where each piece goes on the sheet (px), and how large the sheet is.
pub fn places(sizes: &[(f32, f32)]) -> (Vec<(f32, f32)>, (f32, f32)) {
    let wide = sizes.iter().map(|s| s.0 + APART).fold(SHEET_W, f32::max);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b].1.total_cmp(&sizes[*a].1));
    let mut at = vec![(0.0, 0.0); sizes.len()];
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0f32);
    for i in order {
        let (w, h) = (sizes[i].0 + APART, sizes[i].1 + APART);
        if x + w > wide {
            (x, y, row) = (0.0, y + row, 0.0);
        }
        at[i] = (x, y);
        x += w;
        row = row.max(h);
    }
    (at, (wide, y + row))
}

impl Stage {
    /// `time` is what the clock says; `scale` is how many pixels a unit is.
    pub fn new(dev: &RenderDevice, cache: &TextCache, theme: &Theme, scene: &Scene, time: &str, scale: f32) -> Result<Stage> {
        // Surfaces of its own, so all of their memory goes with it.
        let dev = &dev.apart();
        let c = &dev.compositor;
        let sizes: Vec<(f32, f32)> = scene.pieces.iter().map(|p| ((p.r[2] * p.z * scale).ceil().max(1.0), (p.r[3] * p.z * scale).ceil().max(1.0))).collect();
        let (at, (w, h)) = places(&sizes);
        let sheet = dev.create_surface(w, h)?;
        draw_on(&sheet, &dev.dwrite, cache, theme, 1.0, |p| {
            for ((piece, (x, y)), (w, h)) in scene.pieces.iter().zip(&at).zip(&sizes) {
                let [vx, vy, vw, vh] = piece.r;
                let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vx} {vy} {vw} {vh}" preserveAspectRatio="none">{}</svg>"#, piece.svg);
                if let Err(e) = p.svg_once(&svg, RectF { x: *x, y: *y, w: *w, h: *h }) {
                    crate::log::debug(&format!("scene {}: a piece is missing: {e}", scene.id));
                }
            }
        })?;
        let clock = dev.create_surface((CLOCK.0 * scale).ceil(), (CLOCK.1 * scale).ceil())?;
        draw_on(&clock, &dev.dwrite, cache, theme, scale, |p| {
            let st = TextStyle { size: CLOCK_TEXT, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() };
            p.text(time, RectF { x: 0.0, y: 0.0, w: CLOCK.0, h: CLOCK.1 }, &st);
        })?;

        let root = c.CreateContainerVisual()?;
        root.SetScale(Vector3 { x: scale, y: scale, z: 1.0 })?;
        let b = Builder { c, scene, sheet: &sheet, clock: &clock, at: &at, sizes: &sizes, even: c.CreateLinearEasingFunction()?.cast()? };
        b.children(&root, &scene.tree)?;
        Ok(Stage { root, _sheet: sheet, _clock: clock })
    }
}

struct Builder<'a> {
    c: &'a Compositor,
    scene: &'a Scene,
    sheet: &'a CompositionDrawingSurface,
    clock: &'a CompositionDrawingSurface,
    at: &'a [(f32, f32)],
    sizes: &'a [(f32, f32)],
    even: CompositionEasingFunction,
}

impl Builder<'_> {
    fn children(&self, on: &ContainerVisual, n: &Node) -> Result<()> {
        for child in &n.c {
            if child.clock.is_some() {
                let r = RectF { x: -CLOCK.0 / 2.0, y: -CLOCK.1 / 2.0, w: CLOCK.0, h: CLOCK.1 };
                let size = self.clock.Size()?;
                self.picture(on, self.clock, r, (0.0, 0.0), (size.Width, size.Height))?;
            } else if let Some(i) = child.i {
                let [x, y, w, h] = self.scene.pieces[i].r;
                self.picture(on, self.sheet, RectF { x, y, w, h }, self.at[i], self.sizes[i])?;
            } else {
                let v = self.c.CreateContainerVisual()?;
                self.move_it(&v.cast()?, &child.k)?;
                self.children(&v, child)?;
                on.Children()?.InsertAtTop(&v)?;
            }
        }
        Ok(())
    }

    /// The part of `s` at `at`, `size` px large, shown at `r` (units).
    fn picture(&self, on: &ContainerVisual, s: &CompositionDrawingSurface, r: RectF, at: (f32, f32), size: (f32, f32)) -> Result<()> {
        let b = self.c.CreateSurfaceBrushWithSurface(s)?;
        b.SetStretch(CompositionStretch::None)?;
        b.SetHorizontalAlignmentRatio(0.0)?;
        b.SetVerticalAlignmentRatio(0.0)?;
        let k = Vector2 { x: r.w / size.0, y: r.h / size.1 };
        b.SetScale(k)?;
        b.SetOffset(Vector2 { x: -at.0 * k.x, y: -at.1 * k.y })?;
        let v = self.c.CreateSpriteVisual()?;
        v.SetBrush(&b)?;
        v.SetOffset(Vector3 { x: r.x, y: r.y, z: 0.0 })?;
        v.SetSize(Vector2 { x: r.w, y: r.h })?;
        on.Children()?.InsertAtTop(&v)
    }

    /// Starts what changes in `keys`; what doesn't is only set.
    fn move_it(&self, v: &Visual, keys: &[Key]) -> Result<()> {
        let Some(first) = keys.first() else { return Ok(()) };
        let length = TimeSpan { duration: (self.scene.secs * 10_000_000.0) as i64 };
        let changes = |f: fn(&Key) -> f32| keys.iter().any(|k| (f(k) - f(first)).abs() > 1e-4);
        let (offset, size) = (|k: &Key| Vector3 { x: k.1, y: k.2, z: 0.0 }, |k: &Key| Vector3 { x: k.4, y: k.5, z: 1.0 });
        if changes(|k| k.1) || changes(|k| k.2) {
            let a = self.c.CreateVector3KeyFrameAnimation()?;
            for k in keys {
                a.InsertKeyFrameWithEasingFunction(k.0, offset(k), &self.even)?;
            }
            a.SetDuration(length)?;
            v.StartAnimation(&HSTRING::from("Offset"), &a)?;
        } else {
            v.SetOffset(offset(first))?;
        }
        if changes(|k| k.4) || changes(|k| k.5) {
            let a = self.c.CreateVector3KeyFrameAnimation()?;
            for k in keys {
                a.InsertKeyFrameWithEasingFunction(k.0, size(k), &self.even)?;
            }
            a.SetDuration(length)?;
            v.StartAnimation(&HSTRING::from("Scale"), &a)?;
        } else {
            v.SetScale(size(first))?;
        }
        let one = |name: &str, f: fn(&Key) -> f32| -> Result<()> {
            let a = self.c.CreateScalarKeyFrameAnimation()?;
            for k in keys {
                a.InsertKeyFrameWithEasingFunction(k.0, f(k), &self.even)?;
            }
            a.SetDuration(length)?;
            v.StartAnimation(&HSTRING::from(name), &a)
        };
        if changes(|k| k.3) { one("RotationAngleInDegrees", |k| k.3)? } else { v.SetRotationAngleInDegrees(first.3)? }
        if changes(|k| k.6) { one("Opacity", |k| k.6)? } else { v.SetOpacity(first.6)? }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_never_lie_over_each_other_on_the_sheet() {
        for s in crate::characters::all() {
            let sizes: Vec<(f32, f32)> = s.pieces.iter().map(|p| ((p.r[2] * p.z * 1.5).ceil(), (p.r[3] * p.z * 1.5).ceil())).collect();
            let (at, (w, h)) = places(&sizes);
            for i in 0..at.len() {
                assert!(at[i].0 + sizes[i].0 <= w && at[i].1 + sizes[i].1 <= h, "{}: {i} fits", s.id);
                for j in 0..i {
                    let apart = at[i].0 + sizes[i].0 <= at[j].0 || at[j].0 + sizes[j].0 <= at[i].0 || at[i].1 + sizes[i].1 <= at[j].1 || at[j].1 + sizes[j].1 <= at[i].1;
                    assert!(apart, "{}: {i} and {j}", s.id);
                }
            }
            // All of a scene's pictures, on a laptop at 150%.
            assert!(w * h * 4.0 < 1.5 * 1024.0 * 1024.0, "{}: {} KB", s.id, w * h * 4.0 / 1024.0);
        }
    }
}
