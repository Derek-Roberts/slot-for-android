use std::sync::OnceLock;

use slot_gfx::{Draw, TexId, OUT_H, out_w};
use slot_store::Cart;
use slot_store::Theme;

use crate::cart::{label_colour, label_text, seated_box_for, SEATED_W};
use crate::footer::Printed;
use crate::icon::icon_box;
use crate::plate::HINT_H;

pub const ALERT_PX: f32 = 44.0;

pub const MOUTH_H: f32 = 58.0;
const BAND_Y: f32 = OUT_H as f32 - MOUTH_H;
// Exact upstream slot_chrome.rs: platform/letter names appear just ABOVE
// the physical mouth, not inside its recess.
const SLOT_NAME_GAP: f32 = 6.0;
const SLOT_NAME_Y: f32 = OUT_H as f32 - MOUTH_H - HINT_H as f32 - SLOT_NAME_GAP;

pub const MOUTH_W: f32 = SEATED_W as f32 + 14.0;
const SLIT_H: f32 = 9.0;
fn mouth_x() -> f32 { (out_w() as f32 - MOUTH_W) / 2.0 }
const SLIT_Y: f32 = BAY_Y + 5.0;

pub const LIP_H: f32 = 2.0;

const BAY_W: f32 = MOUTH_W + 18.0;
fn bay_x() -> f32 { (out_w() as f32 - BAY_W) / 2.0 }
const BAY_Y: f32 = BAND_Y + LIP_H;
const SCOOP_W: f32 = MOUTH_W * 0.88;
const SCOOP_D: f32 = RECESS_H - (SCOOP_Y - BAY_Y);
const SCOOP_Y: f32 = SLIT_Y + SLIT_H;

const RECESS_H: f32 = 42.0;
const RIM_W: f32 = 2.0;
fn cx() -> f32 { out_w() as f32 / 2.0 }
const SCOOP_FLAT: f32 = 4.0;

// A user-imported theme can replace the default without restarting Android.
// The original rendering primitives still read the same Theme struct.
static THEME: OnceLock<std::sync::RwLock<Theme>> = OnceLock::new();

pub fn set_theme(theme: Theme) {
    let holder = THEME.get_or_init(|| std::sync::RwLock::new(Theme::default()));
    *holder.write().unwrap_or_else(|e| e.into_inner()) = theme;
}

pub fn theme() -> Theme {
    let holder = THEME.get_or_init(|| std::sync::RwLock::new(Theme::default()));
    *holder.read().unwrap_or_else(|e| e.into_inner())
}

fn rgb(c: [u8; 3]) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        1.0,
    ]
}

pub fn housing() -> [f32; 4] {
    rgb(theme().housing)
}

pub fn opening() -> [f32; 4] {
    rgb(theme().opening)
}

pub fn edge() -> [f32; 4] {
    rgb(theme().edge)
}

pub fn recess() -> [f32; 4] {
    rgb(theme().recess)
}

const LIP_Y: f32 = BAND_Y;

const SEATED_Y: f32 = BAY_Y + 4.0;
// Top-down open PSX CD bay (tools/psx-mould/make.py BAR_BAY_CY = 152.0):
// discs glide concentrically down into the circular bay opening off the bottom edge.
const PSX_BAY_CY: f32 = BAND_Y + 152.0;

fn catch_at(foot: f32, seated_foot: f32) -> f32 {
    (LIP_Y - foot) / (seated_foot - foot)
}

const CATCH_IN: f32 = 0.42;
const CATCH_OUT: f32 = 0.62;
const CREEP: f32 = 0.03;

pub struct SlotChrome<'a> {
    pub cart: &'a Cart,
    pub face: Option<TexId>,
    pub rest: f32,
    pub scale: f32,
    pub seat: f32,
    pub alert: Option<(TexId, f32)>,
    pub dim: f32,
    pub screen: f32,
    pub game: bool,
    /// As in Slot 1.7, insertion overlays the game; an already-playing
    /// cartridge stays behind the CRT picture while it powers on/off.
    pub over: bool,
    /// Real v1.7.0 rear/front housing bitmaps, on the same 720x58 panel.
    /// None draws the slot in the colours of slot_store::Theme (the tests).
    pub slot_faces: Option<(TexId, TexId)>,
}

