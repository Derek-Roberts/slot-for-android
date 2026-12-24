use slot_store::gb::Class;
use slot_store::{Cart, Outline, Platform};

use crate::art;
use crate::bitmaps::{self, Mould, BOARD_H, BOARD_W};
use crate::home::{self, home_mould_of, HomeMould};
use crate::density::{self, px};
// The KONKR core-picker still uses its own BOARD_W/H, which differ from the
// official v1.7 visual bitmap 360x212. Cart layers use the bitmap dimensions.
use crate::shell::{shell_for, Finish, Shell};
use crate::silhouette::{cart_mask, dense_mask, gb_cart_mask, GbShell};
use crate::text;

pub const CART_W: u32 = 360;
pub const CART_H: u32 = (CART_W * SEATED_H + SEATED_W / 2) / SEATED_W;

pub const GB_CART_W: u32 = 312;

pub const GB_CART_H: u32 = (GB_CART_W * GB_SEATED_H + SEATED_W / 2) / SEATED_W;

/// The GBA cart's label box, as drawn in `assets/gba_neutral.png`: x 48..312, y 50..186
/// of 360x212.
pub const fn label_panel(w: u32, h: u32) -> (u32, u32, u32, u32) {
    (
        (w * 133 + 500) / 1000,
        (h * 236 + 500) / 1000,
        (w * 867 + 500) / 1000,
        (h * 877 + 500) / 1000,
    )
}

pub const LABEL_X: u32 = label_panel(CART_W, CART_H).0;
pub const LABEL_Y: u32 = label_panel(CART_W, CART_H).1;
pub const LABEL_W: u32 = label_panel(CART_W, CART_H).2 - LABEL_X;
pub const LABEL_H: u32 = label_panel(CART_W, CART_H).3 - LABEL_Y;

pub const fn gb_label_panel(w: u32, h: u32) -> (u32, u32, u32, u32) {
    (
        (w * 147 + 500) / 1000,
        (h * 291 + 500) / 1000,
        (w * 854 + 500) / 1000,
        (h * 868 + 500) / 1000,
    )
}

pub const GB_LABEL_X: u32 = gb_label_panel(GB_CART_W, GB_CART_H).0;
pub const GB_LABEL_Y: u32 = gb_label_panel(GB_CART_W, GB_CART_H).1;
pub const GB_LABEL_W: u32 = gb_label_panel(GB_CART_W, GB_CART_H).2 - GB_LABEL_X;
pub const GB_LABEL_H: u32 = gb_label_panel(GB_CART_W, GB_CART_H).3 - GB_LABEL_Y;

/// The Game Boy Color pak's label box: exactly the flat label well drawn in
/// `assets/gbc_neutral.png`, x 45..267, y 110..308 of 312x337. It is the same 223x199
/// well as the Game Boy's (x 44..266, y 95..293), 1px right and 15px lower.
pub const GBC_LABEL_X: u32 = 45;
pub const GBC_LABEL_Y: u32 = 110;
pub const GBC_LABEL_W: u32 = 223;
pub const GBC_LABEL_H: u32 = 199;

const PAD: u32 = 10;
const MAX_LINES: usize = 3;
const MIN_PX: f32 = 10.0;

pub struct CartFace {
    pub rgba: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

struct Spec {
    w: u32,
    h: u32,
    label: (u32, u32, u32, u32),
    mask: &'static [u8],
    mould: Mould,
    body: Body,
}

/// A cart's shape: the GBA cart, a Game Boy pak, or one of the NES, Super
/// Nintendo and Mega Drive moulds.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Body {
    Gba,
    Gb(GbShell),
    Home(HomeMould),
}

pub fn gb_shell_of(cart: &Cart) -> Option<GbShell> {
    match cart.platform {
        Platform::Gba | Platform::Nes | Platform::Snes | Platform::Md | Platform::Sms | Platform::Gg
        | Platform::Ngp | Platform::Ws | Platform::Lynx | Platform::Pokemini | Platform::Pico8
        | Platform::NeoGeo | Platform::Pce | Platform::Psx | Platform::Android => None,
        Platform::Gb | Platform::Gbc => Some(match cart.shell.map(|c| c.outline) {
            Some(Outline::Notched) => GbShell::Notched,
            Some(Outline::Rounded) => GbShell::Rounded,
            _ => match slot_store::gb::class(&cart.rom) {
                Class::ColourOnly => GbShell::Rounded,
                Class::Original | Class::DualMode => GbShell::Notched,
            },
        }),
    }
}

pub fn body_of(cart: &Cart) -> Body {
    if let Some(m) = home_mould_of(cart) {
        return Body::Home(m);
    }
    match gb_shell_of(cart) {
        None => Body::Gba,
        Some(shell) => Body::Gb(shell),
    }
}

/// The shape a system's carts take when nothing picks another.
pub fn platform_body(platform: Platform) -> Body {
    match platform {
        Platform::Gba => Body::Gba,
        Platform::Gb | Platform::Gbc => Body::Gb(GbShell::Notched),
        Platform::Nes | Platform::Snes | Platform::Md | Platform::Sms | Platform::Gg
        | Platform::Ngp | Platform::Ws | Platform::Lynx | Platform::Pokemini | Platform::Pico8
        | Platform::NeoGeo | Platform::Pce | Platform::Psx | Platform::Android => {
            Body::Home(HomeMould::default_for(platform).unwrap_or(HomeMould::Nes))
        }
    }
}

fn shape_of(cart: &Cart) -> Body {
    body_of(cart)
}

fn spec(shape: Body) -> Spec {
    match shape {
        Body::Home(m) => {
            let (w, h) = m.size();
            Spec { w, h, label: m.art().label, mask: home::mask(m), mould: Mould::Home(m), body: shape }
        }
        Body::Gba => Spec {
            w: CART_W,
            h: CART_H,
            label: (LABEL_X, LABEL_Y, LABEL_W, LABEL_H),
            mask: cart_mask(),
            mould: Mould::Gba,
            body: shape,
        },
        Body::Gb(shell) => Spec {
            w: GB_CART_W,
            h: GB_CART_H,
            label: match shell {
                GbShell::Notched => (GB_LABEL_X, GB_LABEL_Y, GB_LABEL_W, GB_LABEL_H),
                GbShell::Rounded => (GBC_LABEL_X, GBC_LABEL_Y, GBC_LABEL_W, GBC_LABEL_H),
            },
            mask: gb_cart_mask(shell),
            mould: match shell {
                GbShell::Notched => Mould::Notched,
                GbShell::Rounded => Mould::Rounded,
            },
            body: shape,
        },
    }
}

pub const SEATED_W: u32 = 240;
const SEATED_H: u32 = 141;
const GB_SEATED_H: u32 = 259;

pub fn seated_box(platform: Platform) -> (u32, u32) {
    body_seated_box(platform_body(platform))
}

/// The cart's size once it sits in the slot.
pub fn body_seated_box(body: Body) -> (u32, u32) {
    match body {
        Body::Gba => (SEATED_W, SEATED_H),
        Body::Gb(_) => (SEATED_W, GB_SEATED_H),
        Body::Home(m) => {
            // Super Nintendo and Mega Drive carts stay 20% bigger in the
            // slot too, whose recess is drawn to fit them.
            let (w, h) = m.size();
            let sw = (SEATED_W as f32 * seat_grow(body)).round() as u32;
            (sw, (sw * h + w / 2) / w)
        }
    }
}

pub fn cart_box(platform: Platform) -> (u32, u32) {
    body_box(platform_body(platform))
}

pub fn body_box(body: Body) -> (u32, u32) {
    let s = spec(body);
    (s.w, s.h)
}

/// This cart's own size: a home console cart's follows its mould.
pub fn cart_box_for(cart: &Cart) -> (u32, u32) {
    body_box(body_of(cart))
}

