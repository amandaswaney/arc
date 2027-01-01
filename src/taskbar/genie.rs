//! The genie: a window flows into its button as it is minimised, and back out
//! of it. After Muelle's (MIT; see THIRD-PARTY.md): the same curves, strips
//! and timing.
//!
//! Windows lets nobody bend another program's window, so a picture of it is
//! bent: cut into strips that Windows' compositor moves by itself. The picture
//! is taken while the window is still there, and lies exactly over it for a
//! moment, so nothing flickers as the real one goes. It is there in time
//!
//! - when a click on the dock minimises the window: that waits for it;
//! - when the window's own minimise button is pressed: the press is noticed
//!   (`EVENT_SYSTEM_CAPTURESTART`), and the window goes only on release.
//!
//! Minimised in any other way, or faster than the picture comes, a window goes
//! as Windows shows it. Nothing of ours is loaded into other programs.

use std::sync::mpsc::{Receiver, channel};

use windows::Foundation::TimeSpan;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionPropertySet, CompositionStretch, Compositor, ContainerVisual};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_TRANSITIONS_FORCEDISABLED, DwmGetWindowAttribute, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_MINIMIZESTART, GA_ROOT, GetAncestor, GetCursorPos, GetWindowRect, HTMINBUTTON, HWND_TOPMOST, IsWindowVisible,
    KillTimer, PostMessageW, RegisterClassExW, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SendMessageTimeoutW, SetTimer, SetWindowPos, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_NCHITTEST, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, Interface, Result, w};

use super::geometry::Side;
use super::{Host, winwatch};
use crate::events::WM_APP_GENIE;
use crate::layout::{RectF, RectI};
use crate::log;
use crate::render::device::RenderDevice;
use crate::ui::painter::{TextCache, draw_on};

pub(super) const TIMER_GENIE: usize = 21;
/// `WM_APP_GENIE`'s wParam: a picture is ready, a minimise button is pressed,
/// a window (lParam) starts to minimise.
const SHOT: usize = 0;
const PRESSED: usize = 1;
const GOES: usize = 2;

/// How long a window flows (ms).
const FLOWS_MS: u64 = 350;
/// The picture lies over its window for so long before that goes (ms): the
/// compositor has shown it by then.
const SETTLES_MS: u64 = 50;
/// A window that came back is drawn by then, under its picture (ms).
const COVERS_MS: u64 = 180;
/// The minimise button is pressed for no longer than this (ms).
const WAITS_MS: u64 = 1_500;
/// A picture that takes longer isn't worth waiting for (ms).
const SHOT_MS: u64 = 400;
/// Windows whose picture is kept for the way back.
const KEPT: usize = 4;
/// Rows of the screen in each strip, and the most strips.
const STRIP_ROWS: i32 = 3;
const MOST_STRIPS: i32 = 360;
const KEYS: u32 = 30;

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// How far the sides have bent towards the button at `t` (0 to 1).
fn bend(t: f32) -> f32 {
    smoothstep(t / 0.5)
}

/// How far the window has slid into it.
fn slide(t: f32) -> f32 {
    let x = ((t - 0.15) / 0.85).clamp(0.0, 1.0);
    x * x
}

/// A window's picture: premultiplied BGRA, and where it was.
pub(super) struct Picture {
    w: u32,
    h: u32,
    px: Vec<u8>,
    at: RectI,
}

impl Picture {
    /// How bright it is, 0 to 255.
    pub(super) fn brightness(&self) -> f32 {
        let sum: u64 = self.px.chunks_exact(4).map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum();
        sum as f32 / (self.px.len().max(1) as f32 * 0.75)
    }

    /// Half as wide and high: enough for the way back, a quarter of the memory.
    fn halved(&self) -> Picture {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let row = self.w as usize * 4;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let (a, b) = (y * 2 * row, (y * 2 + 1).min(self.h as usize - 1) * row);
            for x in 0..w as usize {
                let (l, r) = (x * 8, ((x * 2 + 1).min(self.w as usize - 1)) * 4);
                for c in 0..4 {
                    let sum: u32 = [a + l + c, a + r + c, b + l + c, b + r + c].iter().map(|i| u32::from(self.px[*i])).sum();
                    px.push((sum / 4) as u8);
                }
            }
        }
        Picture { w, h, px, at: self.at }
    }
}