/// What closes a home console's slot hole (fente/maquette.py, validated v3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloserKind {
    /// Famicom: an open slot; the cart pops up as it ejects.
    Open,
    /// NES: one flap hinged at the back, tipped down by the cart.
    Flap,
    /// Super Nintendo: two flaps meeting in the middle, pushed apart; the
    /// cart pops up as it ejects.
    Flaps,
    /// Mega Drive: two doors sliding apart.
    Doors,
}

#[derive(Clone, Copy, Debug)]
pub struct SlotCloser {
    pub kind: CloserKind,
    /// Flap: [flap, -]; Flaps: [top, bottom]; Doors: [left, right].
    pub tex: [Option<TexId>; 2],
}

impl SlotCloser {
    /// The hole it closes, in the 720 px band (slots.py HOLE).
    fn hole(self) -> (f32, f32, f32, f32) {
        match self.kind {
            CloserKind::Flaps => (238.0, 2.0, 482.0, 28.0),
            _ => (236.0, 2.0, 484.0, 28.0),
        }
    }

    fn pops(self) -> bool {
        matches!(self.kind, CloserKind::Open | CloserKind::Flaps)
    }

    /// Closed at 0, out of the way at 1. The band's centre keeps its pixels
    /// on every screen width (native_assets::refit_band).
    fn draw(self, opening: f32, alpha: f32, out: &mut Vec<Draw>) {
        let s = 1.0 - opening.clamp(0.0, 1.0);
        if s <= 0.01 || alpha <= 0.0 {
            return;
        }
        let (hx0, hy0, hx1, hy1) = self.hole();
        let (x, y) = (out_w() as f32 / 2.0 + hx0 - 360.0, BAND_Y + hy0);
        let (w, h) = (hx1 - hx0, hy1 - hy0);
        let mut tex = |i: usize, x: f32, y: f32, w: f32, h: f32| {
            if let Some(tex) = self.tex[i] {
                out.push(Draw::Tex { x, y, w, h, tex, alpha });
            }
        };
        match self.kind {
            CloserKind::Open => {}
            CloserKind::Flap => tex(0, x, y, w, h * s),
            CloserKind::Flaps => {
                let half = h / 2.0 * s;
                tex(0, x, y, w, half);
                tex(1, x, y + h - half, w, half);
            }
            CloserKind::Doors => {
                let half = w / 2.0 * s;
                tex(0, x, y, half, h);
                tex(1, x + w - half, y, half, h);
            }
        }
    }
}

/// How far the cart's foot opens the closer: shut until the cart touches
/// the band, fully open 16 px further down.
fn closer_opening(foot: f32) -> f32 {
    ((foot - (BAND_Y + 2.0)) / 16.0).clamp(0.0, 1.0)
}

/// A Super Nintendo or Famicom cart kicked up by the eject spring at the
/// start of its way out: `seat` runs 1 -> 0 while ejecting.
fn eject_pop(seat: f32) -> f32 {
    let u = 1.0 - seat;
    if u < 0.25 {
        12.0 * (std::f32::consts::PI * u / 0.25).sin()
    } else {
        0.0
    }
}

