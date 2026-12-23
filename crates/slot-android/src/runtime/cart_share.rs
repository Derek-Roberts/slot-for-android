//! Cart share, its scenes first (beta22): one cart at a time between two
//! handhelds on the same network, drawn in slot.'s own moves.
//!
//! Sending: the cart is lifted as when it is held, a ghost of it leaves
//! through the top, getting smaller, while a bar fills under the cart, then
//! the cart comes back down to its place (it was a copy).
//!
//! Receiving: a small ghost of the cart comes down from the top and floats
//! above the middle of the carousel, which steps back, with who sends it,
//! A to take it, B to leave it (Siham's choice b). A: the carousel goes to
//! the cart's system; the ghost grows to its real size on its way to its
//! place, then fills from the bottom as it comes in (a game already there:
//! it lands on the same cart and melts into it once whole). B, or no answer:
//! it goes back up, smaller still.
//!
//! Nothing here touches the network: the transfer drives `progress` and
//! the end of each scene.
use super::*;

/// The cart lifted, the copy leaving, the cart back down (seconds).
const LIFT_S: f32 = 0.22;
const LEAVE_S: f32 = 0.42;
const BACK_S: f32 = 0.30;
/// The cart received coming down, put in its place, sent back up.
const DESCEND_S: f32 = 0.50;
const SETTLE_S: f32 = 0.40;
const AWAY_S: f32 = 0.36;
/// Once whole, a cart received on the same game melts into it.
const MERGE_S: f32 = 0.32;
/// The fill of a cart received takes at least this long.
const FILL_S: f32 = 0.6;
/// A cart offered with no answer goes back up on its own.
const WAIT_S: f32 = 20.0;
/// Away from its place a shared cart is a ghost, smaller: it goes and comes
/// at this size and opacity (a little more than a hidden game's, to read
/// over the carousel).
const AWAY_SIZE: f32 = 0.75;
const GHOST: f32 = 0.75;
/// Under a cart waiting for A or B the carousel makes way, as for a cart
/// going into the slot: the side carts part and fade, the middle one fades,
/// and the cart offered floats alone, as on a page of its own (Siham's
/// idea). They come back the same way.
const RECEDE: f32 = 1.0;

fn ease_in(t: f32) -> f32 { t.clamp(0.0, 1.0).powi(3) }
fn smooth(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
/// Eased past its end a little and back (the cart settling as it stops).
fn ease_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.2 * t * t * t + 1.2 * t * t
}
fn since(at: Instant) -> f32 { at.elapsed().as_secs_f32() }

/// A cart being sent.
pub(super) struct ShareOut {
    pub(super) rack: usize,
    pub(super) started: Instant,
    pub(super) done: Option<Instant>,
    pub(super) progress: f32,
    /// How far it was already lifted (X or two fingers held).
    pub(super) from_lift: f32,
    /// When the other said yes (A): until then the bar waits.
    pub(super) accepted: Option<Instant>,
}

/// A cart coming in.
pub(super) struct ShareIn {
    pub(super) cart: slot_store::Cart,
    face: slot_gfx::TexId,
    pub(super) from: String,
    pub(super) started: Instant,
    pub(super) phase: InPhase,
    pub(super) progress: f32,
    /// When it was whole (all of it received, in its place).
    full: Option<Instant>,
    /// The same game already on a shelf (its rack and ROM): only what comes
    /// with it is taken.
    pub(super) existing: Option<(usize, PathBuf)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum InPhase {
    Invite,
    /// A: from where it waited to its place.
    Accepted { at: Instant, from: [f32; 4] },
    /// B (or the other end gone): back up from where it was.
    Declined { at: Instant, from: [f32; 4] },
}

impl Engine {
    /// X held (or the two-finger swipe up, or SELECT's Share): the middle
    /// cart is sent.
    pub(super) fn start_share_out(&mut self) {
        let from_lift = self.press_lift();
        let shelf = &self.shelves[self.active];
        if shelf.carts.get(shelf.index).is_none() { return; }
        self.share_out = Some(ShareOut { rack: self.active,
            started: Instant::now(), done: None, progress: 0.0, from_lift, accepted: None });
    }

    /// The send's end: the cart comes back down.
    pub(super) fn share_out_done(&mut self) {
        if let Some(out) = self.share_out.as_mut() {
            out.progress = 1.0;
            out.done.get_or_insert_with(Instant::now);
        }
    }

    /// A cart offered by `from`: it comes down and waits for A or B.
    pub(super) fn start_share_in(&mut self, cart: slot_store::Cart, from: String) {
        self.end_share_in();
        let existing = self.shelves.iter().enumerate()
            .find_map(|(rack, shelf)| shelf.carts.iter().find(|c| c.platform == cart.platform && c.stem == cart.stem)
                .map(|c| (rack, c.rom.clone())));
        let face = slot_ui::cart_face_with_material(&cart, None);
        // One texture for every cart that comes in, one at a time.
        let tex = match self.share_tex {
            Some(tex) => { self.gpu.update_face(tex, &face); tex }
            None => { let tex = self.gpu.create_face(&face); self.share_tex = Some(tex); tex }
        };
        self.share_in = Some(ShareIn { cart, face: tex, from, started: Instant::now(),
            phase: InPhase::Invite, progress: 0.0, full: None, existing });
    }

    /// A on a cart waiting: the carousel goes to its system and place; a new
    /// game joins the shelf there (its neighbours part), a game already
    /// there is chosen and the cart comes down on it.
    pub(super) fn accept_share_in(&mut self) {
        let Some(from) = self.share_in.as_ref().filter(|s| s.phase == InPhase::Invite).map(|s| self.share_invite_rect(s))
            else { return };
        let Some(share) = self.share_in.as_ref() else { return };
        let cart = share.cart.clone();
        let existing = share.existing.clone();
        let rack = match &existing {
            Some((rack, _)) => *rack,
            None => if cart.platform == Platform::Gba && carousel_delete::is_gba_video(&cart) { VIDEO_RACK }
                else { cart.platform as usize },
        };
        // As L1 or R1 would: its system's name shows.
        if rack != self.active && self.shelves.get(rack).is_some() {
            self.shelves[self.active].release_hold();
            self.active = rack;
            self.remember_shelf_group();
            self.progress = 0.0;
            self.letter_shown_at = None;
            self.platform_shown_at = Some(Instant::now());
        }
        let Some(shelf) = self.shelves.get_mut(rack) else { return };
        match existing {
            Some((_, rom)) => {
                if let Some(i) = shelf.carts.iter().position(|c| c.rom == rom) { shelf.select(i); }
            }
            None => {
                // In the library's own order, where it will be once read.
                let key = slot_store::sort_key(cart.navigation_title());
                let at = shelf.carts.iter().position(|c| slot_store::sort_key(c.navigation_title()) > key)
                    .unwrap_or(shelf.carts.len());
                let mut carts = shelf.carts.clone();
                carts.insert(at, cart.clone());
                let moves = shelf.update_carts_animated(carts);
                if let Some(i) = shelf.carts.iter().position(|c| c.rom == cart.rom) { shelf.select(i); }
                self.rekey_rack_visuals(rack, &moves);
            }
        }
        if let Some(share) = self.share_in.as_mut() {
            share.phase = InPhase::Accepted { at: Instant::now(), from };
        }
    }