/// Copies `r` of the screen. 20 to 80 ms: on a thread.
pub(super) fn copy_screen(r: RectI) -> Option<Picture> {
    let (w, h) = (r.width(), r.height());
    if w < 1 || h < 1 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut px = None;
        if let Ok(bmp) = made {
            let was = SelectObject(dc, bmp.into());
            if BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).is_ok() && !bits.is_null() {
                let mut v = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
                v.chunks_exact_mut(4).for_each(|p| p[3] = 0xFF);
                px = Some(v);
            }
            SelectObject(dc, was);
            let _ = DeleteObject(bmp.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        px.map(|px| Picture { w: w as u32, h: h as u32, px, at: r })
    }
}

/// Where a window shows, without the edges that can't be seen.
fn shown_at(h: isize) -> Option<RectI> {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe { DwmGetWindowAttribute(HWND(h as *mut _), DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of_val(&r) as u32) }.ok()?;
    Some(RectI { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
}

fn meet(a: RectI, b: RectI) -> RectI {
    RectI { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) }
}

/// Windows' own animation for `h`: off while ours takes its place.
fn windows_animation(h: isize, on: bool) -> bool {
    let off = BOOL((!on).into());
    unsafe { DwmSetWindowAttribute(HWND(h as *mut _), DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), size_of_val(&off) as u32) }.is_ok()
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// The bent picture, on a window of its own that the pointer goes through.
struct Strips {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    drive: CompositionPropertySet,
    compositor: Compositor,
    travel: f32,
}

impl Drop for Strips {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Strips {
    /// `p` over the place it was taken at, or (`inside`) in `slot`. Right
    /// behind `dock`, on the screen `screen`.
    fn new(dev: &RenderDevice, text: &TextCache, p: &Picture, slot: RectI, screen: RectI, dock: HWND, scale: f32, inside: bool) -> Result<Strips> {
        static CLASS: std::sync::Once = std::sync::Once::new();
        let class = w!("ArcGenie");
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?;
            CLASS.call_once(|| {
                RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(overlay_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            });
            let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            CreateWindowExW(style, class, w!(""), WS_POPUP, screen.left, screen.top, screen.width(), screen.height(), None, None, Some(instance.into()), None)?
        };
        let made = Self::build(dev, text, p, slot, screen, hwnd, scale, inside);
        let (target, drive, travel) = match made {
            Ok(m) => m,
            Err(e) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return Err(e);
            }
        };
        let s = Strips { hwnd, _target: target, drive, compositor: dev.compositor.clone(), travel };
        windows_animation(hwnd.0 as isize, false);
        unsafe {
            let after = if dock.is_invalid() { HWND_TOPMOST } else { dock };
            SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
        }
        Ok(s)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(dev: &RenderDevice, text: &TextCache, p: &Picture, slot: RectI, screen: RectI, hwnd: HWND, scale: f32, inside: bool) -> Result<(DesktopWindowTarget, CompositionPropertySet, f32)> {
        let c = &dev.compositor;
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };
        let root: ContainerVisual = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        target.SetRoot(&root)?;

        // A surface of its own: its memory goes with it.
        let own = dev.apart();
        let (iw, ih) = (p.w as f32, p.h as f32);
        let surface = own.create_surface(iw, ih)?;
        let bmp = crate::render::image::upload_pbgra(&own, p.w, p.h, &p.px)?;
        // Windows 11's round corners: what is past them is not the window.
        let whole = meet(p.at, screen) == screen;
        let corner = if whole || !crate::winver::is_11() { 0.0 } else { 8.0 * scale * iw / p.at.width() as f32 };
        draw_on(&surface, &own.dwrite, text, &crate::config::Theme::default(), 1.0, |q| q.image(&bmp, RectF { x: 0.0, y: 0.0, w: iw, h: ih }, corner))?;

        let f = |v: i32, from: i32| (v - from) as f32;
        let (wl, wt, wr, wb) = (f(p.at.left, screen.left), f(p.at.top, screen.top), f(p.at.right, screen.left), f(p.at.bottom, screen.top));
        let (sl, st, sr, sb) = (f(slot.left, screen.left), f(slot.top, screen.top), f(slot.right, screen.left), f(slot.bottom, screen.top));
        let travel = (sb - wt).max(0.0);
        // Nothing shows below the button.
        root.SetClip(&c.CreateInsetClipWithInsets(0.0, 0.0, 0.0, (screen.height() as f32 - sb).max(0.0))?)?;

        let t = if inside { 1.0 } else { 0.0 };
        let drive = c.CreatePropertySet()?;
        drive.InsertScalar(&HSTRING::from("bend"), bend(t))?;
        drive.InsertScalar(&HSTRING::from("shift"), slide(t) * travel)?;
        let curve = format!(
            "((1 - Cos(3.14159265 * Clamp(((y0 + Min(y1, {sb:.3} - d.shift)) * 0.5 + d.shift - ({wt:.3})) / {span:.3}, 0, 1))) * 0.5 * d.bend)",
            span = (st - wt).max(1.0)
        );
        let offset = format!("Vector3(({wl:.3}) + ({by:.3}) * {curve}, y0 + d.shift, 0)", by = sl - wl);
        let size = format!(
            "Vector3((({wide:.3}) + ({less:.3}) * {curve}) / {iw:.3}, Max(Min(y1, {sb:.3} - d.shift) - y0, 0) / rows, 1)",
            wide = wr - wl,
            less = (sr - sl) - (wr - wl)
        );
        let offset = c.CreateExpressionAnimationWithExpression(&HSTRING::from(offset))?;
        let size = c.CreateExpressionAnimationWithExpression(&HSTRING::from(size))?;
        offset.SetReferenceParameter(&HSTRING::from("d"), &drive)?;
        size.SetReferenceParameter(&HSTRING::from("d"), &drive)?;

        let n = ((wb - wt) as i32 / STRIP_ROWS).clamp(1, MOST_STRIPS);
        let whole_rows = ih == wb - wt;
        let row = |i: i32| {
            let r = i as f32 * ih / n as f32;
            // Full size it is cut on whole rows: the first frame is the window.
            if whole_rows { r.floor() } else { r }
        };
        let per_row = (wb - wt) / ih;
        let all = root.Children()?;
        for i in 0..n {
            let (top, rows) = (row(i), row(i + 1) - row(i));
            let b = c.CreateSurfaceBrushWithSurface(&surface)?;
            b.SetStretch(CompositionStretch::None)?;
            b.SetHorizontalAlignmentRatio(0.0)?;
            b.SetVerticalAlignmentRatio(0.0)?;
            b.SetTransformMatrix(Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: 0.0, m32: -top })?;
            let v = c.CreateSpriteVisual()?;
            // One row more than its own: no seam shows between two strips.
            v.SetSize(Vector2 { x: iw, y: rows + 1.0 })?;
            v.SetBrush(&b)?;
            all.InsertAtTop(&v)?;
            let (y0, y1) = (wt + top * per_row, wt + (top + rows) * per_row);
            for a in [&offset, &size] {
                a.SetScalarParameter(&HSTRING::from("y0"), y0)?;
                a.SetScalarParameter(&HSTRING::from("y1"), y1)?;
            }
            size.SetScalarParameter(&HSTRING::from("rows"), rows)?;
            v.StartAnimation(&HSTRING::from("Offset"), &offset)?;
            v.StartAnimation(&HSTRING::from("Scale"), &size)?;
        }
        Ok((target, drive, travel))
    }

    /// Off it goes: into the button, or out of it.
    fn flow(&self, out: bool) -> Result<()> {
        let even = self.compositor.CreateLinearEasingFunction()?;
        for (name, curve, by) in [("bend", bend as fn(f32) -> f32, 1.0), ("shift", slide, self.travel)] {
            let a = self.compositor.CreateScalarKeyFrameAnimation()?;
            a.SetDuration(TimeSpan { duration: FLOWS_MS as i64 * 10_000 })?;
            for i in 0..=KEYS {
                let t = i as f32 / KEYS as f32;
                a.InsertKeyFrameWithEasingFunction(t, curve(if out { 1.0 - t } else { t }) * by, &even)?;
            }
            self.drive.StartAnimation(&HSTRING::from(name), &a)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// The dock minimises it, as soon as the picture is there.
    Dock,
    /// Its own button is pressed: it may go, or not.
    Button,
}

enum Step {
    /// The picture is being taken.
    Shot(Receiver<Option<Picture>>, Why),
    /// It lies over the window until `until`; then the dock minimises that,
    /// or (`Button`) it is taken away again.
    Over(Strips, Picture, Why),
    Flows(Strips, Option<Picture>),
    /// Out of the button: the window itself comes at the end.
    Back(Strips),
    Covers(#[allow(dead_code)] Strips),
}

struct Flight {
    h: isize,
    bar: usize,
    step: Step,
    until: u64,
}

/// The windows on their way, and the pictures of those that are minimised.
#[derive(Default)]
pub struct Genie {
    flight: Option<Flight>,
    kept: Vec<(isize, Picture)>,
    hook: Option<(HWINEVENTHOOK, HWINEVENTHOOK)>,
}

thread_local! {
    static TARGET: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    let to = TARGET.get();
    if to == 0 || hwnd.is_invalid() {
        return;
    }
    let what = if event == EVENT_SYSTEM_MINIMIZESTART {
        GOES
    } else {
        // Only with the button held: menus and drags take the mouse as well.
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } >= 0 {
            return;
        }
        PRESSED
    };
    let h = unsafe { GetAncestor(hwnd, GA_ROOT) };
    unsafe {
        let _ = PostMessageW(Some(HWND(to as *mut _)), WM_APP_GENIE, WPARAM(what), LPARAM(h.0 as isize));
    }
}

impl Genie {
    /// Listens for minimise buttons, for `bar`; `None` ends it.
    pub(super) fn watch(&mut self, bar: Option<HWND>) {
        if let Some((a, b)) = self.hook.take() {
            unsafe {
                let _ = UnhookWinEvent(a);
                let _ = UnhookWinEvent(b);
            }
        }
        TARGET.set(bar.map_or(0, |h| h.0 as isize));
        if bar.is_some() {
            let on = |e| unsafe { SetWinEventHook(e, e, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
            self.hook = Some((on(EVENT_SYSTEM_CAPTURESTART), on(EVENT_SYSTEM_MINIMIZESTART)));
        }
    }
}

impl Drop for Genie {
    fn drop(&mut self) {
        self.watch(None);
        if let Some(f) = self.flight.take() {
            windows_animation(f.h, true);
        }
    }
}

/// Whether the pointer is on `h`'s minimise button: as the window says itself,
/// or else by where Windows draws its three buttons, the first being that one.
fn on_minimise_button(h: isize) -> bool {
    let w = HWND(h as *mut _);
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return false;
    }
    let mut hit = 0usize;
    let at = LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize);
    let asked = unsafe { SendMessageTimeoutW(w, WM_NCHITTEST, WPARAM(0), at, SMTO_ABORTIFHUNG, 40, Some(&mut hit)) };
    if asked.0 != 0 && hit as u32 == HTMINBUTTON {
        return true;
    }
    let (mut b, mut r) = (RECT::default(), RECT::default());
    let known = unsafe {
        DwmGetWindowAttribute(w, DWMWA_CAPTION_BUTTON_BOUNDS, (&raw mut b).cast(), size_of_val(&b) as u32).is_ok() && GetWindowRect(w, &mut r).is_ok()
    };
    let (x, y) = (p.x - r.left, p.y - r.top);
    let on = known && first_of_three(b.left, b.right, x) && y >= b.top && y < b.bottom;
    log::debug(&format!("genie: pressed, the window says {hit}, its buttons {}..{} x {x} y {y}: {on}", b.left, b.right));
    on
}

/// Whether `x` is on the first of three equal buttons from `left` to `right`.
fn first_of_three(left: i32, right: i32, x: i32) -> bool {
    right - left > 60 && x >= left && x < left + (right - left) / 3
}

impl Host {
    fn genie_on(&self, bar: usize) -> bool {
        self.cfg.genie && self.side == Side::Bottom && crate::ui::hover::animations_on() && self.bars.get(bar).is_some_and(|b| b.dock().is_some())
    }

    fn genie_timer(&self, ms: u64) {
        if let Some(b) = self.bars.first() {
            unsafe {
                SetTimer(Some(b.hwnd), TIMER_GENIE, ms.max(1) as u32, None);
            }
        }
    }

    /// Takes the picture of `h` for its way into dock `bar`. False when it
    /// can't have one: then it goes as Windows shows it.
    fn take_shot(&mut self, h: isize, bar: usize, why: Why) -> bool {
        if !self.genie_on(bar) || self.genie.flight.is_some() || winwatch::is_minimised(h) || winwatch::refuses_messages(h) {
            return false;
        }
        let Some(r) = shown_at(h).map(|r| meet(r, self.bars[bar].monitor.rect)).filter(|r| r.width() > 60 && r.height() > 60) else { return false };
        if !unsafe { IsWindowVisible(HWND(h as *mut _)) }.as_bool() {
            return false;
        }
        let (tx, rx) = channel();
        let to = self.bars[0].hwnd.0 as isize;
        let started = std::thread::Builder::new().name("genie".into()).spawn(move || {
            let _ = tx.send(copy_screen(r));
            unsafe {
                let _ = PostMessageW(Some(HWND(to as *mut _)), WM_APP_GENIE, WPARAM(SHOT), LPARAM(0));
            }
        });
        if started.is_err() {
            return false;
        }
        self.genie.flight = Some(Flight { h, bar, step: Step::Shot(rx, why), until: super::buttons::now_ms() + SHOT_MS });
        self.genie_timer(SHOT_MS);
        true
    }

    /// Minimises `h` with the genie. False when the caller has to do it.
    pub(super) fn genie_minimise(&mut self, h: isize, bar: usize) -> bool {
        self.take_shot(h, bar, Why::Dock)
    }

    /// Brings the minimised `h` back out of its button. False when the caller
    /// has to do it.
    pub(super) fn genie_restore(&mut self, h: isize, bar: usize) -> bool {
        if !winwatch::is_minimised(h) || self.genie.flight.is_some() {
            return false;
        }
        let Some(i) = self.genie.kept.iter().position(|(k, _)| *k == h) else { return false };
        let (_, p) = self.genie.kept.remove(i);
        let screen = self.bars.get(bar).map(|b| b.monitor.rect);
        if !self.genie_on(bar) || screen.is_none_or(|s| meet(p.at, s) != p.at) {
            return false;
        }
        let Some(s) = self.strips(&p, h, bar, true) else { return false };
        if let Err(e) = s.flow(true) {
            log::debug(&format!("genie: {e}"));
            return false;
        }
        self.genie.flight = Some(Flight { h, bar, step: Step::Back(s), until: super::buttons::now_ms() + FLOWS_MS });
        self.genie_timer(FLOWS_MS);
        true
    }

    fn strips(&self, p: &Picture, h: isize, bar: usize, inside: bool) -> Option<Strips> {
        let b = self.bars.get(bar)?;
        let slot = self.icon_of(h, bar)?;
        if slot.top <= p.at.top {
            return None;
        }
        Strips::new(&self.dev, &self.text, p, slot, b.monitor.rect, b.hwnd, b.monitor.scale, inside).map_err(|e| log::debug(&format!("genie: {e}"))).ok()
    }

    pub(super) fn on_genie(&mut self, what: usize, h: isize) {
        match what {
            SHOT => self.genie_has_shot(),
            PRESSED if self.tasks.window(h).is_some() && on_minimise_button(h) => {
                if let Some(bar) = self.bar_of_window(h) {
                    let taken = self.take_shot(h, bar, Why::Button);
                    log::debug(&format!("genie: a minimise button is pressed, picture {taken}"));
                }
            }
            GOES => {
                let Some(mut f) = self.genie.flight.take() else { return };
                f.step = match f.step {
                    Step::Over(s, p, Why::Button) if f.h == h => {
                        if let Err(e) = s.flow(false) {
                            log::debug(&format!("genie: {e}"));
                        }
                        f.until = super::buttons::now_ms() + FLOWS_MS;
                        self.genie_timer(FLOWS_MS);
                        Step::Flows(s, Some(p))
                    }
                    other => other,
                };
                self.genie.flight = Some(f);
            }
            _ => {}
        }
    }

    fn genie_has_shot(&mut self) {
        let Some(f) = self.genie.flight.take() else { return };
        let Step::Shot(rx, why) = &f.step else {
            self.genie.flight = Some(f);
            return;
        };
        let (why, h, bar) = (*why, f.h, f.bar);
        let p = rx.try_recv().ok().flatten();
        // Gone already: the picture shows what was behind it.
        let p = p.filter(|_| !winwatch::is_minimised(h));
        let strips = p.as_ref().and_then(|p| self.strips(p, h, bar, false));
        let (Some(p), Some(s)) = (p, strips) else {
            log::debug("genie: no picture in time");
            if why == Why::Dock {
                winwatch::minimize(h);
            }
            return;
        };
        windows_animation(h, false);
        let wait = if why == Why::Dock { SETTLES_MS } else { WAITS_MS };
        self.genie.flight = Some(Flight { h, bar, step: Step::Over(s, p, why), until: super::buttons::now_ms() + wait });
        // A button that is let go beside it minimises nothing: looked at often.
        self.genie_timer(if why == Why::Dock { SETTLES_MS } else { 60 });
    }

    pub(super) fn on_genie_timer(&mut self, hwnd: HWND) {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_GENIE);
        }
        let Some(mut f) = self.genie.flight.take() else { return };
        let now = super::buttons::now_ms();
        match f.step {
            Step::Shot(_, why) => {
                // Too slow: without it.
                if why == Why::Dock {
                    winwatch::minimize(f.h);
                }
            }
            Step::Over(s, p, Why::Dock) => {
                winwatch::minimize(f.h);
                if let Err(e) = s.flow(false) {
                    log::debug(&format!("genie: {e}"));
                }
                (f.step, f.until) = (Step::Flows(s, Some(p)), now + FLOWS_MS);
                self.genie.flight = Some(f);
                self.genie_timer(FLOWS_MS);
            }
            Step::Over(s, p, Why::Button) => {
                let held = unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } < 0;
                // Let go: it goes within a moment, or not at all.
                if !held {
                    f.until = f.until.min(now + 250);
                }
                if now < f.until {
                    f.step = Step::Over(s, p, Why::Button);
                    self.genie.flight = Some(f);
                    self.genie_timer(60);
                } else {
                    windows_animation(f.h, true);
                }
            }
            Step::Flows(s, p) => {
                drop(s);
                windows_animation(f.h, true);
                if let Some(p) = p {
                    self.genie.kept.retain(|(h, _)| *h != f.h);
                    if self.genie.kept.len() >= KEPT {
                        self.genie.kept.remove(0);
                    }
                    self.genie.kept.push((f.h, p.halved()));
                }
            }
            Step::Back(s) => {
                windows_animation(f.h, false);
                winwatch::activate(f.h);
                (f.step, f.until) = (Step::Covers(s), now + COVERS_MS);
                self.genie.flight = Some(f);
                self.genie_timer(COVERS_MS);
            }
            Step::Covers(_) => {
                windows_animation(f.h, true);
            }
        }
    }

    /// A window is gone: its picture goes too.
    pub(super) fn genie_forgets(&mut self, h: isize) {
        self.genie.kept.retain(|(k, _)| *k != h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_start_at_rest_and_end_in_the_button() {
        assert_eq!((bend(0.0), slide(0.0), bend(1.0), slide(1.0)), (0.0, 0.0, 1.0, 1.0));
        for i in 0..50 {
            let (a, b) = (i as f32 / 50.0, (i + 1) as f32 / 50.0);
            assert!(bend(b) >= bend(a) && slide(b) >= slide(a));
        }
        assert!(bend(0.3) > slide(0.3), "it bends first, then slides");
    }

    #[test]
    fn the_minimise_button_is_the_first_of_three() {
        assert!(first_of_three(552, 690, 560) && first_of_three(552, 690, 597));
        assert!(!first_of_three(552, 690, 600) && !first_of_three(552, 690, 500) && !first_of_three(0, 0, 0));
    }

    #[test]
    fn half_a_picture_has_the_mean_of_each_four_pixels() {
        let px = [[0u8, 0, 0, 255], [100, 0, 0, 255], [0, 200, 0, 255], [100, 200, 40, 255]].concat();
        let p = Picture { w: 2, h: 2, px, at: RectI { left: 5, top: 6, right: 7, bottom: 8 } };
        let q = p.halved();
        assert_eq!((q.w, q.h, q.px, q.at), (1, 1, vec![50, 100, 10, 255], p.at));
        let odd = Picture { w: 3, h: 1, px: vec![9; 12], at: RectI::default() };
        assert_eq!((odd.halved().w, odd.halved().px.len()), (1, 4));
    }
}