/// How much larger than its own box a cart is shown on the shelf and as it
/// travels to the slot: Super Nintendo and Mega Drive carts are drawn 20%
/// bigger (Siham 2026-11-02). NES-family and Neo Geo shelf sizes are
/// calibrated separately from their seated sizes.
/// EA's tall Mega Drive carts are drawn 20% smaller than that (Siham
/// 2026-11-04): at full size they ran off the top of the screen. The other
/// tall Mega Drive moulds (Accolade, Codemasters, Virtua Racing) are held
/// to the height the EA cart is shown at, the tall 3.0 moulds to the Game
/// Gear cart's.
pub fn shelf_grow(body: Body) -> f32 {
    // Relative to the approved beta6 shelf, never the inserted geometry.
    let previous = match body {
        // Keep all NES-family moulds at the same relative scale so their
        // shared shelf baseline remains valid. Do not change their recess.
        Body::Home(m) if m.system() == home::HomeSystem::Nes => 0.90,
        // AES/MVS visual family: give Neo Geo its own larger shelf scale,
        // independently of the Neo Geo Pocket and the seated geometry.
        Body::Home(HomeMould::NeoGeo) => 1.15,
        Body::Home(m) if m.system() == home::HomeSystem::Md => {
            let tallest = HomeMould::MegaDriveEa.size().1 as f32 * 1.2 * 0.8;
            seat_grow(body).min(tallest / m.size().1 as f32)
        }
        // The Mark III's cart, the My Card and Codemasters' Game Gear cart
        // are held to the Game Gear cart's height, so they stay on screen.
        // The HuCard too (3.2.0).
        Body::Home(m @ (HomeMould::MasterSystemJp | HomeMould::MasterSystemCard | HomeMould::GameGearCodemasters
            | HomeMould::Pce)) => {
            (HomeMould::GameGear.size().1 as f32 / m.size().1 as f32).min(1.0)
        }
        // The upright PICO-8 and Android carts stand as tall as an NES cart.
        Body::Home(m @ (HomeMould::Pico8 | HomeMould::Android)) => HomeMould::Nes.size().1 as f32 / m.size().1 as f32,
        _ => seat_grow(body),
    };
    previous * match body {
        Body::Home(m) if matches!(m.platform(), Platform::Nes | Platform::Sms | Platform::Ws) => 1.05,
        Body::Home(HomeMould::Pico8 | HomeMould::Android) => 0.95,
        _ => 1.0,
    }
}

/// How much larger a cart is drawn once seated: SNES and Mega Drive carts,
/// EA's included, fill their slot's recess, which is drawn to fit them.
fn seat_grow(body: Body) -> f32 {
    match body {
        Body::Home(m) if matches!(m.system(), home::HomeSystem::Snes | home::HomeSystem::Md) => 1.2,
        _ => 1.0,
    }
}

/// A cart's box as the shelf shows it, in the same units as `body_box`.
pub fn shelf_box(body: Body) -> (f32, f32) {
    let (w, h) = body_box(body);
    let k = shelf_grow(body);
    (w as f32 * k, h as f32 * k)
}

pub fn shelf_box_for(cart: &Cart) -> (f32, f32) {
    shelf_box(body_of(cart))
}

pub fn seated_box_for(cart: &Cart) -> (u32, u32) {
    body_seated_box(body_of(cart))
}

pub fn cart_shadow() -> CartFace {
    shadow(spec(Body::Gba))
}

pub fn gb_cart_shadow(shell: GbShell) -> CartFace {
    shadow(spec(Body::Gb(shell)))
}

pub fn home_cart_shadow(m: HomeMould) -> CartFace {
    shadow(spec(Body::Home(m)))
}

fn shadow(s: Spec) -> CartFace {
    let mut rgba = Vec::with_capacity((px(s.w) * px(s.h) * 4) as usize);
    for cover in mask_of(&s).iter() {
        rgba.extend_from_slice(&[0, 0, 0, *cover]);
    }
    CartFace { rgba, w: s.w, h: s.h }
}

/// The outline at the current density.
/// A body's outline: one coverage byte per texel, and its size in texels.
pub(crate) fn body_outline(body: Body) -> (std::borrow::Cow<'static, [u8]>, u32, u32) {
    let s = spec(body);
    let (tw, th) = if density::is_dense() { (px(s.w), px(s.h)) } else { (s.w, s.h) };
    (mask_of(&s), tw, th)
}

fn mask_of(s: &Spec) -> std::borrow::Cow<'static, [u8]> {
    if density::is_dense() {
        std::borrow::Cow::Owned(match s.body {
            Body::Home(m) => home::dense_mask(m).to_vec(),
            Body::Gb(shell) => dense_mask(Some(shell)).to_vec(),
            Body::Gba => dense_mask(None).to_vec(),
        })
    } else {
        std::borrow::Cow::Borrowed(s.mask)
    }
}

/// The cart's own label, at its well's size in texels.
fn label_art(cart: &Cart, w: u32, h: u32) -> Option<Vec<u8>> {
    let path = cart.label.as_deref()?;
    match body_of(cart) {
        Body::Home(HomeMould::Pico8) => {
            let (src, sw, sh) = art::decode(path)?;
            pico8_label(cart, &src, sw, sh, w, h)
        }
        Body::Home(m) => {
            let (src, sw, sh) = art::decode(path)?;
            label_fits(m, sw, sh).then(|| art::fit_label_rgba(&src, sw, sh, w, h)).flatten()
        }
        _ => art::cover(path, w, h),
    }
}