    /// B on a cart waiting, or the transfer failed: it goes back up (a new
    /// game put in leaves the shelf again).
    pub(super) fn decline_share_in(&mut self) {
        let Some(share) = self.share_in.as_ref() else { return };
        let from = match share.phase {
            InPhase::Invite => self.share_invite_rect(share),
            InPhase::Accepted { .. } => self.share_landing(share, self.share_waiting_rect(share)),
            InPhase::Declined { .. } => return,
        };
        if matches!(share.phase, InPhase::Accepted { .. }) && share.existing.is_none() {
            let rom = share.cart.rom.clone();
            let rack = self.active;
            if let Some(shelf) = self.shelves.get_mut(rack) {
                let carts: Vec<slot_store::Cart> = shelf.carts.iter().filter(|c| c.rom != rom).cloned().collect();
                let moves = shelf.update_carts_animated(carts);
                self.rekey_rack_visuals(rack, &moves);
            }
        }
        if let Some(share) = self.share_in.as_mut() {
            share.phase = InPhase::Declined { at: Instant::now(), from };
        }
    }

    fn end_share_in(&mut self) {
        self.share_in = None;
    }

    /// Per frame: scenes over are let go.
    pub(super) fn tick_cart_share(&mut self) {
        if self.share_out.as_ref().and_then(|o| o.done).is_some_and(|at| since(at) >= BACK_S) {
            self.share_out = None;
        }
        if self.share_in.as_ref().is_some_and(|s| s.phase == InPhase::Invite && since(s.started) >= WAIT_S) {
            self.answer_share(false);
            self.decline_share_in();
        }
        if let Some(share) = self.share_in.as_mut() {
            if let InPhase::Accepted { at, .. } = share.phase {
                if share.full.is_none() && share.progress >= 1.0 && since(at) >= SETTLE_S + FILL_S {
                    share.full = Some(Instant::now());
                }
            }
        }
        let over = self.share_in.as_ref().is_some_and(|s| match s.phase {
            InPhase::Declined { at, .. } => since(at) >= AWAY_S,
            // Handed back to the shelf once its face is ready there (a cart
            // just read draws its outline first otherwise).
            InPhase::Accepted { .. } => s.full.is_some_and(|at| since(at) >= MERGE_S
                && ((self.share.keep_selected.is_none() && !self.share.importing
                    && self.shelves[self.active].face(self.shelves[self.active].index).is_some()) || since(at) > 8.0)),
            InPhase::Invite => false,
        });
        if over { self.end_share_in(); }
    }

    /// How far the middle cart is lifted by a send (0 to 1), if one plays.
    pub(super) fn share_lift(&self) -> Option<f32> {
        let out = self.share_out.as_ref().filter(|o| o.rack == self.active)?;
        Some(match out.done {
            Some(at) => 1.0 - smooth(since(at) / BACK_S),
            None => out.from_lift + (1.0 - out.from_lift) * smooth(since(out.started) / LIFT_S),
        })
    }

    /// Whether the middle cart is drawn by a scene rather than by the row.
    pub(super) fn share_hides_cart(&self) -> bool {
        self.share_in.is_some()
    }

    /// How far the carousel has stepped back (0 to 1).
    fn share_back(&self, share: &ShareIn) -> f32 {
        match share.phase {
            InPhase::Invite => smooth(since(share.started) / DESCEND_S),
            InPhase::Accepted { at, .. } => 1.0 - smooth(since(at) / SETTLE_S),
            InPhase::Declined { at, .. } => 1.0 - smooth(since(at) / AWAY_S),
        }
    }

    /// A key while a cart waits: A takes it, B leaves it; nothing else.
    pub(super) fn share_key(&mut self, code: i32, pressed: bool) -> bool {
        // A cart going: B calls it back; the carousel stays put meanwhile.
        if self.share_out.as_ref().is_some_and(|o| o.done.is_none()) {
            if pressed && crate::controls::menu_action(code, self.controls.menu_swap_ab) == 97 {
                self.cancel_share_out();
            }
            // Presses only: a key let go reaches the rest of slot., which
            // otherwise kept it held (Y's next tap then counted as long).
            return pressed && code != crate::controls::MODE;
        }
        if !self.share_in.as_ref().is_some_and(|s| s.phase == InPhase::Invite) { return false; }
        if pressed {
            match crate::controls::menu_action(code, self.controls.menu_swap_ab) {
                96 => { self.answer_share(true); self.accept_share_in(); }
                97 => { self.answer_share(false); self.decline_share_in(); }
                _ => {}
            }
        }
        pressed
    }

    /// The middle cart's place on the carousel.
    fn share_place(&self) -> Option<[f32; 4]> {
        self.shelves.get(self.active)?.selected_rect().map(|(x, y, w, h)| [x, y, w, h])
    }

    /// Where a cart offered waits: above the middle of the carousel, at the
    /// middle cart's height.
    fn share_waiting_rect(&self, share: &ShareIn) -> [f32; 4] {
        // The size this kind of cart has on a shelf, whichever shelf shows.
        let (x, y, w, h) = self.shelves[self.active].resting_rect_for(&share.cart);
        // AWAY_SIZE of its real size, centred where a held cart would be.
        let [lx, ly, lw, lh] = touch::lifted_fully([x, y, w, h]);
        let (sw, sh) = (w * AWAY_SIZE, h * AWAY_SIZE);
        [lx + (lw - sw) / 2.0, ly + (lh - sh) / 2.0, sw, sh]
    }

    /// How far the carousel steps back and how bright it stays (0 and 1
    /// with no cart offered).
    pub(super) fn share_row(&self) -> (f32, f32) {
        let Some(share) = self.share_in.as_ref() else { return (0.0, 1.0) };
        (RECEDE * self.share_back(share), 1.0)
    }

    /// The faces the scenes write (who sends, A and B).
    pub(super) fn prepare_cart_share(&mut self) {
        if self.share_out.is_some() {
            if self.share.pill.is_none() {
                self.share.pill = Some(self.gpu.create_texture(PILL_W, PILL_H, &pill_rgba()));
            }
        }
        let Some(from) = self.share_in.as_ref().filter(|s| s.phase == InPhase::Invite).map(|s| s.from.clone())
            else { return };
        self.controls_face(&format!("FROM {}", from.to_uppercase()), true);
        self.share_hint("A", "ACCEPT");
        self.share_hint("B", "DECLINE");
    }

    /// A button for the carousel's line: in white, or in the dark ink a
    /// light wallpaper gives the carousel's words, the keycap as it is (as
    /// the core picker's and a collection's edit buttons).
    fn share_hint(&mut self, key: &'static str, label: &'static str) -> (slot_gfx::TexId, u32) {
        let light = self.shelf_ink().is_some();
        let swap = self.controls.menu_swap_ab;
        if let Some(&hint) = self.share.hints.get(&(key, label, light, swap)) { return hint; }
        let face = collection_session::collection_hint_face(key, label, swap, light);
        let hint = (self.gpu.create_face(&face), face.w);
        self.share.hints.insert((key, label, light, swap), hint);
        hint
    }

    fn share_hint_face(&self, key: &'static str, label: &'static str) -> Option<(slot_gfx::TexId, u32)> {
        self.share.hints.get(&(key, label, self.shelf_ink().is_some(), self.controls.menu_swap_ab)).copied()
    }

    /// Over the carousel: the copy leaving and the bar of a send; a cart
    /// coming down, waiting, put in or sent back.
    pub(super) fn draw_cart_share(&self, out: &mut Vec<Draw>) {
        if let Some(send) = self.share_out.as_ref().filter(|o| o.rack == self.active) {
            self.draw_share_out(send, out);
        }
        if let Some(share) = self.share_in.as_ref() { self.draw_share_in(share, out); }
    }