impl SlotChrome<'_> {
    pub fn draw(&self, out: &mut Vec<Draw>) {
        self.draw_with_material(out,[None,None],None)
    }

    /// Exactly like Slot v1.7.0's behind:[interior,pcb] then transparent
    /// front. Android uses a single precomposited face in shelf previews,
    /// but passes the three independent source bitmaps during insertion.
    pub fn draw_with_material(
        &self, out: &mut Vec<Draw>,
        behind: [Option<TexId>; 2], transparent_front: Option<TexId>,
    ) {
        self.draw_with_closer(out, behind, transparent_front, None, false)
    }

    /// draw_with_material with a home console's slot closer, which the cart
    /// opens as it goes in and lets shut as it comes out.
    pub fn draw_with_closer(
        &self, out: &mut Vec<Draw>,
        behind: [Option<TexId>; 2], transparent_front: Option<TexId>,
        closer: Option<SlotCloser>, ejecting: bool,
    ) {
        self.draw_with_cast_shadow(out, behind, transparent_front, closer, ejecting, None)
    }

    pub fn draw_with_cast_shadow(
        &self, out: &mut Vec<Draw>,
        behind: [Option<TexId>; 2], transparent_front: Option<TexId>,
        closer: Option<SlotCloser>, ejecting: bool,
        shadow: Option<crate::cartridge_shadow::CastShadow>,
    ) {
        self.draw_with_cast_shadow_turned(out, behind, transparent_front, closer, ejecting, shadow, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_cast_shadow_turned(
        &self, out: &mut Vec<Draw>,
        behind: [Option<TexId>; 2], transparent_front: Option<TexId>,
        closer: Option<SlotCloser>, ejecting: bool,
        shadow: Option<crate::cartridge_shadow::CastShadow>,
        turn: f32,
    ) {
        let seat = self.seat.clamp(0.0, 1.0);
        let dim = self.dim.clamp(0.0, 1.0);
        if dim > 0.0 {
            out.push(Draw::Rect {
                x: 0.0,
                y: 0.0,
                w: out_w() as f32,
                h: OUT_H as f32,
                colour: [0.0, 0.0, 0.0, dim],
            });
        }

        let chrome = 1.0 - self.screen.clamp(0.0, 1.0);
        let opening = self.screen > 0.0;
        let held = opening && !self.over;
        let slot_alpha = if held { 1.0 } else { chrome };
        if self.game && opening && self.over { out.push(Draw::Game); }

        if self.slot_faces.is_some() {
            draw_bar_shadow(chrome, out);
        }
        draw_slot_back_with(self.slot_faces.map(|faces| faces.0), slot_alpha, out);

        let (cw, ch) = crate::cart::shelf_box_for(self.cart);

        let scale = self.scale.clamp(0.0, 1.0);
        let (w0, h0) = (cw * scale, ch * scale);
        let (sw, sh) = seated_box_for(self.cart);
        let (sw, sh) = (sw as f32, sh as f32);
        let is_psx = crate::cart::body_of(self.cart) == crate::cart::Body::Home(crate::home::HomeMould::Psx);
        let (foot0, seated_foot) = if is_psx {
            (crate::shelf::body_foot_y(crate::cart::body_of(self.cart)), PSX_BAY_CY + sh / 2.0)
        } else {
            (crate::shelf::body_foot_y(crate::cart::body_of(self.cart)), SEATED_Y + sh)
        };
        let catch = catch_at(foot0, seated_foot);
        let travel = if is_psx { ease(seat) } else { travel(seat, catch) };
        let k = (travel / catch).min(1.0);
        let (cw, ch) = (w0 + (sw - w0) * k, h0 + (sh - h0) * k);
        let centre = self.rest + w0 / 2.0;
        let x = centre + (cx() - centre) * k - cw / 2.0;
        let mut y = foot0 + (seated_foot - foot0) * travel - ch;
        if let Some(closer) = closer {
            if ejecting && closer.pops() {
                y -= eject_pop(seat);
            }
            closer.draw(closer_opening(y + ch), slot_alpha, out);
        }
        let cart_alpha = if seat >= 1.0 && !held { chrome } else { 1.0 };
        // It is the same padded shadow as on the shelf at seat=0.
        // Fade continuously as the cart enters the recess (k reaches 1
        // at the catch); ejection runs this same geometry backwards.
        if let Some(shadow) = shadow {
            let alpha = cart_alpha * (1.0 - ease(k));
            if alpha > 0.0 { out.push(shadow.draw(x, y, cw, ch, alpha)); }
        }
        let layer = |tex| if turn != 0.0 {
            Draw::Turned { x, y, w: cw, h: ch, tex, alpha: cart_alpha, turn }
        } else {
            Draw::Tex { x, y, w: cw, h: ch, tex, alpha: cart_alpha }
        };
        for tex in behind.into_iter().flatten() {
            out.push(layer(tex));
        }
        out.push(match transparent_front.or(self.face) {
            Some(tex) => layer(tex),
            None => {
                let c = label_colour(&label_text(self.cart));
                Draw::Rect {
                    x,
                    y,
                    w: cw,
                    h: ch,
                    colour: [
                        c[0] as f32 / 255.0,
                        c[1] as f32 / 255.0,
                        c[2] as f32 / 255.0,
                        cart_alpha,
                    ],
                }
            }
        });

        if let Some((tex, alpha)) = self.alert {
            let (w, h) = icon_box(ALERT_PX);
            let (w, h) = (w as f32, h as f32);
            out.push(Draw::Tex {
                x: x + (cw - w) / 2.0,
                y: y + (ch - h) / 2.0,
                w,
                h,
                tex,
                alpha,
            });
        }

        if self.over && chrome < 1.0 && self.slot_faces.is_none() {
            front_bands(|x, y, w, h, _| {
                out.push(Draw::Rect {
                    x, y, w, h,
                    colour: [0.0, 0.0, 0.0, 1.0],
                });
            });
        }
        // Open top-loading PS1 bay: the disc drops straight over the housing
        // onto the exposed tray instead of sliding underneath a front lip.
        if !is_psx {
            draw_slot_front_with(self.slot_faces.map(|faces| faces.1),
                if self.over { chrome } else { slot_alpha }, out);
        }
        if self.game && opening && !self.over { out.push(Draw::Game); }
    }
}

/// Light and Original: the console bar's top edge melts into a light
/// shelf, where Dark's light rim stands out on its dark one. A short soft
/// shadow, a darker shade of the shelf's own colour, sets it off; a little
/// less over the GBA's and Mega Drive's dark plastic (Siham 2026-11-17).
/// Drawn before the bar and the cart, so neither is shaded.
fn draw_bar_shadow(alpha: f32, out: &mut Vec<Draw>) {
    for (y, a) in bar_shadow_bands() {
        out.push(Draw::Rect { x: 0.0, y, w: out_w() as f32, h: BAR_SHADOW_STEP, colour: [a[0], a[1], a[2], a[3] * alpha] });
    }
}

const BAR_SHADOW_STEP: f32 = 0.5;

/// The shadow's half-pixel bands above the bar: (top, colour). Empty in
/// Dark and OLED.
pub fn bar_shadow_bands() -> Vec<(f32, [f32; 4])> {
    bar_shadow_bands_for(crate::menu_style::palette())
}

fn bar_shadow_bands_for(palette: Option<crate::menu_style::MenuPalette>) -> Vec<(f32, [f32; 4])> {
    let Some(palette) = palette else { return Vec::new() };
    // A little less over the GBA's and Mega Drive's dark plastic, still
    // seen there (Siham 2026-11-17: more on the GBA's).
    let strength = if palette.ink.is_some() { 1.0 } else { 0.8 };
    let tint = palette.shelf.map(|c| c as f32 / 255.0 * 0.45);
    (0..14).map(|i| {
        let d = (i as f32 + 0.5) * BAR_SHADOW_STEP;
        let mut a = 0.17 * strength * (-((d - 0.25) / 2.2).powi(2)).exp();
        // The edge itself, a fine line as Dark's rim.
        if i == 0 { a += 0.13 * strength; }
        (BAND_Y - (i as f32 + 1.0) * BAR_SHADOW_STEP, [tint[0], tint[1], tint[2], a.min(1.0)])
    }).collect()
}

fn band(x: f32, y: f32, w: f32, h: f32, c: [f32; 4], alpha: f32) -> Draw {
    Draw::Rect {
        x,
        y,
        w,
        h,
        colour: [c[0], c[1], c[2], c[3] * alpha],
    }
}

fn draw_slot_back_with(texture: Option<TexId>, alpha: f32, out: &mut Vec<Draw>) {
    if let Some(tex) = texture {
        out.push(Draw::Tex {
            x: 0.0, y: BAND_Y, w: out_w() as f32, h: MOUTH_H,
            tex, alpha,
        });
        return;
    }
    draw_slot_back(alpha, out);
}

fn draw_slot_front_with(texture: Option<TexId>, alpha: f32, out: &mut Vec<Draw>) {
    if let Some(tex) = texture {
        out.push(Draw::Tex {
            x: 0.0, y: BAND_Y, w: out_w() as f32, h: MOUTH_H,
            tex, alpha,
        });
        return;
    }
    draw_slot_front(alpha, out);
}

fn draw_slot_back(alpha: f32, out: &mut Vec<Draw>) {
    out.push(band(bay_x(), BAND_Y, BAY_W, LIP_H, housing(), alpha));
    out.push(band(mouth_x(), BAND_Y, MOUTH_W, LIP_H, edge(), alpha));
    out.push(band(bay_x(), BAY_Y, BAY_W, RECESS_H, recess(), alpha));
    out.push(band(mouth_x(), SLIT_Y, MOUTH_W, SLIT_H, opening(), alpha));
    for_each_scoop_span(|x, w, depth| {
        out.push(band(x, SCOOP_Y, w, depth, opening(), alpha));
    });
}

fn draw_slot_front(alpha: f32, out: &mut Vec<Draw>) {
    front_bands(|x, y, w, h, c| out.push(band(x, y, w, h, c, alpha)));
    // Keep Android's original satin finish on the external shoulders, without
    // drawing extra bevel strips inside the cart receiving mouth. Those two
    // Android-only strips were the visible horizontal artefact on KONKR.
    #[cfg(target_os = "android")]
    if alpha > 0.0 {
        let shoulders = [(0.0, bay_x()), (bay_x() + BAY_W, out_w() as f32 - bay_x() - BAY_W)];
        for (x, w) in shoulders {
            for (offset, opacity) in [(2.0, 0.21), (3.0, 0.13), (4.0, 0.07)] {
                out.push(band(x, BAND_Y + offset, w, 1.0,
                    [1.0, 1.0, 1.0, opacity], alpha));
            }
            out.push(band(x, BAND_Y + 8.0, w, 2.0,
                [0.0, 0.0, 0.0, 0.12], alpha));
        }
    }
}

fn front_bands(mut band: impl FnMut(f32, f32, f32, f32, [f32; 4])) {
    let w = out_w() as f32;
    let right = bay_x() + BAY_W;
    let floor = SCOOP_Y + SCOOP_D + RIM_W;
    band(0.0, BAND_Y, bay_x(), MOUTH_H, housing());
    band(right, BAND_Y, w - right, MOUTH_H, housing());

    let near = cx() - SCOOP_W / 2.0;
    band(bay_x(), SCOOP_Y, near - bay_x(), floor - SCOOP_Y, housing());
    let far = cx() + SCOOP_W / 2.0;
    band(far, SCOOP_Y, right - far, floor - SCOOP_Y, housing());

    for_each_scoop_span(|x, w, depth| {
        let top = SCOOP_Y + depth + RIM_W;
        band(x, top, w, floor - top, housing());
    });
    band(0.0, floor, w, OUT_H as f32 - floor, housing());
    for_each_scoop_span(|x, w, depth| {
        band(x, SCOOP_Y + depth, w, RIM_W, edge());
    });
}

fn for_each_scoop_span(mut span: impl FnMut(f32, f32, f32)) {
    let hw = SCOOP_W / 2.0;
    let depth = |x: f32| SCOOP_D * (1.0 - (x.abs() / hw).powf(SCOOP_FLAT)).max(0.0);
    let mut x = -hw;
    while x < hw {
        let d = depth(x + 0.5).round();
        let start = x;
        while x < hw && depth(x + 0.5).round() == d {
            x += 1.0;
        }
        span(cx() + start, x - start, d);
    }
}

fn draw_slot_name_at_scale(name: Printed, alpha: f32, scale: f32, out: &mut Vec<Draw>) {
    let (Some(tex), true) = (name.face, alpha > 0.0) else {
        return;
    };
    let (w, h) = (name.w as f32 / scale, HINT_H as f32);
    out.push(Draw::Tex {
        x: cx() - w / 2.0,
        y: SLOT_NAME_Y,
        w,
        h,
        tex,
        alpha,
    });
}

pub fn draw_slot_name(name: Printed, alpha: f32, out: &mut Vec<Draw>) {
    draw_slot_name_at_scale(name, alpha, 1.0, out);
}

/// How far a title too long for its window has to scroll (0 when it fits).
pub fn slot_title_travel(title: Printed) -> f32 {
    (title.w as f32 - crate::plate::title_line_window()).max(0.0)
}

/// The title in its window (#119): centred when it fits, else cut at the
/// window's edges with a fade and moved `shift` px along, as the menus'
/// long values.
pub fn draw_slot_title_scrolled(title: Printed, alpha: f32, shift: f32, out: &mut Vec<Draw>) {
    let travel = slot_title_travel(title);
    if travel <= 0.5 { return draw_slot_title(title, alpha, out); }
    let (Some(tex), true) = (title.face, alpha > 0.0) else { return };
    let (w, h) = (title.w as f32, crate::plate::TITLE_LINE_H as f32);
    let window = crate::plate::title_line_window();
    let left = cx() - window / 2.0;
    const FEATHER: f32 = 18.0;
    out.push(Draw::Span(Some(slot_gfx::Span {
        left, right: left + window,
        feather_left: shift.min(FEATHER), feather_right: (travel - shift).min(FEATHER),
    })));
    out.push(Draw::Tex { x: left - shift, y: SLOT_NAME_Y + HINT_H as f32 - h, w, h, tex, alpha });
    out.push(Draw::Span(None));
}

/// Original Slot v1.7 title overlay: 32px high and eight pixels above
/// the shelf platform text, with the same centred slot-mouth origin.
pub fn shelf_feedback_y(height: f32) -> f32 {
    SLOT_NAME_Y + (HINT_H as f32 - height) / 2.0
}

/// Fit the feedback to the actual gap between the cartridge foot and the
/// physical slot. Returns (y, height), including a small margin on both sides.
pub fn shelf_feedback_gap(foot: f32, height: f32) -> (f32,f32) {
    let top=(foot+3.0).clamp(0.0,BAND_Y-3.0);
    let bottom=BAND_Y-3.0;
    let h=height.max(0.0).min((bottom-top).max(0.0));
    (top+(bottom-top-h)*0.5,h)
}

#[cfg(test)]
#[test]
fn feedback_fits_variable_cartridge_feet() {
    for foot in [340.0,365.0,385.0,400.0,415.0] {
        let (y,h)=shelf_feedback_gap(foot,17.0);
        assert!(y>=foot+3.0 && y+h<=BAND_Y-3.0);
        assert!(h<=17.0 && h>=0.0);
        assert!(((y+h*0.5)-(foot+BAND_Y)*0.5).abs()<0.01);
    }
    assert_eq!(shelf_feedback_gap(BAND_Y,17.0).1,0.0);
}

pub fn draw_slot_title(title: Printed, alpha: f32, out: &mut Vec<Draw>) {
    let (Some(tex), true) = (title.face, alpha > 0.0) else { return };
    let (w, h) = (title.w as f32, crate::plate::TITLE_LINE_H as f32);
    out.push(Draw::Tex {
        x: cx() - w / 2.0,
        y: SLOT_NAME_Y + HINT_H as f32 - h,
        w, h, tex, alpha,
    });
}

/// Draw a 3× supersampled short platform name at the same native text size.
pub fn draw_platform_name(name: Printed, alpha: f32, out: &mut Vec<Draw>) {
    draw_slot_name_at_scale(name, alpha, crate::plate::PLATFORM_NAME_SCALE as f32, out);
}

pub fn draw_empty_slot(out: &mut Vec<Draw>) {
    draw_empty_slot_with(None, out);
}

pub fn draw_empty_slot_with(faces: Option<(TexId, TexId)>, out: &mut Vec<Draw>) {
    draw_empty_slot_closed(faces, None, out);
}

/// The empty slot with its closer shut.
pub fn draw_empty_slot_closed(faces: Option<(TexId, TexId)>, closer: Option<SlotCloser>, out: &mut Vec<Draw>) {
    // The resting shelf's bar too, not only while a cart goes in.
    if faces.is_some() {
        draw_bar_shadow(1.0, out);
    }
    draw_slot_back_with(faces.map(|pair| pair.0), 1.0, out);
    if let Some(closer) = closer {
        closer.draw(0.0, 1.0, out);
    }
    if faces.is_none_or(|(back, front)| back != front) {
        draw_slot_front_with(faces.map(|pair| pair.1), 1.0, out);
    }
}

fn travel(seat: f32, catch: f32) -> f32 {
    if seat < CATCH_IN {
        catch * ease(seat / CATCH_IN)
    } else if seat < CATCH_OUT {
        catch + CREEP * (seat - CATCH_IN) / (CATCH_OUT - CATCH_IN)
    } else {
        let caught = catch + CREEP;
        caught + (1.0 - caught) * ease((seat - CATCH_OUT) / (1.0 - CATCH_OUT))
    }
}

pub fn ease(u: f32) -> f32 {
    u * u * u * (u * (u * 6.0 - 15.0) + 10.0)
}

#[cfg(test)]
mod upstream_slot_name_geometry_tests {
    use super::*;
    #[test]
    fn title_and_platform_share_official_v17_name_baseline() {
        assert_eq!(SLOT_NAME_Y, 392.0);
        assert_eq!(SLOT_NAME_Y + HINT_H as f32 - crate::plate::TITLE_LINE_H as f32, 384.0);
    }
}

#[cfg(test)]
mod bar_shadow_tests {
    use super::*;

    #[test]
    fn dark_and_oled_bars_keep_their_own_rim() {
        assert!(bar_shadow_bands_for(None).is_empty());
    }

    #[test]
    fn a_light_bar_gets_a_soft_shadow_fading_upwards() {
        let bands = bar_shadow_bands_for(crate::themes::named("light").unwrap().palette(0));
        assert!(!bands.is_empty());
        // Right above the bar, then upwards, lighter each time.
        assert_eq!(bands[0].0 + BAR_SHADOW_STEP, BAND_Y);
        for pair in bands.windows(2) {
            assert!(pair[1].0 < pair[0].0 && pair[1].1[3] <= pair[0].1[3]);
        }
        assert!(bands[0].1[3] < 0.35 && bands.last().unwrap().1[3] < 0.02);
        // A darker shade of the shelf, not black.
        assert!(bands[0].1[0] > 0.3);
    }

    #[test]
    fn dark_plastic_bars_get_less() {
        let original = crate::themes::named("original").unwrap();
        let gba = bar_shadow_bands_for(original.palette(6));
        let nes = bar_shadow_bands_for(original.palette(1));
        assert!(gba[0].1[3] < nes[0].1[3]);
    }
}

#[cfg(test)]
mod psx_bay_seating_tests {
    use super::*;
    use slot_store::{Cart, Platform};

    fn dummy_cart(platform: Platform) -> Cart {
        Cart {
            stem: "game".into(),
            rom: std::path::PathBuf::from("game.bin"),
            label: None,
            title: "Test".into(),
            code: String::new(),
            platform,
            shell: None,
            battery: false,
        }
    }

    #[test]
    fn psx_disc_seats_concentrically_inside_open_bay() {
        let cart = dummy_cart(Platform::Psx);
        let mut out = Vec::new();
        let disc = slot_gfx::TexId::from_raw(10);
        let back = slot_gfx::TexId::from_raw(1);
        let front = slot_gfx::TexId::from_raw(2);
        SlotChrome {
            cart: &cart,
            face: Some(disc),
            rest: 240.0,
            scale: 1.0,
            seat: 1.0,
            alert: None,
            dim: 0.0,
            screen: 0.0,
            game: false,
            over: true,
            slot_faces: Some((back, front)),
        }
        .draw(&mut out);

        let rect = out.iter().find_map(|d| match d {
            Draw::Tex { tex, y, h, .. } if *tex == disc => Some((*y, *h)),
            _ => None,
        }).expect("seated PSX disc draw");
        assert!((rect.0 + rect.1 * 0.5 - PSX_BAY_CY).abs() < 0.5);
        assert!(
            !out.iter().any(|d| matches!(d, Draw::Tex { tex, .. } if *tex == front)),
            "PSX open bay must not draw slot_front over the disc"
        );
    }

    #[test]
    fn cartridge_seating_depth_stays_unchanged() {
        let cart = dummy_cart(Platform::Gba);
        let mut out = Vec::new();
        SlotChrome {
            cart: &cart,
            face: None,
            rest: 240.0,
            scale: 1.0,
            seat: 1.0,
            alert: None,
            dim: 0.0,
            screen: 0.0,
            game: false,
            over: true,
            slot_faces: None,
        }
        .draw(&mut out);

        let top = out.iter().find_map(|d| match d {
            Draw::Rect { y, w, .. } if (*w - SEATED_W as f32).abs() < 0.5 => Some(*y),
            _ => None,
        }).expect("seated GBA cart draw rect");
        assert!((top - SEATED_Y).abs() < 0.5);
    }
}