/// A PICO-8 cart's label: its 128x128 picture, pixel for pixel enlarged to
/// the well's width, over a paper strip with the title.
fn pico8_label(cart: &Cart, src: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Option<Vec<u8>> {
    if sw == 0 || sh == 0 || src.len() < (sw * sh * 4) as usize {
        return None;
    }
    const PAPER: [u8; 3] = [0xec, 0xe8, 0xde];
    let side = w.min(h);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..w * h {
        rgba.extend_from_slice(&[PAPER[0], PAPER[1], PAPER[2], 255]);
    }
    // Square crop of the picture, nearest neighbour: pixel art stays sharp.
    let s = sw.min(sh);
    let (ox, oy) = ((sw - s) / 2, (sh - s) / 2);
    for y in 0..side {
        let sy = oy + y * s / side;
        for x in 0..side {
            let sx = ox + x * s / side;
            let i = ((sy * sw + sx) * 4) as usize;
            let d = ((y * w + x + (w - side) / 2) * 4) as usize;
            rgba[d..d + 3].copy_from_slice(&src[i..i + 3]);
        }
    }
    if let Some(font) = text::label_font() {
        let k = density::scale();
        let (strip_w, strip_h) = (w as f32 / k, (h - side) as f32 / k);
        if strip_h >= MIN_PX {
            let title = label_text(cart).to_uppercase();
            let layout = text::fit_box(font, &title, strip_w - 2.0 * PAD as f32, strip_h - 8.0, 2,
                (strip_h * 0.5).min(24.0), MIN_PX);
            let top = (side * w * 4) as usize;
            text::draw_centred(&mut rgba[top..], w, h - side, &density::scaled(&layout), [0x20, 0x1e, 0x22]);
        }
    }
    Some(rgba)
}

/// Whether a label picture has its well's shape near enough: a 3.0 cart
/// keeps its title by hand rather than wear another cart's label (a
/// Master System front label on the end of a western cart, whose well is
/// the strip on its top).
fn label_fits(m: HomeMould, sw: u32, sh: u32) -> bool {
    if m.index() < HomeMould::NeoGeoPocket.index() || sw == 0 || sh == 0 {
        return true;
    }
    let (_, _, lw, lh) = m.art().label;
    let ratio = (sw as f32 / sh as f32) / (lw as f32 / lh as f32);
    (1.0 / 1.6..=1.6).contains(&ratio)
}

/// Cart Studio: a label picture of any size (straight RGBA) fitted to this
/// cart's well as the shelf fits a label file, at the well's texels.
pub fn label_art_from_rgba(cart: &Cart, src: &[u8], sw: u32, sh: u32) -> Option<Vec<u8>> {
    let (lw, lh) = label_size(cart);
    let (w, h) = (px(lw), px(lh));
    if src.len() < (sw * sh * 4) as usize {
        return None;
    }
    match body_of(cart) {
        Body::Home(HomeMould::Pico8) => pico8_label(cart, src, sw, sh, w, h),
        Body::Home(_) => art::fit_label_rgba(src, sw, sh, w, h),
        _ => art::cover_rgba(src, sw, sh, w, h),
    }
}

/// Cart Studio: slot.'s own text label for this cart, at the well's texels.
pub fn generated_label_art(cart: &Cart) -> (Vec<u8>, u32, u32) {
    let s = spec(shape_of(cart));
    let (_, _, lw, lh) = s.label;
    (generated_label(&s, &label_text(cart)), px(lw), px(lh))
}

/// Cart Studio's Logo Only label for this cart: the logo on the ground whose
/// deep corner is `deep` (the pale one follows), at the well's texels.
pub fn logo_label_art(cart: &Cart, logo: &[u8], w: u32, h: u32, deep: [u8; 3], pale: [u8; 3]) -> (Vec<u8>, u32, u32) {
    let (lw, lh) = label_size(cart);
    let (tw, th) = (px(lw), px(lh));
    (crate::logo_label::compose(logo, w, h, tw, th, deep, pale), tw, th)
}

pub fn cart_face(cart: &Cart) -> CartFace {
    let (lw, lh) = label_size(cart);
    let art = label_art(cart, px(lw), px(lh));
    cart_face_with(cart, art)
}

/// The front that lifts off when the cart opens, where it is not the cart's
/// own face: the Lynx's leaves its contacts on the board. None otherwise.
pub fn lid_face(cart: &Cart) -> Option<CartFace> {
    let Body::Home(m) = body_of(cart) else { return None };
    let lid = home::dense_lid(m)?;
    let (lw, lh) = label_size(cart);
    let mut face = cart_face_with(cart, label_art(cart, px(lw), px(lh)));
    for (px, cover) in face.rgba.chunks_exact_mut(4).zip(lid.iter()) {
        px[3] = ((px[3] as u32 * *cover as u32 + 127) / 255) as u8;
    }
    Some(face)
}

pub fn is_clear(cart: &Cart) -> bool {
    see_through(shell_for(cart).finish, matches!(body_of(cart), Body::Home(_)))
}

/// A glitter GB/GBA shell is clear plastic with flecks; a home cart's (the
/// gold Zelda) is opaque.
fn see_through(finish: Finish, home: bool) -> bool {
    matches!(finish, Finish::Translucent | Finish::ClearGlitter) || (finish == Finish::Glitter && !home)
}

/// The back plastic at 80% opacity. A GBA cart uses `gba_interior.png` with
/// the game's colour blended onto it by the same overlay as the shells; a pak
/// gets its drawn back shell, the same one the core picker opens onto.
pub fn cart_interior(cart: &Cart) -> CartFace {
    let mut face = cart_interior_raw(cart);
    finish_material_edge(cart,&mut face);
    face
}

fn cart_interior_raw(cart: &Cart) -> CartFace {
    if let Body::Home(_) = body_of(cart) {
        return crate::board::home_shell_face(cart, CLEAR_ALPHA);
    }
    if gb_shell_of(cart).is_some() {
        return crate::board::pak_shell_face(cart, CLEAR_ALPHA);
    }
    let colour = shell_for(cart).colour;
    let mut rgba = bitmaps::dense_gba_interior().to_vec();
    for px in rgba.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        for c in 0..3 {
            px[c] = overlay(px[c], colour[c]);
        }
        px[3] = ((u32::from(px[3]) * u32::from(CLEAR_ALPHA) + 127) / 255) as u8;
    }
    CartFace { rgba, w: BOARD_W, h: BOARD_H }
}

/// The board a clear cart's plastic is drawn over, between the back and front
/// shells: the same drawn board the core picker opens onto, so a clear cart
/// shows on the shelf what it shows when it opens.
pub fn cart_backing(cart: &Cart) -> CartFace {
    let mut face = cart_backing_raw(cart);
    finish_material_edge(cart,&mut face);
    face
}

fn cart_backing_raw(cart: &Cart) -> CartFace {
    if let Body::Home(_) = body_of(cart) {
        return crate::board::home_shelf_board(cart);
    }
    match gb_shell_of(cart) {
        Some(_) => crate::board::pak_shelf_board(cart),
        None => crate::board::gba_shelf_board(cart),
    }
}

/// Cut a face drawn at a pak's size to that pak's outline.
pub(crate) fn cut_to_shell(face: &mut CartFace, shell: GbShell) {
    cut_to_body(face, Body::Gb(shell));
}

/// Cut a face drawn at a cart's size to that cart's outline.
pub(crate) fn cut_to_body(face: &mut CartFace, body: Body) {
    let s = spec(body);
    for (px, cover) in face.rgba.chunks_exact_mut(4).zip(mask_of(&s).iter()) {
        px[3] = ((px[3] as u32 * *cover as u32 + 127) / 255) as u8;
    }
}

/// The label well on the cart's face, in its logical pixels: x, y, w, h.
pub fn label_rect(cart: &Cart) -> (u32, u32, u32, u32) {
    spec(shape_of(cart)).label
}

/// Logical label size; artwork for `cart_face_with` is `px()` of it.
pub fn label_size(cart: &Cart) -> (u32, u32) {
    let (_, _, lw, lh) = spec(shape_of(cart)).label;
    (lw, lh)
}

/// Android bridge: compose the *upstream v1.7* authentic cartridge layers once
/// on the label-render worker, never per GL frame. The upstream native frontend
/// renders interior -> circuit board -> plastic as separate textures; the Android
/// worker precomposes those layers so its existing bounded 42-texture shelf
/// keeps its memory and performance behavior while matching the visible face.
/// Separate animated board/chrome layering remains part of the U1 follow-up.
pub fn cart_face_with_material(cart: &Cart, art: Option<Vec<u8>>) -> CartFace {
    cart_face_and_layers(cart, art).0
}

/// A cart's face and, for a clear cart, the three layers it is made of
/// (interior, backing, plastic: cart_interior, cart_backing, cart_face),
/// each drawn once (3.2 perf: the selected clear cart's were drawn twice).
pub fn clear_cart_faces(cart: &Cart) -> (CartFace, Option<[CartFace; 3]>) {
    cart_face_and_layers(cart, None)
}

fn cart_face_and_layers(cart: &Cart, art: Option<Vec<u8>>) -> (CartFace, Option<[CartFace; 3]>) {
    let artwork = art.or_else(|| {
        let (w, h) = label_size(cart);
        label_art(cart, px(w), px(h))
    });
    // The title by hand (no label, or Cart Studio's slot. label).
    let by_hand = !home::is_test_cart(cart) && artwork.as_deref().is_none_or(mostly_clear);
    let plastic = cart_face_with(cart, artwork);
    if !is_clear(cart) {
        return (plastic, None);
    }
    let backing = cart_backing(cart);
    let interior = cart_interior(cart);
    assert_eq!((plastic.w, plastic.h), (backing.w, backing.h));
    assert_eq!((plastic.w, plastic.h), (interior.w, interior.h));
    let mut pixels = vec![0u8; plastic.rgba.len()];
    blend_over(&mut pixels, &interior.rgba);
    blend_over(&mut pixels, &backing.rgba);
    if by_hand {
        frost_well(&spec(shape_of(cart)), &mut pixels, &plastic.rgba);
    }
    blend_over(&mut pixels, &plastic.rgba);
    let mut face = CartFace { rgba: pixels, w: plastic.w, h: plastic.h };
    // Source-over can add coverage at an antialiased edge even when every
    // individual layer was clipped. Cap the final silhouette once, not
    // multiply it again, so the intended plastic transparency is preserved.
    finish_material_edge(cart,&mut face);
    (face, Some([interior, backing, plastic]))
}