    fn draw_share_out(&self, send: &ShareOut, out: &mut Vec<Draw>) {
        let Some(place) = self.share_place() else { return };
        let shelf = &self.shelves[self.active];
        // The cart itself is lifted and set down by the row, as a long
        // press does: nothing to hand back at the end.
        let [x, y, w, h] = self.lifted(place);
        // A ghost of it leaves, getting smaller as it goes up through the
        // top of the screen.
        let t = (since(send.started) - LIFT_S) / LEAVE_S;
        if send.done.is_none() && (0.0..1.0).contains(&t) {
            let e = ease_in(t);
            let size = 1.0 + (AWAY_SIZE - 1.0) * smooth(t);
            let (gw, gh) = (w * size, h * size);
            let to = -gh - 12.0;
            let alpha = 1.0 + (GHOST - 1.0) * smooth(t / 0.3);
            shelf.draw_selected_at(x + (w - gw) / 2.0, y + (to - y) * e, gw, gh, alpha, out);
        }
        let shown = match send.done { Some(at) => 1.0 - smooth(since(at) / (BACK_S * 0.6)), None => smooth(t) };
        if shown <= 0.0 { return; }
        // A fine rounded bar on the carousel's line for buttons, whatever
        // the cart (B calls it back, as B does everywhere: no button for
        // it). Waiting for the other's A, it shows it waits; then it fills.
        let message = self.shelf_toast.as_ref().map_or(1.0, |(_, long, at)| {
            slot_ui::shelf_feedback_mix(at.elapsed().as_millis() as u64, if *long { 3500 } else { 2000 }).0
        });
        let shown = shown * message;
        if let (Some(pill), true) = (self.share.pill, shown > 0.0) {
            let (bw, bh) = (BAR_W, 6.0);
            let (bx, by) = ((out_w() as f32 - bw) / 2.0, 386.0 + (slot_ui::HINT_H as f32 - bh) / 2.0);
            out.push(Draw::Tex { x: bx, y: by, w: bw, h: bh, tex: pill, alpha: 0.2 * shown });
            let mut piece = |x0: f32, x1: f32, alpha: f32| {
                let (x0, x1) = (x0.clamp(0.0, bw), x1.clamp(0.0, bw));
                let fw = (x1 - x0).max(bh);
                if x1 - x0 <= 0.5 || alpha <= 0.0 { return; }
                let x = bx + x0.min(bw - fw);
                out.push(Draw::Tex { x: x - 3.0, y: by - 3.0, w: fw + 6.0, h: bh + 6.0, tex: pill, alpha: 0.16 * alpha });
                out.push(Draw::Tex { x, y: by, w: fw, h: bh, tex: pill, alpha: 0.95 * alpha });
            };
            // The wait fades as the fill starts.
            let waiting = 1.0 - send.accepted.map_or(0.0, |at| smooth(since(at) / 0.25));
            if waiting > 0.0 && send.done.is_none() {
                let phase = since(send.started);
                // A light going to and fro (Siham's pick of two).
                let seg = bw * 0.3;
                let p = (1.0 - (phase * std::f32::consts::TAU / 1.6).cos()) / 2.0;
                let x0 = (bw - seg) * p;
                piece(x0, x0 + seg, shown * waiting);
            }
            let fill = if send.done.is_some() { 1.0 } else { send.progress.clamp(0.0, 1.0) };
            if send.accepted.is_some() || send.done.is_some() { piece(0.0, bw * fill, shown * (1.0 - waiting)); }
        }
    }

    /// The scene's buttons on the carousel's own line for them (above the
    /// slot, where the core picker shows its keys); a message shown there
    /// takes their place for as long as it stays, as for the picker's.
    fn draw_share_hints(&self, hints: &[(slot_gfx::TexId, u32)], shown: f32, out: &mut Vec<Draw>) {
        let message = self.shelf_toast.as_ref().map_or(1.0, |(_, long, at)| {
            slot_ui::shelf_feedback_mix(at.elapsed().as_millis() as u64, if *long { 3500 } else { 2000 }).0
        });
        let alpha = shown * message;
        if alpha <= 0.0 { return; }
        for (tex, w, x) in slot_ui::centred_hints(hints, slot_ui::LEGEND_GAP) {
            out.push(Draw::Tex { x, y: 386.0, w: w as f32, h: slot_ui::HINT_H as f32, tex, alpha });
        }
    }

    /// Where a cart received ends: its place, with its own proportions.
    fn share_landing(&self, _share: &ShareIn, or: [f32; 4]) -> [f32; 4] {
        // Exactly where and as large as the shelf draws it: no jump when
        // the shelf takes it back.
        self.share_place().unwrap_or(or)
    }

    /// Where a cart offered is drawn: coming down, then floating.
    fn share_invite_rect(&self, share: &ShareIn) -> [f32; 4] {
        let [x, y, w, h] = self.share_waiting_rect(share);
        let t = since(share.started) / DESCEND_S;
        let top = -h - 12.0;
        let float = if t > 1.0 { (since(share.started) - DESCEND_S) * std::f32::consts::TAU / 1.8 } else { 0.0 };
        [x, top + (y - top) * ease_back(t) - 4.0 * float.sin(), w, h]
    }

    fn draw_share_in(&self, share: &ShareIn, out: &mut Vec<Draw>) {
        // The middle cart makes way for it, and comes back (a new game put
        // in is the cart coming in: drawn below).
        let new_in_place = matches!(share.phase, InPhase::Accepted { .. }) && share.existing.is_none();
        if let (false, Some([x, y, w, h])) = (new_in_place, self.share_place()) {
            let alpha = 1.0 - self.share_back(share);
            if alpha > 0.0 {
                let shelf = &self.shelves[self.active];
                shelf.draw_selected_shadow([x, y, w, h], 1.0, alpha, out);
                shelf.draw_selected_at(x, y, w, h, alpha, out);
            }
        }
        match share.phase {
            InPhase::Invite => {
                // A small ghost comes down from the top and floats there.
                let [x, y, w, h] = self.share_invite_rect(share);
                let t = since(share.started) / DESCEND_S;
                out.push(Draw::Tex { x, y, w, h, tex: share.face, alpha: GHOST * smooth(t / 0.4) });
                self.draw_share_invite(share, out);
            }
            InPhase::Accepted { at, from } => {
                // It grows to its real size on its way to its place, then
                // fills from the bottom, ghost to whole, as it comes in.
                let t = since(at) / SETTLE_S;
                let to = self.share_landing(share, from);
                let e = smooth(t);
                let rect: [f32; 4] = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * e);
                let merge = share.full.map_or(0.0, |f| smooth(since(f) / MERGE_S));
                if share.existing.is_some() && merge > 0.0 {
                    // Whole, on the same game: a little swell as it melts in.
                    let [x, y, w, h] = rect;
                    let s = 1.0 + 0.05 * (merge * std::f32::consts::PI).sin();
                    let (sw, sh) = (w * s, h * s);
                    out.push(Draw::Tex { x: x - (sw - w) / 2.0, y: y - (sh - h) / 2.0, w: sw, h: sh,
                        tex: share.face, alpha: 1.0 - merge });
                } else {
                    // Its shadow comes as it lands, as the shelf will draw it.
                    if share.existing.is_none() {
                        self.shelves[self.active].draw_selected_shadow(rect, 1.0, e, out);
                    }
                    // Never faster than FILL_S once landed: a small game
                    // already whole went from ghost to whole in one frame.
                    let filled = if t < 1.0 { 0.0 }
                        else { share.progress.clamp(0.0, 1.0).min(smooth((since(at) - SETTLE_S) / FILL_S)) };
                    share_fill(rect, share.face, filled, out);
                }
            }
            InPhase::Declined { at, from } => {
                // Smaller still, back up and gone.
                let t = since(at) / AWAY_S;
                let [x, y, w, h] = from;
                let s = 1.0 - 0.3 * smooth(t);
                let (sw, sh) = (w * s, h * s);
                let top = -sh - 12.0;
                out.push(Draw::Tex { x: x + (w - sw) / 2.0, y: y + (top - y) * ease_in(t), w: sw, h: sh,
                    tex: share.face, alpha: GHOST * (1.0 - smooth((t - 0.4) / 0.6)) });
            }
        }
    }

