//! The bright edge of the glass: a thin line that catches the light at the top
//! left and again at the bottom right, and a wide faint one inside it, as if
//! the glass bent there. Windows blurs what is behind the glass; this is only
//! painted on top, by the compositor, and costs nothing while nothing moves.

use windows::Foundation::Numerics::Vector2;
use windows::UI::Composition::{CompositionGeometry, CompositionShape, Compositor, ContainerVisual, InsetClip, ShapeVisual};
use windows::core::{Interface, Result};

use super::panes::color;
use super::shoulder::Edge;
use crate::config::Rgba;

/// Where along the line (0 to 1, top left to bottom right) it is how bright.
const LIGHT: [(f32, u8); 5] = [(0.0, 0xD8), (0.28, 0x58), (0.62, 0x38), (0.86, 0x70), (1.0, 0xB8)];
/// The line's width and the bend's (DIP). Half of each is cut off by the
/// glass's own edge.
const LINE: f32 = 2.2;
const BEND: f32 = 13.0;
const BEND_ALPHA: u8 = 0x12;
/// On light glass white lines alone would vanish: one dark and thin behind them.
const DARK: Rgba = Rgba(0x1E, 0x4A, 0x5C, 0x40);

pub struct Rim {
    shapes: ShapeVisual,
    clip: InsetClip,
    dark: windows::UI::Composition::CompositionSpriteShape,
    lines: Vec<(windows::UI::Composition::CompositionSpriteShape, f32)>,
}

impl Rim {
    /// Along `geometry`, in the coordinates of `island`, under what it shows.
    pub fn new(c: &Compositor, island: &ContainerVisual, above: &windows::UI::Composition::Visual, geometry: &CompositionGeometry) -> Result<Rim> {
        let shapes = c.CreateShapeVisual()?;
        shapes.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        let clip = c.CreateInsetClip()?;
        shapes.SetClip(&clip)?;
        let mut lines = Vec::new();
        for (width, bend) in [(BEND, true), (LINE, false)] {
            let s = c.CreateSpriteShapeWithGeometry(geometry)?;
            if bend {
                s.SetStrokeBrush(&c.CreateColorBrushWithColor(color(Rgba(0xFF, 0xFF, 0xFF, BEND_ALPHA)))?)?;
            } else {
                s.SetStrokeBrush(&light(c)?)?;
            }
            lines.push((s, width));
        }
        let dark = c.CreateSpriteShapeWithGeometry(geometry)?;
        let all = shapes.Shapes()?;
        for s in [&lines[0].0, &dark, &lines[1].0] {
            all.Append(&s.cast::<CompositionShape>()?)?;
        }
        island.Children()?.InsertAbove(&shapes, above)?;
        Ok(Rim { shapes, clip, dark, lines })
    }

    /// For a screen scaled by `scale`; `light` glass gets a dark hairline too.
    pub fn set_look(&self, c: &Compositor, scale: f32, on_light: bool) -> Result<()> {
        for (s, width) in &self.lines {
            s.SetStrokeThickness(width * scale)?;
        }
        self.dark.SetStrokeThickness(LINE * scale)?;
        self.dark.SetStrokeBrush(&c.CreateColorBrushWithColor(color(if on_light { DARK } else { Rgba(0, 0, 0, 0) }))?)
    }

    /// Hanging from `edge` with shoulders `s` px wide, it has none beside them:
    /// there the glass goes on.
    pub fn leave_out(&self, edge: Option<Edge>, s: f32) -> Result<()> {
        let at = |e: Edge| if edge == Some(e) { s } else { 0.0 };
        self.clip.SetTopInset(at(Edge::Top))?;
        self.clip.SetBottomInset(at(Edge::Bottom))?;
        self.clip.SetLeftInset(at(Edge::Left))?;
        self.clip.SetRightInset(at(Edge::Right))
    }

    pub fn show(&self, on: bool) -> Result<()> {
        self.shapes.SetIsVisible(on)
    }
}

/// White, as bright as `LIGHT` says from the top left to the bottom right.
fn light(c: &Compositor) -> Result<windows::UI::Composition::CompositionLinearGradientBrush> {
    let b = c.CreateLinearGradientBrush()?;
    b.SetStartPoint(Vector2 { x: 0.0, y: 0.0 })?;
    b.SetEndPoint(Vector2 { x: 1.0, y: 1.0 })?;
    let stops = b.ColorStops()?;
    for (at, a) in LIGHT {
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, color(Rgba(0xFF, 0xFF, 0xFF, a)))?)?;
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_goes_from_one_corner_to_the_other() {
        assert!(LIGHT.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!((LIGHT[0].0, LIGHT[LIGHT.len() - 1].0), (0.0, 1.0));
        // Brightest at the top left, and again at the other end.
        assert!(LIGHT[0].1 > LIGHT[4].1 && LIGHT[4].1 > LIGHT[2].1);
    }
}