/// Under a title written by hand, a clear cart's label well is frosted
/// plastic (Siham 2026-11-20): the board behind it blurred and milky, so
/// the chips' printing never reads through the writing.
fn frost_well(s: &Spec, under: &mut [u8], plastic: &[u8]) {
    let (lx, ly, lw, lh) = s.label;
    let (fw, fh) = (px(s.w) as usize, px(s.h) as usize);
    let (x0, y0) = (px(lx) as usize, px(ly) as usize);
    let (x1, y1) = ((px(lx + lw) as usize).min(fw), (px(ly + lh) as usize).min(fh));
    if x1 <= x0 || y1 <= y0 { return; }
    let (w, h) = (x1 - x0, y1 - y0);
    let mut well = Vec::with_capacity(w * h * 4);
    for y in y0..y1 { well.extend_from_slice(&under[(y * fw + x0) * 4..(y * fw + x1) * 4]); }
    crate::mosaic::soften(&mut well, w, h, px(4).max(1) as usize);
    // The haze: the plastic's own colour, halfway to white.
    let psx = s.body == Body::Home(HomeMould::Psx);
    let mid_y = if psx { y0 + h / 5 } else { y0 + h / 2 };
    let mid = (mid_y * fw + x0 + w / 2) * 4;
    let haze = [0, 1, 2].map(|c| (plastic[mid + c] as u32 + 255) / 2);
    let k = density::scale();
    let (wl, hl) = (lw as f32, lh as f32);
    for y in 0..h {
        for x in 0..w {
            let strength = if psx {
                1.0 - label_frame(HomeMould::Psx, x as f32 / k, y as f32 / k, wl, hl)
            } else {
                1.0
            };
            if strength <= 0.0 {
                continue;
            }
            let (from, to) = ((y * w + x) * 4, ((y + y0) * fw + x + x0) * 4);
            for c in 0..3 {
                let frosted = (well[from + c] as u32 * 55 + haze[c] * 45) / 100;
                under[to + c] = if strength >= 1.0 {
                    frosted as u8
                } else {
                    (under[to + c] as f32 * (1.0 - strength) + frosted as f32 * strength).round() as u8
                };
            }
        }
    }
}

/// Straight-alpha source-over. Channel math uses integers and is independent
/// of the caller's wallpaper or GL driver; transparent plastic stays transparent.
fn blend_over(dst: &mut [u8], src: &[u8]) {
    assert_eq!(dst.len(), src.len());
    for (back, top) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let a = u32::from(top[3]);
        if a == 0 { continue; }
        let da = u32::from(back[3]);
        let out_a = a * 255 + da * (255 - a);
        if out_a == 0 { continue; }
        for c in 0..3 {
            let n = u32::from(top[c]) * a * 255
                + u32::from(back[c]) * da * (255 - a);
            back[c] = ((n + out_a / 2) / out_a).min(255) as u8;
        }
        back[3] = ((out_a + 127) / 255) as u8;
    }
}

pub fn cart_face_with(cart: &Cart, art: Option<Vec<u8>>) -> CartFace {
    let s = spec(shape_of(cart));
    // A 3.0 test cart wears slot.'s printed label: its title on a colour.
    if art.is_none() && !home::is_test_cart(cart) {
        if let Some(face) = handwritten(&s, cart) {
            return face;
        }
    }
    // A label mostly see-through (Cart Studio's slot. label: the title by
    // hand) goes on the bare plastic, as a cart with no label.
    if let Some(ink) = art.as_deref().filter(|a| mostly_clear(a)) {
        let mut face = shell_face_of(&s, &shell_for(cart), true);
        paste_written(&s, &mut face, ink);
        if let Body::Home(_) = s.body {
            shade_label_well(&s, &mut face);
        }
        clip_to_silhouette(&s, &mut face);
        return face;
    }
    let mut face = shell_face(&s, &shell_for(cart));
    let scanned = art.is_some();
    let label = match art {
        Some(rgba) => rgba,
        None => generated_label(&s, &label_text(cart)),
    };
    // The plastic as a cart with no label has it, for the edges laid back
    // over a real label (and on PSX, always, to keep the annular disc mask
    // and hollow center spindle hole intact).
    let bare = (scanned || s.body == Body::Home(HomeMould::Psx))
        .then(|| shell_face_of(&s, &shell_for(cart), true).rgba);
    paste_label(&s, &mut face, &label);
    if let Body::Home(_) = s.body {
        shade_label_well(&s, &mut face);
    }
    if let (Some(bare), Body::Home(m)) = (bare, s.body) {
        frame_over_label(&s, m, &mut face, &bare);
    }
    clip_to_silhouette(&s, &mut face);
    face
}

/// Write a game's handwritten title onto `s`'s well, sampling the plastic
/// colour from a printable point (on PSX discs, the upper printable arc above
/// the hollow center spindle hole) and clipping any stray strokes to the
/// annular printable ring on PSX.
fn write_hand_label(
    s: &Spec,
    font: &crate::hand::Hand,
    face: &CartFace,
    cart: &Cart,
) -> crate::hand::Written {
    let (lx, ly, lw, lh) = s.label;
    let (tx, ty, tw, th) = (px(lx), px(ly), px(lw), px(lh));
    let fw = px(s.w);
    let psx = s.body == Body::Home(HomeMould::Psx);
    let sample_y = if psx { ty + th / 5 } else { ty + th / 2 };
    let c = ((sample_y * fw + tx + tw / 2) * 4) as usize;
    let recess = [face.rgba[c], face.rgba[c + 1], face.rgba[c + 2]];
    let mut written = if psx {
        let (w_f, h_f) = (tw as f32, th as f32);
        // Upper printable arc above the mirror hub and hollow spindle hole.
        font.write_in(
            &label_text(cart),
            &cart.stem,
            tw,
            th,
            recess,
            (w_f * 0.185, h_f * 0.12, w_f * 0.63, h_f * 0.175),
            false,
        )
    } else {
        font.write(&label_text(cart), &cart.stem, tw, th, recess)
    };
    if psx {
        let k = density::scale();
        let (wl, hl) = (lw as f32, lh as f32);
        for y in 0..th {
            for x in 0..tw {
                let cover = label_frame(HomeMould::Psx, x as f32 / k, y as f32 / k, wl, hl);
                if cover > 0.0 {
                    let i = (y * tw + x) as usize;
                    written.ink[i] = (written.ink[i] as f32 * (1.0 - cover)).round() as u8;
                }
            }
        }
    }
    written
}

/// No label art: the title by hand on the bare plastic (slot. original
/// 1.16), in black or white marker by the plastic's colour.
fn handwritten(s: &Spec, cart: &Cart) -> Option<CartFace> {
    let font = crate::hand::hand_font()?;
    let mut face = shell_face_of(s, &shell_for(cart), true);
    let written = write_hand_label(s, font, &face, cart);
    paste_ink(s, &mut face, written.colour, &written.ink);
    if let Body::Home(_) = s.body {
        shade_label_well(s, &mut face);
    }
    clip_to_silhouette(s, &mut face);
    Some(face)
}

/// Writing (one coverage byte per well texel) onto the face; clear plastic
/// under the ink becomes as opaque as the ink.
fn paste_ink(s: &Spec, face: &mut CartFace, colour: [u8; 3], coverage: &[u8]) {
    let ink: Vec<u8> = coverage.iter().flat_map(|a| [colour[0], colour[1], colour[2], *a]).collect();
    paste_written(s, face, &ink);
}

/// Ink (straight RGBA at the well's texels) onto the bare plastic.
fn paste_written(s: &Spec, face: &mut CartFace, ink: &[u8]) {
    let (lx_l, ly_l, lw_l, lh_l) = s.label;
    let (lx, ly, lw, lh) = (px(lx_l), px(ly_l), px(lw_l), px(lh_l));
    let (fw, fh) = (px(s.w), px(s.h));
    if ink.len() < (lw * lh * 4) as usize {
        return;
    }
    let masked;
    let ink = if s.body == Body::Home(HomeMould::Psx) {
        let k = density::scale();
        let (wl, hl) = (lw_l as f32, lh_l as f32);
        let mut buf = ink.to_vec();
        for y in 0..lh {
            for x in 0..lw {
                let cover = label_frame(HomeMould::Psx, x as f32 / k, y as f32 / k, wl, hl);
                if cover > 0.0 {
                    let a = ((y * lw + x) * 4 + 3) as usize;
                    buf[a] = (buf[a] as f32 * (1.0 - cover)).round() as u8;
                }
            }
        }
        masked = buf;
        masked.as_slice()
    } else {
        ink
    };
    paste_label(s, face, ink);
    for y in 0..lh.min(fh.saturating_sub(ly)) {
        for x in 0..lw.min(fw.saturating_sub(lx)) {
            let a = ink[((y * lw + x) * 4 + 3) as usize] as u32;
            let d = (((y + ly) * fw + x + lx) * 4 + 3) as usize;
            let under = face.rgba[d] as u32;
            face.rgba[d] = (a + under * (255 - a) / 255).min(255) as u8;
        }
    }
}