    /// Who sends it, A and B, below the carousel (where a system's name
    /// shows), once it waits.
    fn draw_share_invite(&self, share: &ShareIn, out: &mut Vec<Draw>) {
        let shown = smooth((since(share.started) - DESCEND_S * 0.6) / 0.25);
        let [_, y, _, h] = self.share_waiting_rect(share);
        if let Some(&(tex, w, th)) = self.controls_faces.get(&Self::face_key(&format!("FROM {}", share.from.to_uppercase()), true)) {
            let s = 0.7;
            let (dw, dh) = (w as f32 * s, th as f32 * s);
            // Dark over a light wallpaper, as the carousel's own words.
            let ink = self.shelf_ink();
            if ink.is_some() { out.push(Draw::Ink(ink)); }
            out.push(Draw::Tex { x: out_w() as f32 / 2.0 - dw / 2.0, y: y + h + 18.0, w: dw, h: dh, tex, alpha: shown });
            if ink.is_some() { out.push(Draw::Ink(None)); }
        }
        let hints: Vec<(slot_gfx::TexId, u32)> = [("A", "ACCEPT"), ("B", "DECLINE")].iter()
            .filter_map(|&(k, l)| self.share_hint_face(k, l)).collect();
        self.draw_share_hints(&hints, shown, out);
    }
}

const PILL_W: u32 = 96;
/// The send's bar, centred on the buttons' line.
const BAR_W: f32 = 180.0;

const PILL_H: u32 = 12;