/// More than half of the label is fully see-through: handwriting, not a
/// label (a real label's rounded corners are a few percent).
fn mostly_clear(rgba: &[u8]) -> bool {
    let n = rgba.len() / 4;
    n > 0 && rgba.chunks_exact(4).filter(|p| p[3] == 0).count() * 2 > n
}

/// Cart Studio's slot. label: the title by hand at the well's texels, ink
/// over transparency, in black or white for this cart's plastic (the
/// printed label when the hand can't be loaded).
pub fn handwritten_label_art(cart: &Cart) -> (Vec<u8>, u32, u32) {
    let s = spec(shape_of(cart));
    let (_, _, lw, lh) = s.label;
    let (tw, th) = (px(lw), px(lh));
    let Some(font) = crate::hand::hand_font() else {
        return (generated_label(&s, &label_text(cart)), tw, th);
    };
    let face = shell_face_of(&s, &shell_for(cart), true);
    let written = write_hand_label(&s, font, &face, cart);
    let rgba = written.ink.iter().flat_map(|a| {
        let ink = written.colour;
        [ink[0], ink[1], ink[2], *a]
    }).collect();
    (rgba, tw, th)
}

/// The cart with no label at all, its bare plastic (slot. original's
/// bare_face): under a label as it peels off and is put on (beta21).
pub fn bare_face(cart: &Cart) -> CartFace {
    // A clear cart stays clear (Siham 2026-12-04: it turned solid as its
    // label came off): its board and backing under the plastic, the well
    // frosted as under a title by hand.
    if is_clear(cart) {
        let (w, h) = label_size(cart);
        return cart_face_with_material(cart, Some(vec![0u8; (px(w) * px(h) * 4) as usize]));
    }
    let s = spec(shape_of(cart));
    let mut face = shell_face_of(&s, &shell_for(cart), true);
    if let Body::Home(_) = s.body {
        shade_label_well(&s, &mut face);
    }
    clip_to_silhouette(&s, &mut face);
    face
}

/// The label's well on the face, in the face's own pixels: x, y, w, h.
pub fn label_well(cart: &Cart) -> [u32; 4] {
    let (lx, ly, lw, lh) = spec(shape_of(cart)).label;
    [px(lx), px(ly), px(lw), px(lh)]
}

/// The title written by hand step by step (slot. original's hand_reveal):
/// the bare cart it is written on, the ink, and each step's writing (well
/// texels, straight RGBA) with where the marker's nib is.
pub struct HandReveal {
    pub blank: CartFace,
    pub ink: [u8; 3],
    pub frames: Vec<(Vec<u8>, [f32; 2])>,
    pub w: u32,
    pub h: u32,
}

pub fn hand_reveal(cart: &Cart, frames: u32) -> Option<HandReveal> {
    let s = spec(shape_of(cart));
    let font = crate::hand::hand_font()?;
    let blank = bare_face(cart);
    let face = shell_face_of(&s, &shell_for(cart), true);
    let written = write_hand_label(&s, font, &face, cart);
    let colour = written.colour;
    let frames = crate::hand::reveal(&written, frames).into_iter()
        .map(|(cov, pen)| (cov.iter().flat_map(|a| [colour[0], colour[1], colour[2], *a]).collect(), pen))
        .collect();
    Some(HandReveal { blank, ink: colour, frames, w: written.w, h: written.h })
}

/// A home cart's label sits in a well: the well's top and left edges shade
/// it, as on the support-2D captures.
fn shade_label_well(s: &Spec, face: &mut CartFace) {
    if s.body == Body::Home(HomeMould::Psx) {
        return;
    }
    let (lx, ly, lw, lh) = s.label;
    let k = density::scale();
    let (x0, y0, x1, y1) = (px(lx), px(ly), px(lx) + px(lw), px(ly) + px(lh));
    let fw = px(s.w);
    // A shaped well (the Pokemon mini's curved foot, the Game Gear's round
    // corners): no shade where its plastic rises over the label's box.
    let shaped = match s.body { Body::Home(m) => Some(m), _ => None };
    for y in y0..y1.min(px(s.h)) {
        for x in x0..x1.min(fw) {
            let d = ((x - x0).min(y - y0) as f32) / k;
            let outside = shaped.map_or(0.0, |m| label_frame(m,
                (x - x0) as f32 / k, (y - y0) as f32 / k, lw as f32, lh as f32));
            let shade = 0.28 * (1.0 - d / 6.0).max(0.0) * (1.0 - outside);
            if shade <= 0.0 {
                continue;
            }
            let i = ((y * fw + x) * 4) as usize;
            for c in 0..3 {
                face.rgba[i + c] = (face.rgba[i + c] as f32 * (1.0 - shade)).round() as u8;
            }
        }
    }
}

/// How much of a real label the plastic around it covers, in the label's
/// logical pixels, at (x, y) from its top left: 0 where the label shows, 1
/// under the plastic. The Game Gear's recess has round corners and the
/// Pokemon mini's a curved foot; the scans show the scanner's ground or the
/// cart's own plastic there (Siham 2026-11-21).
fn label_frame(m: HomeMould, x: f32, y: f32, w: f32, h: f32) -> f32 {
    match m {
        HomeMould::GameGear | HomeMould::GameGearCodemasters => {
            // A rim over every edge, rounder in the corners; the lower
            // corners less round (Siham 2026-11-21).
            let codemasters = m == HomeMould::GameGearCodemasters;
            let e = if codemasters { 1.0 } else { 3.0 };
            let r = if codemasters { 4.0 } else if y > h / 2.0 { 8.0 } else { 14.0 };
            let cx = x.clamp(e + r, w - e - r);
            let cy = y.clamp(e + r, h - e - r);
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            (d - r + 0.5).clamp(0.0, 1.0)
        }
        // The window's floor (tools/android-mould, measured on its 3x
        // neutral: x 140..795, y 277..1031, corners of 36.7 texels): the
        // label lies under the window's wall, which keeps its round corners
        // and casts its shade (Siham 2026-12-10).
        HomeMould::Android => {
            let (top, bottom, r) = (0.33, h - 0.33, 12.2);
            let cx = x.clamp(r, w - r);
            let cy = y.clamp(top + r, bottom - r);
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            (d - r + 0.5).clamp(0.0, 1.0)
        }
        HomeMould::PokemonMini => {
            let t = (2.0 * x / w - 1.0).abs();
            let foot = h - 2.0 - 0.21 * h * t.powf(2.6);
            let side = (1.5 - x).max(x - (w - 1.5));
            (y - foot + 0.5).max(side + 0.5).clamp(0.0, 1.0)
        }
        // PlayStation 1 CD: annular printable ring (r in 32..151 logical px),
        // keeping the slim polycarbonate edge rim, narrow mirror hub, clamping
        // ring, and hollow center spindle hole uncovered.
        HomeMould::Psx => {
            let r = (x - w / 2.0).hypot(y - h / 2.0);
            let outer = (r - 151.0 + 0.5).clamp(0.0, 1.0);
            let inner = (32.0 - r + 0.5).clamp(0.0, 1.0);
            outer.max(inner)
        }
        _ => 0.0,
    }
}

/// The plastic around a real label laid back over its edges (see
/// `label_frame`), the label shaded where it slips under.
fn frame_over_label(s: &Spec, m: HomeMould, face: &mut CartFace, bare: &[u8]) {
    let (lx, ly, lw, lh) = s.label;
    let k = density::scale();
    // The very texels paste_label covered, so no row of the label is left
    // out at the bottom or the right.
    let (x0, y0) = (px(lx), px(ly));
    let (x1, y1) = (x0 + px(lw), y0 + px(lh));
    let (fw, fh) = (px(s.w), px(s.h));
    let (w, h) = (lw as f32, lh as f32);
    for y in y0..y1.min(fh) {
        for x in x0..x1.min(fw) {
            let (fx, fy) = ((x - x0) as f32 / k, (y - y0) as f32 / k);
            let cover = label_frame(m, fx, fy, w, h);
            // The label's shade just inside the plastic's edge (skipped for
            // PSX, whose disc label is printed flush rather than recessed).
            let near = if m == HomeMould::Psx {
                0.0
            } else {
                (0..=6)
                    .map(|step| label_frame(m, fx, fy - step as f32 * 0.5, w, h)
                        .max(label_frame(m, fx - step as f32 * 0.5, fy, w, h))
                        .max(label_frame(m, fx + step as f32 * 0.5, fy, w, h)))
                    .enumerate()
                    .find(|(_, c)| *c > 0.5)
                    .map(|(step, _)| 0.30 * (1.0 - step as f32 / 7.0))
                    .unwrap_or(0.0)
            };
            let i = ((y * fw + x) * 4) as usize;
            if cover <= 0.0 {
                if near > 0.0 {
                    for c in 0..3 {
                        face.rgba[i + c] = (face.rgba[i + c] as f32 * (1.0 - near)).round() as u8;
                    }
                }
                continue;
            }
            // A clipped sticker has no ink outside its outline, even when
            // the surrounding plastic is clear. Restore the bare alpha too.
            let a = bare[i + 3] as f32 / 255.0 * cover;
            let label_a = face.rgba[i + 3] as f32 / 255.0 * (1.0 - cover);
            let out_a = a + label_a;
            for c in 0..3 {
                face.rgba[i + c] = if out_a > 0.0 {
                    ((bare[i + c] as f32 * a + face.rgba[i + c] as f32 * label_a) / out_a).round() as u8
                } else { 0 };
            }
            face.rgba[i + 3] = (out_a * 255.0).round() as u8;
        }
    }
}

fn clip_to_silhouette(s: &Spec, face: &mut CartFace) {
    for (px, cover) in face.rgba.chunks_exact_mut(4).zip(mask_of(s).iter()) {
        px[3] = ((px[3] as u32 * *cover as u32 + 127) / 255) as u8;
    }
    // Clipping may create new zero-alpha pixels with the old white RGB.
    // Re-bleed after tinting/clipping, not only when reading the source PNG.
    let (w,h) = density::texels(face.w,face.h,face.rgba.len());
    bitmaps::bleed(&mut face.rgba,w,h);
}

fn finish_material_edge(cart: &Cart, face: &mut CartFace) {
    let s = spec(body_of(cart));
    let coverage = mask_of(&s);
    let (w,h) = density::texels(face.w,face.h,face.rgba.len());
    if coverage.len() == (w*h) as usize {
        for (p,&a) in face.rgba.chunks_exact_mut(4).zip(coverage.iter()) {
            p[3] = p[3].min(a);
        }
    }
    bitmaps::bleed(&mut face.rgba,w,h);
}

pub fn label_colour(title: &str) -> [u8; 3] {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in title.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hsv_to_rgb((h % 360) as f32, 0.52, 0.74)
}

pub fn label_text(cart: &Cart) -> String {
    // A Neo Geo set shows its real title ("Metal Slug" for mslug.zip, from
    // FinalBurn Neo's dat); every other cart its file's name.
    let neo_geo = cart.platform == Platform::NeoGeo && !cart.title.trim().is_empty();
    clean_label(if neo_geo { &cart.title } else { &cart.stem })
}

pub fn clean_label(stem: &str) -> String {
    let mut bare = String::with_capacity(stem.len());
    let mut depth = 0u32;
    for ch in stem.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => bare.push(ch),
            _ => {}
        }
    }

    let mut out = String::with_capacity(bare.len());
    for word in bare.split_whitespace().filter(|w| *w != "-") {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        stem.to_string()
    } else {
        out
    }
}

pub fn label_tags(stem: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0u32;
    let mut cur = String::new();
    for ch in stem.chars() {
        match ch {
            '(' | '[' => {
                depth += 1;
                if depth == 1 {
                    cur.clear();
                    continue;
                }
            }
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let t = cur.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                    continue;
                }
            }
            _ => {}
        }
        if depth >= 1 {
            cur.push(ch);
        }
    }
    out
}

/// How much of a clear shell is opaque: 80%.
const CLEAR_ALPHA: u8 = 204;

/// The neutral shell's flat plastic: 50% grey, the level that leaves the game's colour as it is.
const NEUTRAL: u8 = 128;

/// Photoshop's Overlay blend of one channel: the neutral shell is the base layer and the game's
/// colour the blend layer. A base of 50% grey gives the colour exactly, a darker base darkens it
/// toward black and a lighter base lightens it toward white, so the shell's highlights, shadows
/// and embossed console name all follow whatever colour the game sets.
fn overlay(base: u8, colour: u8) -> u8 {
    let (base, colour) = (i32::from(base), i32::from(colour));
    let out = if base >= i32::from(NEUTRAL) {
        colour + ((255 - colour) * (base - i32::from(NEUTRAL)) + 63) / 127
    } else {
        colour - (colour * (i32::from(NEUTRAL) - base) + 64) / i32::from(NEUTRAL)
    };
    out.clamp(0, 255) as u8
}

/// The shell in the game's colour at panel density, filtered from its master
/// (`bitmaps::dense_shell`) before the colour goes on, so a 3x master stays
/// sharp on every screen.
fn shell_face(s: &Spec, shell: &Shell) -> CartFace {
    shell_face_of(s, shell, false)
}

/// `bare`: no label goes on, so the label box takes the plastic too.
fn shell_face_of(s: &Spec, shell: &Shell, bare: bool) -> CartFace {
    let clear = see_through(shell.finish, matches!(s.mould, Mould::Home(_)));
    let src = bitmaps::dense_shell(s.mould, clear);
    let (tw, th) = (px(s.w), px(s.h));
    assert_eq!(src.len(), (tw * th * 4) as usize, "shell bitmap is not {}x{}", tw, th);
    let mut rgba = src.to_vec();
    // The neutral asset is blended with the game's colour everywhere but the label box, which
    // stays the grey of the asset. A clear shell is its own asset with real transparency: what the
    // compositor drew underneath (the board) shows through and stays put while the shell moves.
    // The label box stays opaque.
    let (lx, ly, lw, lh) = s.label;
    let (lx0, ly0, mut lx1, mut ly1) = (px(lx), px(ly), px(lx + lw), px(ly + lh));
    if matches!(s.mould, Mould::Home(m) if crate::home_material::refined(m)) {
        // paste_label scales the origin and size separately. Match its
        // exact texels on fractional-density panels (e.g. the KPA's 4/3x).
        lx1 = lx0 + px(lw);
        ly1 = ly0 + px(lh);
    }
    // A mould's own clear plastic (the WonderSwan Color's, the Pokémon
    // mini's frosted cap) instead of the same 80% everywhere.
    let opacity = match s.mould {
        Mould::Home(m) if clear => home::dense_opacity(m),
        _ => None,
    };
    for y in 0..th {
        for x in 0..tw {
            let on_label = !bare && (lx0..lx1).contains(&x) && (ly0..ly1).contains(&y);
            let i = ((y * tw + x) * 4) as usize;
            if !on_label {
                for c in 0..3 {
                    rgba[i + c] = overlay(rgba[i + c], shell.colour[c]);
                }
            }
            // The asset's own alpha is kept: its transparent corners and sides hold stray RGB
            // (often white), and only the alpha stops that being drawn.
            let own = u32::from(rgba[i + 3]);
            rgba[i + 3] = if on_label {
                255
            } else if clear {
                let k = opacity.as_ref().map_or(CLEAR_ALPHA, |o| o[(y * tw + x) as usize]);
                let k = match s.mould {
                    Mould::Home(m) => crate::home_material::clear_alpha(m, k, src[i]),
                    _ => k,
                };
                ((own * u32::from(k) + 127) / 255) as u8
            } else {
                own as u8
            };
        }
    }
    if let Mould::Home(m) = s.mould {
        if let Some(decal) = home::dense_decal(m) {
            blend_over(&mut rgba, &tinted_decal(m, &decal, shell.colour, clear));
        }
    }
    if shell.finish.has_flecks() {
        // The flecks keep their logical size and place at any density.
        let k = density::scale();
        for y in 0..th {
            for x in 0..tw {
                if !fleck((x as f32 / k) as u32, (y as f32 / k) as u32) {
                    continue;
                }
                let i = ((y * tw + x) * 4) as usize;
                if rgba[i + 3] == 0 {
                    continue;
                }
                let refined = matches!(s.mould, Mould::Home(m) if crate::home_material::refined(m));
                if let Mould::Home(m) = s.mould {
                    if refined && !crate::home_material::plastic_at(m, x as f32 / k, y as f32 / k) {
                        continue;
                    }
                }
                let body = [rgba[i], rgba[i + 1], rgba[i + 2]];
                rgba[i..i + 3].copy_from_slice(&lerp(body, [0xff; 3], 100, 255));
                // Retain antialiasing at the outline instead of turning a
                // barely covered edge texel into an opaque white speck.
                rgba[i + 3] = if refined { rgba[i + 3].max(src[i + 3]) } else { 255 };
            }
        }
    }
    CartFace {
        rgba,
        w: s.w,
        h: s.h,
    }
}