/// A white pill: rounded ends, soft edges (premultiplied).
fn pill_rgba() -> Vec<u8> {
    let (w, h) = (PILL_W as f32, PILL_H as f32);
    let r = h / 2.0;
    let mut px = Vec::with_capacity((PILL_W * PILL_H * 4) as usize);
    for yi in 0..PILL_H {
        for xi in 0..PILL_W {
            let (x, y) = (xi as f32 + 0.5, yi as f32 + 0.5);
            let cx = x.clamp(r, w - r);
            let d = ((x - cx).powi(2) + (y - r).powi(2)).sqrt();
            let a = ((r - d + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            px.extend_from_slice(&[a, a, a, a]);
        }
    }
    px
}

/// A cart coming in: a ghost, whole from the bottom up to `filled`.
fn share_fill(rect: [f32; 4], tex: slot_gfx::TexId, filled: f32, out: &mut Vec<Draw>) {
    let [x, y, w, h] = rect;
    if filled < 1.0 { out.push(Draw::Tex { x, y, w, h, tex, alpha: GHOST }); }
    if filled > 0.0 {
        let top = y + h * (1.0 - filled);
        let v = 1.0 - filled;
        out.push(Draw::Quad { corners: [[x, top], [x + w, top], [x + w, y + h], [x, y + h]],
            tex, uv: [0.0, v, 1.0, filled], alpha: 1.0 });
    }
}

#[cfg(all(test, target_os = "linux"))]
mod preview {
    use super::*;

    fn entries() -> Vec<RomEntry> {
        let json: Vec<String> = [("Advance Wars", "GBA"), ("Golden Sun", "GBA"), ("Kirby Nightmare in Dream Land", "GBA"),
            ("Metroid Fusion", "GBA"), ("Pokemon Emerald", "GBA"), ("Wario Ware", "GBA"),
            ("Chrono Trigger", "SNES"), ("Super Metroid", "SNES"),
            ("Kirby's Adventure", "NES"), ("Metroid", "NES")].iter().map(|(n, p)| format!(
            r#"{{"title":"{n}","platform":"{p}","uri":"content://roms/{n}.{e}","code":""}}"#,
            e = match *p { "GBA" => "gba", "NES" => "nes", _ => "sfc" })).collect();
        serde_json::from_str(&format!("[{}]", json.join(","))).unwrap()
    }

    /// Half the panel's size: the films stay light.
    fn halved(rgba: &[u8], (w, h): (u32, u32)) -> Vec<u8> {
        let (hw, hh) = (w / 2, h / 2);
        let mut out = Vec::with_capacity((hw * hh * 4) as usize);
        for y in 0..hh {
            for x in 0..hw {
                for c in 0..4 {
                    let at = |dx: u32, dy: u32| rgba[(((y * 2 + dy) * w + x * 2 + dx) * 4 + c) as usize] as u32;
                    out.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8);
                }
            }
        }
        out
    }

    /// Frames as the scene plays, each with its time (ms): the carousel's
    /// own motion runs in real time with it.
    fn film(engine: &mut Engine, ms: u64, mut step: impl FnMut(&mut Engine, u64)) -> Vec<(u64, Vec<u8>)> {
        let size = panel_size();
        let start = Instant::now();
        let mut frames = Vec::new();
        let mut next = 0u64;
        while next <= ms {
            while (start.elapsed().as_millis() as u64) < next { std::thread::sleep(std::time::Duration::from_millis(1)); }
            let at = start.elapsed().as_millis() as u64;
            step(engine, at);
            engine.draw(0, || {});
            let mut rgba = halved(&engine.gpu.read_frame(), size);
            // As the screen shows it: the panel has no transparency.
            for px in rgba.chunks_exact_mut(4) { px[3] = 255; }
            frames.push((at, rgba));
            next = (at / 33 + 1) * 33;
        }
        frames
    }

    fn save_film(dir: &std::path::Path, name: &str, frames: &[(u64, Vec<u8>)], (w, h): (u32, u32)) {
        let dir = dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (w / 2, h / 2);
        for (at, rgba) in frames {
            let file = std::io::BufWriter::new(std::fs::File::create(dir.join(format!("{at:05}.png"))).unwrap());
            let mut enc = png::Encoder::new(file, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(rgba).unwrap();
        }
    }

    fn settle(engine: &mut Engine) {
        for _ in 0..60 {
            engine.draw(0, || {});
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    }

    /// $SCRATCH_SHARE: the cart share scenes on the real carousel, filmed.
    #[test]
    fn film_cart_share() {
        let Ok(dir) = std::env::var("SCRATCH_SHARE") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _surface = slot_gfx::TestEgl::new();
        let mut engine = Engine::new(1, Some(&entries())).unwrap();
        // With a wallpaper, to see the ghosts over a picture.
        engine.settings.wallpaper = crate::settings::WallpaperPick::Slot;
        engine.reload_wallpaper(None);
        let gba = Platform::Gba as usize;
        engine.active = gba;
        engine.shelves[gba].select(1);
        settle(&mut engine);
        let size = panel_size();
        // Sending Golden Sun: lifted, a ghost leaves, the other says
        // nothing for a while, then it goes, then back down; in each wait.
        {
            engine.start_share_out();
            let frames = film(&mut engine, 4600, |e, at| {
                if at >= 2200 { if let Some(out) = e.share_out.as_mut() { out.accepted.get_or_insert_with(Instant::now); } }
                if let Some(out) = e.share_out.as_mut() { out.progress = ((at as f32 - 2300.0) / 1500.0).clamp(0.0, 1.0); }
                if at >= 3900 && e.share_out.as_ref().is_some_and(|o| o.done.is_none()) { e.share_out_done(); }
                e.tick_cart_share();
            });
            save_film(&dir, "1_send", &frames, size);
            settle(&mut engine);
        }
        // The New collection tile, chosen, in Light then Dark.
        for (appearance, name) in [(crate::settings::Appearance::LIGHT, "6_new_collection_light"),
                                   (crate::settings::Appearance::DARK, "6_new_collection_dark")] {
            engine.settings.appearance = appearance;
            engine.overlay = ShelfOverlay::Shelves { rack: NEW_TILE };
            settle(&mut engine);
            let frames = film(&mut engine, 300, |_, _| {});
            save_film(&dir, name, &frames, size);
        }
        engine.overlay = ShelfOverlay::None;
        engine.settings.appearance = crate::settings::Appearance::DARK;
        settle(&mut engine);
        // A new game offered on the Super Nintendo's shelf: it waits, A, the
        // carousel goes to the GBA, it is put in, the bar ends.
        engine.active = Platform::Snes as usize;
        settle(&mut engine);
        let incoming = slot_store::Cart { platform: Platform::Gba, stem: "Mother 3".into(), title: "Mother 3".into(),
            code: String::new(), rom: PathBuf::from("content://roms/Mother 3.gba"), label: None, shell: None, battery: false };
        engine.start_share_in(incoming.clone(), "Siham's KPA".into());
        let frames = film(&mut engine, 4100, |e, at| {
            if at >= 1500 && e.share_in.as_ref().is_some_and(|s| s.phase == InPhase::Invite) { e.accept_share_in(); }
            if let Some(s) = e.share_in.as_mut() { s.progress = ((at as f32 - 1900.0) / 1800.0).clamp(0.0, 1.0); }
            e.tick_cart_share();
        });
        save_film(&dir, "2_receive_new", &frames, size);
        settle(&mut engine);
        // Golden Sun offered while it is on the shelf: it comes down on it.
        engine.shelves[gba].select(4);
        settle(&mut engine);
        let same = engine.shelves[gba].carts.iter().find(|c| c.stem == "Golden Sun").cloned().unwrap();
        engine.start_share_in(same, "Siham's KPA".into());
        let frames = film(&mut engine, 3300, |e, at| {
            if at >= 1500 && e.share_in.as_ref().is_some_and(|s| s.phase == InPhase::Invite) { e.accept_share_in(); }
            if let Some(s) = e.share_in.as_mut() { s.progress = ((at as f32 - 1900.0) / 900.0).clamp(0.0, 1.0); }
            e.tick_cart_share();
        });
        save_film(&dir, "3_receive_existing", &frames, size);
        settle(&mut engine);
        // Declined: it goes back up.
        let other = slot_store::Cart { stem: "Castlevania".into(), title: "Castlevania".into(),
            rom: PathBuf::from("content://roms/Castlevania.gba"), ..incoming };
        engine.start_share_in(other, "Siham's KPA".into());
        let frames = film(&mut engine, 2100, |e, at| {
            if at >= 1500 && e.share_in.as_ref().is_some_and(|s| s.phase == InPhase::Invite) { e.decline_share_in(); }
            e.tick_cart_share();
        });
        save_film(&dir, "4_decline", &frames, size);
        settle(&mut engine);
        // A NES cart offered while the GBA shelf shows: its own size.
        let nes = slot_store::Cart { platform: Platform::Nes, stem: "Zelda".into(), title: "The Legend of Zelda".into(),
            code: String::new(), rom: PathBuf::from("content://roms/Zelda.nes"), label: None, shell: None, battery: true };
        engine.start_share_in(nes, "KPA 2".into());
        let frames = film(&mut engine, 4100, |e, at| {
            if at >= 1500 && e.share_in.as_ref().is_some_and(|s| s.phase == InPhase::Invite) { e.accept_share_in(); }
            if let Some(s) = e.share_in.as_mut() { s.progress = ((at as f32 - 1900.0) / 1500.0).clamp(0.0, 1.0); }
            e.tick_cart_share();
        });
        save_film(&dir, "5_receive_nes", &frames, size);
    }
}

// ---------------------------------------------------------------------------
// The share itself: the network, what comes and goes, the save's choice.

/// Android holds the Wi-Fi's multicast lock while this is up (MainActivity
/// polls it every frame, as for Multiplayer).
pub(super) static SHARE_NEEDS_MULTICAST: AtomicBool = AtomicBool::new(false);
/// The cart's file Android copies for a send.
pub(super) static SHARE_ROM_URI: Mutex<String> = Mutex::new(String::new());
/// A game received, for Android to put in the ROM folder: its file, then
/// its system ("path\nGBA").
pub(super) static SHARE_IMPORT: Mutex<String> = Mutex::new(String::new());
/// The save's question at a received cart's first launch: who it came
/// from, whether this handheld has a save of its own, the game.
pub(super) static SHARE_CHOICE_TEXT: Mutex<String> = Mutex::new(String::new());

/// Android: ask for the Wi-Fi (address, lock), copy a cart's file, put a
/// game in the ROM folder, ask the save's question.
const UI_SHARE_WIFI: i32 = 24;
const UI_SHARE_CHOICE: i32 = 25;
const UI_SHARE_ROM: i32 = 26;
const UI_SHARE_IMPORT: i32 = 27;
/// The carousel left alone this long before the handheld waits for carts.
const LISTEN_AFTER: Duration = Duration::from_millis(1200);

/// The share's network side and what it waits for.
#[derive(Default)]
pub(super) struct ShareLink {
    ip: Option<std::net::Ipv4Addr>,
    /// This handheld, as its player named it in Android.
    name: String,
    asked_at: Option<Instant>,
    failed_at: Option<Instant>,
    idle_since: Option<Instant>,
    listener: Option<crate::cart_share_net::Listener>,
    sending: Option<crate::cart_share_net::Sending>,
    /// A send waiting for its file and the network, since when.
    send_cart: Option<slot_store::Cart>,
    send_asked: Option<Instant>,
    /// When the Wi-Fi's address was last asked again while waiting (it can
    /// change when the Wi-Fi comes back).
    ip_checked: Option<Instant>,
    rom_ready: Option<PathBuf>,
    offer: Option<crate::cart_share_net::Offer>,
    label_bytes: Option<Vec<u8>>,
    importing: bool,
    choice: Option<ShareChoice>,
    /// A game received, to keep in the middle once the library has it:
    /// its rack and file name (lowercase).
    keep_selected: Option<(usize, String, Instant)>,
    /// The send's bar (a rounded white pill), and the scenes' buttons by
    /// key, word, light shelf and A/B swapped.
    pill: Option<slot_gfx::TexId>,
    hints: std::collections::HashMap<(&'static str, &'static str, bool, bool), (slot_gfx::TexId, u32)>,
}

struct ShareChoice {
    pending: PathBuf,
    platform: Platform,
    stem: String,
}

fn share_root() -> Option<PathBuf> {
    PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(root, _)| root.clone())
}

fn ui(action: i32) {
    UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(action);
}

/// A game's portable key (library::game_keys), from its system and file.
fn portable_file(platform: Platform, file: &str) -> String {
    core_selection::key_of_name(&format!("{}/{}", platform.dir_name().to_lowercase(), file.to_lowercase()))
}

/// A game's battery files, in every core's folder: (core folder, file).
fn local_saves(root: &Path, stem: &str) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    for core in std::fs::read_dir(root.join("Saves")).into_iter().flatten().flatten() {
        if !core.path().is_dir() { continue; }
        let name = core.file_name().to_string_lossy().into_owned();
        for ext in ["srm", "rtc"] {
            let file = core.path().join(format!("{stem}.{ext}"));
            if file.is_file() { found.push((name.clone(), file)); }
        }
    }
    found
}

/// Where a received save waits for its game's first launch.
fn pending_dir(root: &Path, platform: Platform, stem: &str) -> PathBuf {
    root.join("Shared").join("Pending").join(platform.dir_name()).join(stem)
}

/// Nothing is ever deleted: what a choice sets aside goes here.
fn backup_dir(root: &Path, platform: Platform, stem: &str, what: &str) -> PathBuf {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    root.join("Shared").join("Backups").join(platform.dir_name()).join(format!("{stem} {now} {what}"))
}

fn move_into(file: &Path, dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(file.file_name().unwrap_or_default());
    std::fs::rename(file, &target).or_else(|_| {
        std::fs::copy(file, &target)?;
        std::fs::remove_file(file)
    })
}

impl Engine {
    /// Whether this handheld may wait for a cart now: on its carousel, the
    /// screen up, nothing else going on.
    fn share_can_listen(&self) -> bool {
        self.game.is_none() && !self.inserted && self.progress == 0.0
            && self.overlay == ShelfOverlay::None && !self.any_picker_open()
            && self.collection_picker.is_none() && self.collection_edit.is_none()
            && !self.external_pending && !self.lid_covered && self.lid_t <= 0.0
            && self.share_out.is_none() && self.share.sending.is_none() && self.share.send_cart.is_none()
            && !ROMS_MISSING.load(Ordering::Acquire)
    }

    fn ask_share_wifi(&mut self) {
        SHARE_NEEDS_MULTICAST.store(true, Ordering::Release);
        if self.share.ip.is_none() && self.share.asked_at.is_none_or(|at| at.elapsed() > Duration::from_secs(5)) {
            self.share.asked_at = Some(Instant::now());
            ui(UI_SHARE_WIFI);
        }
    }

    /// Android's answer: the Wi-Fi address (the lock held) and this
    /// handheld's name, or why not.
    pub(super) fn share_network(&mut self, ip: &str, name: &str) {
        let ip = ip.parse().ok();
        // Another address (the Wi-Fi came back elsewhere): listen there.
        if ip != self.share.ip { self.share.listener = None; }
        self.share.ip = ip;
        self.share.failed_at = None;
        self.share.name = name.chars().filter(|c| !c.is_control()).take(40).collect();
        if self.share.name.trim().is_empty() { self.share.name = "a handheld".into(); }
        self.share.asked_at = None;
        self.continue_share_out();
    }

    pub(super) fn share_network_error(&mut self, reason: &str) {
        self.share.ip = None;
        self.share.listener = None;
        self.share.asked_at = None;
        self.share.failed_at = Some(Instant::now());
        if self.share.send_cart.take().is_some() {
            self.share_out_done();
            set_message(reason.to_owned());
        }
    }

    /// X held, or two fingers swiped up: the middle cart goes to the
    /// handheld waiting on this Wi-Fi.
    pub(super) fn request_share(&mut self) {
        if self.share_out.is_some() || self.share_in.is_some() || self.share.sending.is_some() { return; }
        let shelf = &self.shelves[self.active];
        let Some(cart) = shelf.carts.get(shelf.index).cloned() else { return };
        let uri = cart.rom.to_string_lossy().into_owned();
        if !uri.starts_with("content://") {
            set_message("This cart can't be shared.".into());
            return;
        }
        // Its own carousel must not answer its own search.
        self.share.listener = None;
        self.start_share_out();
        *SHARE_ROM_URI.lock().unwrap_or_else(|e| e.into_inner()) = uri;
        self.share.rom_ready = None;
        self.share.send_cart = Some(cart);
        self.share.send_asked = Some(Instant::now());
        ui(UI_SHARE_ROM);
        // Asked again whatever was asked before: the Wi-Fi may be back.
        self.share.ip = None;
        self.share.asked_at = None;
        self.ask_share_wifi();
        self.continue_share_out();
    }

    /// B while a cart goes: nothing more is sent; the other handheld's cart
    /// goes back up.
    fn cancel_share_out(&mut self) {
        self.share.sending = None;
        self.share.send_cart = None;
        self.share.rom_ready = None;
        self.share_out_done();
        set_message("Cancelled.".into());
    }

    /// Android copied the cart's file (empty: it couldn't).
    pub(super) fn share_rom_ready(&mut self, path: &str) {
        if self.share.send_cart.is_none() { return; }
        if path.is_empty() {
            self.share.send_cart = None;
            self.share_out_done();
            set_message("Couldn't read this game's file.".into());
            return;
        }
        self.share.rom_ready = Some(PathBuf::from(path));
        self.continue_share_out();
    }

    /// The file and the network both there: the search starts.
    fn continue_share_out(&mut self) {
        let (Some(ip), Some(rom)) = (self.share.ip, self.share.rom_ready.clone()) else { return };
        let Some(cart) = self.share.send_cart.take() else { return };
        self.share.rom_ready = None;
        let started = self.share_outgoing(&cart, &rom)
            .and_then(|out| crate::cart_share_net::Sending::start(ip, out));
        match started {
            Ok(sending) => self.share.sending = Some(sending),
            Err(error) => {
                crate::log_warn(&format!("cart share: not sent: {error}"));
                self.share_out_done();
                set_message("Couldn't share this cart.".into());
            }
        }
    }

    fn share_outgoing(&self, cart: &slot_store::Cart, rom: &Path) -> std::io::Result<crate::cart_share_net::Outgoing> {
        use crate::cart_share_net::{Offer, Outgoing, SaveFile};
        let root = share_root().ok_or_else(|| std::io::Error::other("no app folder"))?;
        let file = rom.file_name().and_then(|f| f.to_str()).unwrap_or_default().to_owned();
        let rom_size = std::fs::metadata(rom)?.len();
        let mut saves = Vec::new();
        let mut bytes = Vec::new();
        for (core, path) in local_saves(&root, &cart.stem).into_iter().take(16) {
            let Ok(data) = std::fs::read(&path) else { continue };
            if data.len() > 8 * 1024 * 1024 { continue; }
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            saves.push(SaveFile { path: format!("{core}/{name}"), size: data.len() as u32 });
            bytes.push(data);
        }
        let label = cart.label.as_ref().and_then(|p| std::fs::read(p).ok())
            .filter(|b| !b.is_empty() && b.len() <= 8 * 1024 * 1024);
        let shell = std::fs::read_to_string(root.join("Studio").join(format!("{}.shell", portable_file(cart.platform, &file))))
            .ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty() && s.len() <= 100);
        let offer = Offer { v: 1, from: self.share.name.clone(), platform: cart.platform.dir_name().to_owned(),
            title: cart.title.clone(), stem: cart.stem.clone(), file, code: cart.code.clone(), battery: cart.battery,
            rom_size, shell, drawn_shell: cart.shell.as_ref().map(|s| s.to_value()),
            label: label.as_ref().map_or(0, |l| l.len() as u32), saves };
        Ok(Outgoing { offer, label, saves: bytes, rom: rom.to_path_buf() })
    }

    /// Per frame: wait for carts while on the carousel, follow a send and
    /// a cart coming in.
    pub(super) fn tick_share_link(&mut self) {
        let listening_scene = self.share_in.is_some();
        if self.share_can_listen() || listening_scene {
            let idle = *self.share.idle_since.get_or_insert_with(Instant::now);
            if idle.elapsed() >= LISTEN_AFTER && self.share.listener.is_none()
                && self.share.failed_at.is_none_or(|at| at.elapsed() > Duration::from_secs(15)) {
                match (self.share.ip, share_root()) {
                    (Some(ip), Some(root)) => {
                        match crate::cart_share_net::Listener::start(ip, root.join("Cache").join("share-in")) {
                            Ok(listener) => self.share.listener = Some(listener),
                            Err(error) => {
                                crate::log_warn(&format!("cart share: not listening: {error}"));
                                self.share.ip = None;
                                self.share.failed_at = Some(Instant::now());
                            }
                        }
                    }
                    _ => self.ask_share_wifi(),
                }
            }
        } else {
            self.share.idle_since = None;
            self.share.listener = None;
        }
        let busy = self.share.listener.is_some() || self.share.sending.is_some() || self.share.send_cart.is_some()
            || self.share.idle_since.is_some_and(|at| at.elapsed() >= LISTEN_AFTER);
        if !busy && SHARE_NEEDS_MULTICAST.swap(false, Ordering::AcqRel) {
            // Android lets the lock go: the address may change by next time.
            self.share.ip = None;
        }
        // A send that never got its file or network ends, never stays up.
        if self.share.send_cart.is_some() && self.share.send_asked.is_some_and(|at| at.elapsed() > Duration::from_secs(10)) {
            self.share.send_cart = None;
            self.share.rom_ready = None;
            self.share_out_done();
            set_message(if self.share.ip.is_none() { "Connect both handhelds to the same Wi-Fi.".into() }
                else { "Couldn't read this game's file.".into() });
        }
        // Waiting for carts: the address checked now and then.
        if self.share.listener.is_some() && self.share.ip_checked.is_none_or(|at| at.elapsed() > Duration::from_secs(30)) {
            self.share.ip_checked = Some(Instant::now());
            ui(UI_SHARE_WIFI);
        }
        self.poll_share_in();
        self.poll_share_out();
        self.keep_received_selected();
    }

    /// The library read again with the game received in it: that game in
    /// the middle, not the one beside it.
    fn keep_received_selected(&mut self) {
        let Some((rack, file, at)) = self.share.keep_selected.clone() else { return };
        if at.elapsed() > Duration::from_secs(30) { self.share.keep_selected = None; return; }
        let Some(shelf) = self.shelves.get_mut(rack) else { return };
        let found = shelf.carts.iter().position(|c| {
            let uri = c.rom.to_string_lossy();
            !uri.starts_with("share://") && crate::library::file_name_of(&uri).to_lowercase() == file
        });
        if let Some(i) = found {
            if shelf.index != i { shelf.select(i); }
            self.share.keep_selected = None;
        }
    }

    fn poll_share_out(&mut self) {
        use crate::cart_share_net::OutEvent;
        let Some(sending) = self.share.sending.as_ref() else { return };
        let mut end: Option<Option<String>> = None;
        while let Ok(event) = sending.events.try_recv() {
            match event {
                OutEvent::Offered => {}
                OutEvent::Accepted => if let Some(out) = self.share_out.as_mut() { out.accepted.get_or_insert_with(Instant::now); },
                OutEvent::Progress(p) => if let Some(out) = self.share_out.as_mut() { out.progress = p },
                OutEvent::Done => end = Some(None),
                OutEvent::Declined => end = Some(Some("Not accepted.".into())),
                OutEvent::Failed(error) => {
                    crate::log_warn(&format!("cart share: send failed: {error}"));
                    end = Some(Some(if error.contains("no host answered") || error.contains("cancelled") {
                        "No handheld waiting. Open slot. on the other one, on its carousel.".into()
                    } else { "The cart didn't go. Try again.".into() }));
                }
            }
        }
        if let Some(message) = end {
            self.share.sending = None;
            self.share_out_done();
            match message {
                Some(text) => {
                    self.refusal = Some(slot_ui::Refusal::started(self.born.elapsed().as_millis() as u64));
                    set_message(text);
                }
                None => set_message("Cart shared.".into()),
            }
        }
    }

    fn poll_share_in(&mut self) {
        use crate::cart_share_net::InEvent;
        let mut events = Vec::new();
        if let Some(listener) = self.share.listener.as_ref() {
            while let Ok(event) = listener.events.try_recv() { events.push(event); }
        }
        for event in events {
            match event {
                InEvent::Offer(offer, label) => self.share_offered(offer, label),
                InEvent::Progress(p) => if let Some(share) = self.share_in.as_mut() {
                    share.progress = share.progress.max(p * 0.95);
                },
                InEvent::Done { dir, rom } => self.share_arrived(&dir, rom),
                InEvent::Failed(error) => {
                    crate::log_warn(&format!("cart share: receive failed: {error}"));
                    self.share.offer = None;
                    if self.share_in.is_some() {
                        self.decline_share_in();
                        set_message(if error.contains("cancelled") { "Cancelled by the other handheld.".into() }
                            else { "The cart didn't arrive.".into() });
                    }
                }
            }
        }
    }

    fn share_offered(&mut self, offer: crate::cart_share_net::Offer, label: Option<Vec<u8>>) {
        let Some(platform) = Platform::parse(&offer.platform) else { return };
        if self.share_in.is_some() || !self.share_can_listen() {
            if let Some(l) = self.share.listener.as_ref() {
                let _ = l.decide.send(crate::cart_share_net::Decision { accept: false, want_rom: false });
            }
            return;
        }
        // The label shows on the cart coming down.
        let label_path = label.as_ref().and_then(|bytes| {
            let path = share_root()?.join("Cache").join("share-label.png");
            std::fs::create_dir_all(path.parent()?).ok()?;
            std::fs::write(&path, bytes).ok()?;
            Some(path)
        });
        let cart = slot_store::Cart { platform, stem: offer.stem.clone(), title: offer.title.clone(),
            code: offer.code.clone(), rom: PathBuf::from(format!("share://{}", offer.file)), label: label_path,
            shell: offer.drawn_shell.as_deref().or(offer.shell.as_deref()).and_then(slot_store::ShellChoice::parse),
            battery: offer.battery };
        let from = offer.from.clone();
        self.share.offer = Some(offer);
        self.share.label_bytes = label;
        self.start_share_in(cart, from);
    }

    /// A or B, or no answer: the other handheld is told.
    fn answer_share(&mut self, accept: bool) {
        let want_rom = self.share_in.as_ref().is_some_and(|s| s.existing.is_none());
        if let Some(l) = self.share.listener.as_ref() {
            let _ = l.decide.send(crate::cart_share_net::Decision { accept, want_rom });
        }
        if !accept { self.share.offer = None; }
    }

    /// All of it came: the saves wait for the game's first launch, the
    /// label and shell go to the game (unless it has its own), the game
    /// goes to the ROM folder.
    fn share_arrived(&mut self, dir: &Path, rom: Option<PathBuf>) {
        let (Some(offer), Some(root)) = (self.share.offer.take(), share_root()) else { return };
        let Some(platform) = Platform::parse(&offer.platform) else { return };
        let existing = self.share_in.as_ref().and_then(|s| s.existing.clone());
        let (stem, file) = match &existing {
            Some((rack, rom)) => {
                let stem = self.shelves.get(*rack).and_then(|s| s.carts.iter().find(|c| &c.rom == rom))
                    .map_or(offer.stem.clone(), |c| c.stem.clone());
                (stem, crate::library::file_name_of(&rom.to_string_lossy()))
            }
            None => (offer.stem.clone(), offer.file.clone()),
        };
        // The saves.
        let saves = dir.join("saves");
        let has_saves = std::fs::read_dir(&saves).into_iter().flatten().flatten()
            .any(|core| std::fs::read_dir(core.path()).into_iter().flatten().next().is_some());
        if has_saves {
            let pending = pending_dir(&root, platform, &stem);
            if pending.exists() {
                let earlier = backup_dir(&root, platform, &stem, "earlier share");
                if let Some(parent) = earlier.parent() { let _ = std::fs::create_dir_all(parent); }
                let _ = std::fs::rename(&pending, earlier);
            }
            let moved = std::fs::create_dir_all(&pending)
                .and_then(|_| std::fs::rename(&saves, pending.join("saves")));
            if let Err(error) = moved { crate::log_warn(&format!("cart share: save not kept: {error}")); }
            let meta = serde_json::json!({ "from": offer.from, "stem": offer.stem });
            let _ = std::fs::write(pending.join("from.json"), meta.to_string());
        }
        // The label, the shell.
        let key = portable_file(platform, &file);
        if let Some(bytes) = self.share.label_bytes.take() {
            let own = root.join("Labels").join(format!("{key}.png"));
            let target = if own.is_file() { root.join("Shared").join("Labels").join(format!("{key}.png")) } else { own.clone() };
            if let Some(parent) = target.parent() { let _ = std::fs::create_dir_all(parent); }
            if std::fs::write(&target, bytes).is_ok() && target == own {
                if let Some((_, rom)) = &existing {
                    self.handle(Input::ReloadCartLabel { uri: rom.to_string_lossy().into_owned() });
                }
            }
        }
        if let Some(shell) = offer.shell.as_ref() {
            let path = root.join("Studio").join(format!("{key}.shell"));
            if !path.exists() {
                let _ = std::fs::create_dir_all(root.join("Studio"));
                let _ = std::fs::write(path, shell);
            }
        }
        // The game.
        match rom {
            Some(path) if existing.is_none() => {
                *SHARE_IMPORT.lock().unwrap_or_else(|e| e.into_inner()) =
                    format!("{}\n{}", path.to_string_lossy(), platform.dir_name());
                self.share.importing = true;
                self.share.keep_selected = Some((self.active, file.to_lowercase(), Instant::now()));
                ui(UI_SHARE_IMPORT);
            }
            _ => if let Some(share) = self.share_in.as_mut() { share.progress = 1.0 },
        }
    }

    /// Android put the game in the ROM folder (empty: it couldn't).
    pub(super) fn share_imported(&mut self, uri: &str) {
        if !std::mem::take(&mut self.share.importing) { return; }
        if uri.is_empty() {
            self.decline_share_in();
            set_message("Couldn't save the game. Choose the ROM folder again in Library.".into());
        } else if let Some(share) = self.share_in.as_mut() {
            share.progress = 1.0;
        }
    }

    /// Android going to sleep: no waiting, no sending; a cart on its way
    /// is let go (the other handheld sees it fail).
    pub(super) fn stop_cart_share(&mut self) {
        self.share.listener = None;
        self.share.sending = None;
        self.share.send_cart = None;
        self.share.offer = None;
        self.share.importing = false;
        self.share.idle_since = None;
        self.share.ip = None;
        self.share_out = None;
        self.share_in = None;
        SHARE_NEEDS_MULTICAST.store(false, Ordering::Release);
    }

    /// A received save waiting for this cart's first launch.
    pub(super) fn share_choice_needed(&self) -> bool {
        let Some(root) = share_root() else { return false };
        let shelf = &self.shelves[self.active];
        shelf.carts.get(shelf.index).is_some_and(|cart|
            pending_dir(&root, cart.platform, &cart.stem).join("saves").is_dir())
    }

    /// Before that launch: keep this handheld's save, take the one that
    /// came, or start fresh.
    pub(super) fn ask_share_choice(&mut self) {
        let Some(root) = share_root() else { return };
        let shelf = &self.shelves[self.active];
        let Some(cart) = shelf.carts.get(shelf.index).cloned() else { return };
        let pending = pending_dir(&root, cart.platform, &cart.stem);
        let from = std::fs::read(pending.join("from.json")).ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v["from"].as_str().map(str::to_owned)).unwrap_or_else(|| "another handheld".into());
        let local = local_saves(&root, &cart.stem).iter().any(|(_, p)| p.extension().is_some_and(|e| e == "srm"));
        *SHARE_CHOICE_TEXT.lock().unwrap_or_else(|e| e.into_inner()) =
            format!("{}\n{}\n{}", from, if local { 1 } else { 0 }, cart.navigation_title());
        self.share.choice = Some(ShareChoice { pending, platform: cart.platform, stem: cart.stem.clone() });
        ui(UI_SHARE_CHOICE);
    }

    /// The answer: 1 keep mine, 2 the one that came, 3 fresh, 0 not now.
    pub(super) fn share_choice(&mut self, choice: i32) {
        let Some(job) = self.share.choice.take() else { return };
        if choice == 0 { return; }
        let Some(root) = share_root() else { return };
        let sender_stem = std::fs::read(job.pending.join("from.json")).ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v["stem"].as_str().map(str::to_owned)).unwrap_or_else(|| job.stem.clone());
        if choice == 2 || choice == 3 {
            // This handheld's own save is set aside, never deleted.
            let aside = backup_dir(&root, job.platform, &job.stem, "own save");
            for (core, file) in local_saves(&root, &job.stem) {
                if let Err(error) = move_into(&file, &aside.join(core)) {
                    crate::log_warn(&format!("cart share: own save not set aside: {error}"));
                    set_message("Couldn't set your save aside. Nothing changed.".into());
                    return;
                }
            }
            // And its save state does not come back over the new start.
            NEXT_RESUME_MODE.store(0, Ordering::Release);
        }
        if choice == 2 {
            for core in std::fs::read_dir(job.pending.join("saves")).into_iter().flatten().flatten() {
                let target = root.join("Saves").join(core.file_name());
                let _ = std::fs::create_dir_all(&target);
                for file in std::fs::read_dir(core.path()).into_iter().flatten().flatten() {
                    let name = file.file_name().to_string_lossy().into_owned();
                    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
                    if !matches!(ext, "srm" | "rtc") || !name.starts_with(&sender_stem) { continue; }
                    if let Err(error) = std::fs::copy(file.path(), target.join(format!("{}.{ext}", job.stem))) {
                        crate::log_warn(&format!("cart share: save not taken: {error}"));
                    }
                }
            }
        }
        let what = match choice { 2 => "taken", 3 => "not taken (fresh)", _ => "not taken (kept own)" };
        let kept = backup_dir(&root, job.platform, &job.stem, &format!("received {what}"));
        let moved = kept.parent().map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::rename(&job.pending, &kept));
        if let Err(error) = moved {
            // Asked once: whatever happened, the question does not come back.
            crate::log_warn(&format!("cart share: received save not set aside: {error}"));
            let _ = std::fs::remove_dir_all(&job.pending);
        }
        // Then the game starts, as A asked.
        self.handle(Input::Key(96, true));
    }
}