/// The parts of a mould's decal that are its plastic take the cart's colour
/// as the shell does (Siham 2026-11-21): the WonderSwan's guide tabs beside
/// its contacts, the Lynx's lip over them, the Pokemon mini's frosted cap.
/// Boards, contacts and printing keep their own colours.
fn tinted_decal(m: HomeMould, decal: &[u8], colour: [u8; 3], clear: bool) -> std::borrow::Cow<'_, [u8]> {
    // Grey plastic of the decal: its usual grey and where the shell's mid
    // grey sits for it (the tabs a little lighter than the body, the lip a
    // little darker).
    let (grey, at) = match m {
        // The tabs were photographed on a white WonderSwan: their white is
        // the body's own plastic, so it lands on the shell's mid grey and
        // never shows as a light residue on dark colours (Siham 2026-11-21).
        HomeMould::WonderSwan | HomeMould::WonderSwanColor => (232i32, 134i32),
        HomeMould::Lynx => (47, 100),
        // My Card: the white plastic rim of the contact window's photo is
        // the card itself, so it takes the card's colour (no white corners).
        HomeMould::MasterSystemCard => {
            let mut out = decal.to_vec();
            for px in out.chunks_exact_mut(4) {
                if px[3] == 0 { continue; }
                let sat = px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2]);
                let l = (px[0] as i32 + px[1] as i32 + px[2] as i32) / 3;
                if l < 24 || sat > 24 { continue; }
                // Edge texels mix the white rim with the black window: keep
                // that mix, with the card's colour in place of the white.
                let t = ((l - 24) * 255 / (235 - 24)).clamp(0, 255) as u32;
                for c in 0..3 {
                    let plastic = overlay(128, colour[c]) as u32;
                    px[c] = ((plastic * t + px[c] as u32 * (255 - t) + 127) / 255) as u8;
                }
            }
            return std::borrow::Cow::Owned(out);
        }
        HomeMould::PokemonMini => {
            let mut out = decal.to_vec();
            let width = px(m.size().0);
            let k = density::scale();
            for (n, px) in out.chunks_exact_mut(4).enumerate() {
                if px[3] == 0 { continue; }
                let (x, y) = ((n as u32 % width) as f32 / k, (n as u32 / width) as f32 / k);
                if !crate::home_material::decal_plastic_at(m, x, y) { continue; }
                let l = (px[0] as i32 + px[1] as i32 + px[2] as i32) / 3;
                let base = (128 + (l - 225)).clamp(0, 255) as u8;
                for c in 0..3 {
                    // Frosted: the plastic's colour, most of the way to
                    // white (rc2's cap, kept by Siham 2026-11-21).
                    let tinted = overlay(base, colour[c]) as u32;
                    px[c] = ((tinted * 40 + 255 * 60 + 50) / 100) as u8;
                }
                if clear {
                    let alpha = (148 + base.abs_diff(128) as u32 / 2).min(200);
                    px[3] = ((px[3] as u32 * alpha + 102) / 204).min(255) as u8;
                }
            }
            return std::borrow::Cow::Owned(out);
        }
        _ => return std::borrow::Cow::Borrowed(decal),
    };
    let mut out = decal.to_vec();
    let width = px(m.size().0);
    let k = density::scale();
    for (n, px) in out.chunks_exact_mut(4).enumerate() {
        if px[3] == 0 { continue; }
        let (x, y) = ((n as u32 % width) as f32 / k, (n as u32 / width) as f32 / k);
        if !crate::home_material::decal_plastic_at(m, x, y) { continue; }
        let l = (px[0] as i32 + px[1] as i32 + px[2] as i32) / 3;
        let gain = if matches!(m, HomeMould::WonderSwan | HomeMould::WonderSwanColor) { 3 } else { 4 };
        let base = (at + (l - grey) * gain / 5).clamp(0, 255) as u8;
        for c in 0..3 { px[c] = overlay(base, colour[c]); }
    }
    std::borrow::Cow::Owned(out)
}

fn fleck(x: u32, y: u32) -> bool {
    let mut h = x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h.is_multiple_of(100)
}

fn lerp(a: [u8; 3], b: [u8; 3], num: u32, den: u32) -> [u8; 3] {
    let mut out = [0u8; 3];
    for c in 0..3 {
        out[c] = ((a[c] as u32 * (den - num) + b[c] as u32 * num) / den) as u8;
    }
    out
}

fn generated_label(s: &Spec, title: &str) -> Vec<u8> {
    let (_, _, lw, lh) = s.label;
    let bg = label_colour(title);
    let (tw, th) = (px(lw), px(lh));
    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
    for _ in 0..tw * th {
        rgba.extend_from_slice(&[bg[0], bg[1], bg[2], 255]);
    }

    if let Some(font) = text::label_font() {
        let is_psx = s.body == Body::Home(HomeMould::Psx);
        // A disc has its spindle hole where a label's title would sit, so its
        // fallback title goes in the upper print band above the hub, shrinking
        // until every glyph stays inside the annular print ring (inspired by
        // cloudwithax/unslot's `off_print` check).
        let (top, band_h) = if is_psx {
            ((lh as f32 * 0.07) as u32, (lh as f32 * 0.27) as u32)
        } else {
            (0, lh)
        };
        let (max_px, max_h) = match s.mould {
            Mould::Gba => (band_h as f32 / (MAX_LINES as f32 * 1.36), f32::INFINITY),
            Mould::Notched | Mould::Rounded | Mould::Home(_) => {
                let room = (band_h - 2 * PAD) as f32;
                (room / MAX_LINES as f32, room)
            }
        };
        let mut max_w = (lw - 2 * PAD) as f32;
        let layout = loop {
            let layout = text::fit_box(font, title, max_w, max_h, MAX_LINES, max_px, MIN_PX);
            if is_psx && max_w > lw as f32 / 4.0 {
                let inked = text::coverage(lw, band_h, &layout);
                let off_print = (0..band_h).any(|y| {
                    (0..lw).any(|x| {
                        inked[(y * lw + x) as usize] > 0
                            && label_frame(
                                HomeMould::Psx,
                                x as f32,
                                (y + top) as f32,
                                lw as f32,
                                lh as f32,
                            ) > 0.5
                    })
                });
                if off_print {
                    max_w *= 0.9;
                    continue;
                }
            }
            break layout;
        };
        let band_top = px(top);
        let band_th = px(band_h).min(th.saturating_sub(band_top));
        let start = (band_top * tw * 4) as usize;
        let end = start + (band_th * tw * 4) as usize;
        text::draw_centred(&mut rgba[start..end], tw, band_th, &density::scaled(&layout), ink(bg));
    }
    rgba
}

fn ink(bg: [u8; 3]) -> [u8; 3] {
    let luma = 0.2126 * bg[0] as f32 + 0.7152 * bg[1] as f32 + 0.0722 * bg[2] as f32;
    if luma > 140.0 {
        [0x1a, 0x18, 0x16]
    } else {
        [0xf4, 0xf1, 0xea]
    }
}

fn paste_label(s: &Spec, face: &mut CartFace, label: &[u8]) {
    let (lx, ly, lw, lh) = s.label;
    let (lx, ly, lw, lh) = (px(lx), px(ly), px(lw), px(lh));
    let (fw, fh) = (px(s.w), px(s.h));
    if label.len() < (lw * lh * 4) as usize {
        return;
    }
    for y in 0..lh.min(fh.saturating_sub(ly)) {
        for x in 0..lw.min(fw.saturating_sub(lx)) {
            let src = ((y * lw + x) * 4) as usize;
            let a = label[src + 3] as u32;
            if a == 0 {
                continue;
            }
            let d = (((y + ly) * fw + x + lx) * 4) as usize;
            for c in 0..3 {
                face.rgba[d + c] =
                    ((label[src + c] as u32 * a + face.rgba[d + c] as u32 * (255 - a) + 127) / 255)
                        as u8;
            }
        }
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    ]
}

#[cfg(test)]
mod dense_tests {

    /// $SCRATCH_ANDROID_LABELS: each PNG label there, on the Android cart
    /// as the shelf draws it, written beside it as <name>_face.png.
    #[test]
    fn render_android_labels() {
        let Ok(dir) = std::env::var("SCRATCH_ANDROID_LABELS") else { return };
        let k: f32 = std::env::var("SCRATCH_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(3.0);
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            if path.extension().is_none_or(|e| e != "png") || name.ends_with("_face") { continue; }
            let cart = Cart {
                platform: Platform::Android, stem: name.clone(), rom: format!("android-app:{name}").into(),
                label: Some(path.clone()), title: name.clone(), code: String::new(), shell: None, battery: false,
            };
            density::with_scale(k, || {
                let face = cart_face(&cart);
                let (w, h) = density::texels(face.w, face.h, face.rgba.len());
                let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}_face.png"))).unwrap();
                let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
                enc.set_color(png::ColorType::Rgba);
                enc.write_header().unwrap().write_image_data(&face.rgba).unwrap();
            });
        }
    }
    use super::*;

    #[test]
    fn nes_and_neo_geo_shelf_sizes_leave_seated_geometry_intact() {
        for (m, factor) in [(HomeMould::Nes, 0.90*1.05), (HomeMould::Famicom, 0.90*1.05),
                            (HomeMould::NeoGeo, 1.15), (HomeMould::NeoGeoPocket, 1.0)] {
            let body = Body::Home(m);
            let (w, h) = body_box(body);
            assert_eq!(shelf_box(body), (w as f32 * factor, h as f32 * factor));
            assert_eq!(body_seated_box(body), (SEATED_W, (SEATED_W * h + w / 2) / w));
        }
        // All variants retain their previous relative geometry.
        for mould in [HomeMould::MasterSystem,HomeMould::MasterSystemJp,HomeMould::MasterSystemCard,
            HomeMould::WonderSwan,HomeMould::WonderSwanColor] {
            let previous=match mould {
                HomeMould::MasterSystemJp|HomeMould::MasterSystemCard =>
                    (HomeMould::GameGear.size().1 as f32/mould.size().1 as f32).min(1.0),
                _=>1.0,
            };
            assert_eq!(shelf_grow(Body::Home(mould)),previous*1.05);
            assert_eq!(body_seated_box(Body::Home(mould)).0,SEATED_W);
        }
        // Independent of the NES scale, PICO-8 shrinks by 5%.
        assert_eq!(shelf_grow(Body::Home(HomeMould::Pico8)),
            (HomeMould::Nes.size().1 as f32 / HomeMould::Pico8.size().1 as f32)*0.95);
        // The Android cart stands as tall as the PICO-8 cart.
        assert!((shelf_box(Body::Home(HomeMould::Android)).1 - shelf_box(Body::Home(HomeMould::Pico8)).1).abs() < 0.01);
    }

    /// Every shell is coloured at the panel's own density, from its master.
    #[test]
    fn shells_are_built_at_every_density() {
        let bodies = [Body::Gba, Body::Gb(GbShell::Notched), Body::Gb(GbShell::Rounded)]
            .into_iter()
            .chain(HomeMould::ALL.into_iter().map(Body::Home));
        for body in bodies {
            for k in [1.0, 4.0 / 3.0, 2.25, 3.0] {
                density::with_scale(k, || {
                    let s = spec(body);
                    for finish in [Finish::Solid, Finish::Translucent, Finish::Glitter, Finish::SolidGlitter, Finish::ClearGlitter] {
                        let face = shell_face(&s, &Shell { colour: [200, 40, 40], finish });
                        assert_eq!(face.rgba.len(), (px(s.w) * px(s.h) * 4) as usize, "{body:?} at {k}");
                        assert_eq!(mask_of(&s).len(), (px(s.w) * px(s.h)) as usize, "{body:?} at {k}");
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod real_label_tests {
    use super::*;

    #[test]
    fn a_3_0_cart_takes_only_a_label_of_its_wells_shape() {
        // Game Gear: its scans (600x437) fit; a portrait one does not.
        assert!(label_fits(HomeMould::GameGear, 600, 437));
        assert!(!label_fits(HomeMould::GameGear, 300, 600));
        // The western Master System's well is the strip on its top.
        assert!(label_fits(HomeMould::MasterSystem, 690, 100));
        assert!(!label_fits(HomeMould::MasterSystem, 400, 600));
        // The other moulds keep fitting any picture, as before.
        assert!(label_fits(HomeMould::MegaDriveSk, 400, 600));
    }

    #[test]
    fn the_plastic_covers_the_game_gear_corners_and_the_pokemon_minis_foot() {
        let (w, h) = (256.0, 185.0);
        let gg = |x, y| label_frame(HomeMould::GameGear, x, y, w, h);
        assert_eq!(gg(0.5, 0.5), 1.0);
        assert_eq!(gg(w / 2.0, h / 2.0), 0.0);
        assert_eq!(gg(w / 2.0, 1.0), 1.0, "a rim over the edge");
        // The lower corners are less round than the upper ones.
        assert!(gg(6.0, h - 6.0) < gg(6.0, 6.0));
        let mini = |x, y| label_frame(HomeMould::PokemonMini, x, y, 274.0, 149.0);
        assert_eq!(mini(137.0, 100.0), 0.0);
        assert_eq!(mini(10.0, 140.0), 1.0, "the foot curves up at the sides");
        assert_eq!(mini(137.0, 140.0), 0.0);
        // Other moulds' labels stay whole.
        assert_eq!(label_frame(HomeMould::Lynx, 0.0, 0.0, 302.0, 211.0), 0.0);
    }

    #[test]
    fn psx_fallback_label_stays_in_upper_arc_inside_print_ring() {
        let s = spec(Body::Home(HomeMould::Psx));
        let (_, _, lw, lh) = s.label;
        let title = "Super Extra Long PlayStation Championship Edition";
        let bg = label_colour(title);
        let rgba = generated_label(&s, title);
        let (tw, th) = (px(lw), px(lh));
        let k = density::scale();
        let mut ink_pixels = 0usize;
        for y in 0..th {
            for x in 0..tw {
                let i = ((y * tw + x) * 4) as usize;
                let changed = rgba[i] != bg[0] || rgba[i + 1] != bg[1] || rgba[i + 2] != bg[2];
                if !changed {
                    continue;
                }
                ink_pixels += 1;
                let (lx, ly) = (x as f32 / k, y as f32 / k);
                assert!(
                    ly < lh as f32 * 0.40,
                    "PSX fallback glyph leaked below upper arc at logical y={ly}"
                );
                assert!(
                    label_frame(HomeMould::Psx, lx, ly, lw as f32, lh as f32) <= 0.5,
                    "PSX fallback glyph leaked outside annular print ring at ({lx}, {ly})"
                );
            }
        }
        assert!(ink_pixels > 0, "expected PSX fallback title glyphs to render");
    }
}
