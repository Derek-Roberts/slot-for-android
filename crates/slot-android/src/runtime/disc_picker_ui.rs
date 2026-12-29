//! PlayStation 1 Disc-Flip & Cyan Laser-Burn core picker on `Engine`.
//!
//! Keeps all non-PSX cartridge core pickers (`core_picker_ui.rs`) untouched while
//! handling PSX disc textures, incremental `update_texture_region` laser-burn
//! patch uploads, input/touch controls, and `Draw` command emission.

use super::*;
use slot_ui::disc_burn::{
    self, BurnReveal, ConfirmAction, DiscPicker, Phase, SparkPool, BURN_STEPS, DISC_SIZE,
    MAX_SPIN_VEL,
};

const WHOLE_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

#[derive(Default)]
pub(super) struct DiscPickerTextures {
    underside_base: Option<slot_gfx::TexId>,
    underside_key: Option<(String, String)>,
    tex_size: u32,
    core_glow: Option<[slot_gfx::TexId; 2]>,
    burn: Option<slot_gfx::TexId>,
    spin_sheen: Option<slot_gfx::TexId>,
    radial_glow: Option<slot_gfx::TexId>,
    beam_strip: Option<slot_gfx::TexId>,
    diffraction_star: Option<slot_gfx::TexId>,
}

pub(super) struct DiscPickerState {
    pub(super) picker: DiscPicker,
    reveal: Option<BurnReveal>,
    reveal_rx: Option<std::sync::mpsc::Receiver<BurnReveal>>,
    shown_step: Option<usize>,
    sparks: SparkPool,
    burn_strokes: [disc_burn::LabelStrokes; 2],
}

/// Horizontal screen span covered by the PSX disc picker.
pub(super) fn disc_picker_span(shelf: &Shelf, openness: f32) -> [f32; 2] {
    let (rest, scale) = shelf.selected_at();
    let body = slot_ui::Body::Home(slot_ui::HomeMould::Psx);
    let cart = slot_ui::shelf_cart_body(body, rest, scale);
    disc_burn::disc_picker_span(cart, openness, out_w() as f32)
}

impl Engine {
    /// True when either the standard cartridge picker or the PSX disc picker is open.
    pub(super) fn any_picker_open(&self) -> bool {
        self.picker.is_some() || self.disc_picker.is_some()
    }

    /// Open the PlayStation 1 Disc-Flip & Cyan Laser-Burn core picker.
    pub(super) fn open_disc_picker(&mut self) {
        let Some(selected) = self.shelves[self.active]
            .carts
            .get(self.shelves[self.active].index)
            .cloned()
        else {
            return;
        };
        let uri = selected.rom.to_string_lossy().into_owned();
        let title = slot_ui::label_text(&selected);

        self.ensure_disc_picker_textures(&uri, &title);

        let current_core = PATHS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(storage, _)| core_selection::selected_for(storage, &uri, Platform::Psx))
            .unwrap_or_else(|| Core::default_for(Platform::Psx));
        let imposed = core_selection::imposed(&uri, Platform::Psx);
        let current_core = imposed.unwrap_or(current_core);
        let current_core = if slot_ui::is_test_cart(&selected) {
            slot_ui::board_cores(&selected)[0]
        } else {
            current_core
        };

        self.picker = None;
        self.picker_auto_seat = None;
        self.disc_picker = Some(DiscPickerState {
            picker: DiscPicker::open(current_core, imposed),
            reveal: None,
            reveal_rx: None,
            shown_step: None,
            sparks: SparkPool::default(),
            burn_strokes: [
                disc_burn::build_core_strokes(0),
                disc_burn::build_core_strokes(1),
            ],
        });
        self.overlay = ShelfOverlay::Core;
    }

    fn ensure_disc_picker_textures(&mut self, uri: &str, title: &str) {
        let tex_size = disc_burn::disc_tex_size();
        let size_changed = self.disc_textures.tex_size != tex_size;
        self.disc_textures.tex_size = tex_size;

        if self.disc_textures.core_glow.is_none() || size_changed {
            let glow0 = disc_burn::render_core_track_glowing(0, tex_size);
            let glow1 = disc_burn::render_core_track_glowing(1, tex_size);
            match self.disc_textures.core_glow {
                Some([t0, t1]) => {
                    self.gpu.update_texture(t0, tex_size, tex_size, &glow0.rgba);
                    self.gpu.update_texture(t1, tex_size, tex_size, &glow1.rgba);
                    self.gpu.pack_static_recovery(t0);
                    self.gpu.pack_static_recovery(t1);
                }
                None => {
                    let t0 = self.gpu.create_texture(tex_size, tex_size, &glow0.rgba);
                    let t1 = self.gpu.create_texture(tex_size, tex_size, &glow1.rgba);
                    self.gpu.pack_static_recovery(t0);
                    self.gpu.pack_static_recovery(t1);
                    self.disc_textures.core_glow = Some([t0, t1]);
                }
            }
        }

        if self.disc_textures.spin_sheen.is_none() || size_changed {
            let sheen = disc_burn::spin_sheen_face(tex_size);
            let tex = match self.disc_textures.spin_sheen {
                Some(t) => {
                    self.gpu.update_texture(t, tex_size, tex_size, &sheen.rgba);
                    t
                }
                None => {
                    let t = self.gpu.create_texture(tex_size, tex_size, &sheen.rgba);
                    self.disc_textures.spin_sheen = Some(t);
                    t
                }
            };
            self.gpu.pack_static_recovery(tex);
        }

        if self.disc_textures.radial_glow.is_none() {
            let glow = disc_burn::radial_glow_face(64);
            let t = self.gpu.create_texture(64, 64, &glow.rgba);
            self.gpu.pack_static_recovery(t);
            self.disc_textures.radial_glow = Some(t);
        }
        if self.disc_textures.beam_strip.is_none() {
            let beam = disc_burn::beam_strip_face(64, 32);
            let t = self.gpu.create_texture(64, 32, &beam.rgba);
            self.gpu.pack_static_recovery(t);
            self.disc_textures.beam_strip = Some(t);
        }
        if self.disc_textures.diffraction_star.is_none() {
            let star = disc_burn::diffraction_star_face(64);
            let t = self.gpu.create_texture(64, 64, &star.rgba);
            self.gpu.pack_static_recovery(t);
            self.disc_textures.diffraction_star = Some(t);
        }

        let key = (uri.to_string(), title.to_string());
        if self.disc_textures.underside_base.is_none()
            || size_changed
            || self.disc_textures.underside_key.as_ref() != Some(&key)
        {
            let base = disc_burn::render_underside_base(title, tex_size);
            let tex = match self.disc_textures.underside_base {
                Some(t) => {
                    self.gpu.update_texture(t, tex_size, tex_size, &base.rgba);
                    t
                }
                None => {
                    let t = self.gpu.create_texture(tex_size, tex_size, &base.rgba);
                    self.disc_textures.underside_base = Some(t);
                    t
                }
            };
            self.gpu.pack_static_recovery(tex);
            self.disc_textures.underside_key = Some(key);
        }
    }

    fn show_disc_picker_refusal(picker: &DiscPicker) {
        if let Some(only) = picker.only_core {
            set_message(crate::core_picker::refusal_message(disc_burn::core_of(
                only,
            )));
        }
    }

    /// Handle gamepad/keyboard press while the PSX disc picker is open.
    pub(super) fn disc_picker_key(&mut self, code: i32) {
        let Some(state) = self.disc_picker.as_mut() else {
            return;
        };
        match code {
            21 | 22 => {
                if !state.picker.toggle_core() {
                    Self::show_disc_picker_refusal(&state.picker);
                }
            }
            19 => {
                if !state.picker.select_core(0) {
                    Self::show_disc_picker_refusal(&state.picker);
                }
            }
            20 => {
                if !state.picker.select_core(1) {
                    Self::show_disc_picker_refusal(&state.picker);
                }
            }
            96 => self.confirm_disc_picker(),
            97 | 109 => {
                state.picker.cancel();
                state.sparks.clear();
            }
            _ => {}
        }
    }

    /// Confirm (`A`) on the PSX disc picker: close smoothly if already active,
    /// or validate + save the new core and launch the 2x-speed cyan laser burn.
    pub(super) fn confirm_disc_picker(&mut self) {
        let action = match self.disc_picker.as_mut() {
            Some(state) => state.picker.confirm(),
            None => return,
        };
        let core = match action {
            ConfirmAction::KeepActive | ConfirmAction::Ignored => return,
            ConfirmAction::SaveAndBurn(core) => core,
        };
        let Some(cart) = self.shelves[self.active]
            .carts
            .get(self.shelves[self.active].index)
        else {
            return;
        };
        if slot_ui::is_test_cart(cart) {
            set_message("PlayStation preview discs can't switch cores.".into());
            return;
        }
        let uri = cart.rom.to_string_lossy().into_owned();
        let platform = cart.platform;
        if !self.save_picked_core(core, &uri, platform) {
            return;
        }

        // Clear the burn texture and build incremental patches off the GL thread
        // during the 190 ms BurnSpinUp phase to avoid a frame hitch on confirm.
        let tex_size = self.disc_textures.tex_size.max(DISC_SIZE);
        let blank = vec![0u8; (tex_size * tex_size * 4) as usize];
        match self.disc_textures.burn {
            Some(tex) => self.gpu.update_texture(tex, tex_size, tex_size, &blank),
            None => {
                self.disc_textures.burn = Some(self.gpu.create_texture(tex_size, tex_size, &blank))
            }
        }
        let core_idx = disc_burn::core_index(core);
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("slot-disc-burn".into())
            .spawn(move || {
                let _ = tx.send(BurnReveal::build(core_idx, tex_size, BURN_STEPS));
            });
        let (reveal, reveal_rx) = match spawned {
            Ok(_) => (None, Some(rx)),
            Err(_) => (
                Some(BurnReveal::build(core_idx, tex_size, BURN_STEPS)),
                None,
            ),
        };
        if let Some(state) = self.disc_picker.as_mut() {
            state.reveal = reveal;
            state.reveal_rx = reveal_rx;
            state.shown_step = None;
            state.sparks.clear();
            state.picker.begin_burn();
        }
    }

    /// Whether the PSX disc picker is settled and ready for touch taps.
    pub(super) fn disc_picker_touchable(&self) -> bool {
        self.disc_picker
            .as_ref()
            .is_some_and(|s| matches!(s.picker.phase, Phase::BackIdle | Phase::Preview))
    }

    /// Handle touch tap on the open PSX disc picker:
    /// - Tap outer track (`SwanStation`) or inner track (`PCSX ReARMed`):
    ///   first tap selects & previews it in glowing cyan; tapping the already
    ///   selected track confirms (burns if switched, or flips back if active).
    /// - Tap outside the disc: cancels and flips smoothly back to the front.
    pub(super) fn disc_picker_tap(&mut self, x: f32, y: f32) {
        let stage = disc_burn::disc_stage_rect(out_w() as f32);
        let hit = disc_burn::hit_test_track(stage, x, y);
        let Some(track) = hit else {
            if let Some(state) = self.disc_picker.as_mut() {
                state.picker.cancel();
                state.sparks.clear();
            }
            return;
        };
        let already_selected = self
            .disc_picker
            .as_ref()
            .is_some_and(|s| s.picker.target_core == track);
        if already_selected {
            self.confirm_disc_picker();
        } else if let Some(state) = self.disc_picker.as_mut() {
            if !state.picker.select_core(track) {
                Self::show_disc_picker_refusal(&state.picker);
            }
        }
    }

    /// Per-frame tick: advance the 2x-speed state machine, upload incremental
    /// burn patches via `update_texture_region`, and update ballistic sparks.
    pub(super) fn tick_disc_picker(&mut self, dt_s: f32) {
        let Some(state) = self.disc_picker.as_mut() else {
            return;
        };
        state.picker.tick(dt_s * 1000.0);

        if state.reveal.is_none() {
            if let Some(rx) = state.reveal_rx.as_ref() {
                match rx.try_recv() {
                    Ok(reveal) => {
                        state.reveal = Some(reveal);
                        state.reveal_rx = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty)
                        if state.picker.phase == Phase::Burning =>
                    {
                        if let Ok(reveal) = rx.recv() {
                            state.reveal = Some(reveal);
                        }
                        state.reveal_rx = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        state.reveal_rx = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
            }
        }

        if state.picker.phase == Phase::Burning {
            if let (Some(reveal), Some(tex)) = (state.reveal.as_ref(), self.disc_textures.burn) {
                let step = reveal.step_for(state.picker.burn_progress);
                if state.shown_step != Some(step) {
                    let from = state.shown_step.map_or(0, |n| n + 1);
                    for patch in reveal.patches.get(from..=step).into_iter().flatten() {
                        if patch.w > 0 && patch.h > 0 {
                            self.gpu.update_texture_region(
                                tex,
                                patch.x,
                                patch.y,
                                patch.w,
                                patch.h,
                                &patch.rgba,
                            );
                        }
                    }
                    state.shown_step = Some(step);
                }
            }
            let stage = disc_burn::disc_stage_rect(out_w() as f32);
            let tip_logical = disc_burn::sample_stroke_tip(
                &state.burn_strokes[state.picker.target_core],
                state.picker.burn_progress,
            );
            let tip_screen = disc_burn::disc_point_to_screen(stage, tip_logical);
            state.sparks.tick(dt_s, Some(tip_screen));
        } else if !state.sparks.sparks.is_empty() {
            state.sparks.tick(dt_s, None);
        }

        if state.picker.phase == Phase::BurnCooldown && state.reveal.is_some() {
            // Release patch buffers once all burn steps have uploaded.
            state.reveal = None;
            state.reveal_rx = None;
        }

        if state.picker.is_done() {
            self.disc_picker = None;
            self.overlay = ShelfOverlay::None;
        }
    }

    /// Emit all GPU `Draw` commands for the PSX disc-flip & cyan laser-burn picker.
    pub(super) fn draw_disc_picker(&self, out: &mut Vec<Draw>) {
        let Some(state) = self.disc_picker.as_ref() else {
            return;
        };
        let shelf = &self.shelves[self.active];
        let (rest, scale) = shelf.selected_at();
        let body = slot_ui::Body::Home(slot_ui::HomeMould::Psx);
        let cart = slot_ui::shelf_cart_body(body, rest, scale);
        let stage = disc_burn::disc_stage_rect(out_w() as f32);
        let openness = state.picker.openness();
        let rect = disc_burn::disc_rect_at(cart, stage, openness);
        let (corners, showing_back) =
            disc_burn::perspective_flip_quad(rect, state.picker.flip_angle);

        // Dynamic cast shadow scaling horizontally with |cos(flip_angle)|.
        if let Some(drop) = shelf.cast_shadow(shelf.index) {
            let sx = 0.25 + 0.75 * state.picker.flip_angle.cos().abs();
            let sw = rect.w * sx;
            let sx_left = rect.x + (rect.w - sw) * 0.5;
            out.push(drop.draw(sx_left, rect.y, sw, rect.h, 1.0 - 0.35 * openness));
        }

        if !showing_back {
            if let Some(front_tex) = shelf.face(shelf.index) {
                out.push(Draw::Quad {
                    corners,
                    tex: front_tex,
                    uv: WHOLE_UV,
                    alpha: 1.0,
                });
            }
        } else {
            // 1. Obsidian-black underside + subtle divider rings + upside-down title + dim matte cores.
            if let Some(base_tex) = self.disc_textures.underside_base {
                out.push(Draw::Quad {
                    corners,
                    tex: base_tex,
                    uv: WHOLE_UV,
                    alpha: 1.0,
                });
            }

            // 2. Optical platter spin sheen (flat back phases only, rotating with spin_angle).
            if state.picker.flip_angle.cos() <= -0.96 {
                if let Some(sheen_tex) = self.disc_textures.spin_sheen {
                    let spin_ratio = (state.picker.spin_vel / MAX_SPIN_VEL).clamp(0.0, 1.0);
                    let sheen_alpha = 0.28 + 0.58 * spin_ratio;
                    out.push(Draw::Turned {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                        tex: sheen_tex,
                        alpha: sheen_alpha,
                        turn: state.picker.spin_angle,
                    });
                }
            }

            // 3. Core glowing cyan track layer (zero highlight rails/brackets!).
            let t_sec = state.picker.elapsed_ms * 0.001;
            match state.picker.phase {
                Phase::FlipToBack
                | Phase::BackIdle
                | Phase::Preview
                | Phase::FlipToFront
                | Phase::Done => {
                    if let Some(glows) = self.disc_textures.core_glow {
                        let pulse = if state.picker.phase == Phase::Preview {
                            0.88 + 0.12 * (t_sec * 5.8).sin()
                        } else {
                            1.0
                        };
                        out.push(Draw::Quad {
                            corners,
                            tex: glows[state.picker.target_core],
                            uv: WHOLE_UV,
                            alpha: pulse,
                        });
                    }
                }
                Phase::BurnSpinUp => {
                    // Gently fade preview glow down to dim matte right before the laser strikes.
                    let fade = (1.0 - state.picker.spinup_progress * 2.2).clamp(0.0, 1.0);
                    if fade > 0.01 {
                        if let Some(glows) = self.disc_textures.core_glow {
                            out.push(Draw::Quad {
                                corners,
                                tex: glows[state.picker.target_core],
                                uv: WHOLE_UV,
                                alpha: fade,
                            });
                        }
                    }
                }
                Phase::Burning => {
                    if let Some(burn_tex) = self.disc_textures.burn {
                        if state.shown_step.is_some() {
                            out.push(Draw::Quad {
                                corners,
                                tex: burn_tex,
                                uv: WHOLE_UV,
                                alpha: 1.0,
                            });
                        }
                    }
                }
                Phase::BurnCooldown => {
                    if let Some(glows) = self.disc_textures.core_glow {
                        let tex = glows[state.picker.active_core];
                        out.push(Draw::Quad {
                            corners,
                            tex,
                            uv: WHOLE_UV,
                            alpha: 1.0,
                        });
                        // Confirmation glow sheen pulse across the newly etched core.
                        let sheen =
                            (state.picker.cooldown_progress * std::f32::consts::PI).sin() * 0.45;
                        if sheen > 0.01 {
                            out.push(Draw::Quad {
                                corners,
                                tex,
                                uv: WHOLE_UV,
                                alpha: sheen,
                            });
                        }
                    }
                }
            }

            // 4. Cyan laser beam firing from the mostly-obscured optical pickup
            // lens inside the open PS1 CD bay (slightly left of center, cropped at bottom edge).
            // STRICTLY HIDDEN until A confirms a core change!
            let presence = state.picker.emitter_presence();
            let power = state.picker.laser_power();
            if presence > 0.01 {
                let lens_xy = disc_burn::tray_laser_origin(out_w() as f32);
                let is_burning = state.picker.phase == Phase::Burning;
                let tip_logical = match state.picker.phase {
                    Phase::BurnSpinUp => disc_burn::sample_stroke_tip(
                        &state.burn_strokes[state.picker.target_core],
                        0.0,
                    ),
                    Phase::Burning => disc_burn::sample_stroke_tip(
                        &state.burn_strokes[state.picker.target_core],
                        state.picker.burn_progress,
                    ),
                    _ => disc_burn::sample_stroke_tip(
                        &state.burn_strokes[state.picker.active_core],
                        1.0,
                    ),
                };
                let tip_xy = disc_burn::disc_point_to_screen(rect, tip_logical);
                let flicker = if is_burning {
                    0.86 + 0.14 * (t_sec * 85.0).sin()
                } else {
                    1.0
                };
                let pwr = power * flicker;

                if pwr > 0.02 {
                    // Subtle cyan bounce light inside the lower rim of the open CD bay.
                    if let Some(glow_tex) = self.disc_textures.radial_glow {
                        let bay_r = if is_burning { 28.0 } else { 16.0 };
                        out.push(Draw::Tex {
                            x: lens_xy[0] - bay_r,
                            y: lens_xy[1] - bay_r,
                            w: bay_r * 2.0,
                            h: bay_r * 2.0,
                            tex: glow_tex,
                            alpha: 0.34 * pwr,
                        });
                    }
                    // Cyan surface bounce light on the obsidian disc around the burn point.
                    if let Some(glow_tex) = self.disc_textures.radial_glow {
                        let bounce_r = if is_burning { 36.0 } else { 18.0 };
                        out.push(Draw::Tex {
                            x: tip_xy[0] - bounce_r,
                            y: tip_xy[1] - bounce_r,
                            w: bounce_r * 2.0,
                            h: bounce_r * 2.0,
                            tex: glow_tex,
                            alpha: 0.46 * pwr,
                        });
                    }
                    // 3-layer PlayStation cyan laser beam (wide bloom + mid cyan + white-hot core).
                    if let Some(beam_tex) = self.disc_textures.beam_strip {
                        let outer_hw = if is_burning { 8.5 } else { 4.2 };
                        out.push(Draw::Quad {
                            corners: disc_burn::oriented_beam_quad(lens_xy, tip_xy, outer_hw),
                            tex: beam_tex,
                            uv: WHOLE_UV,
                            alpha: 0.96 * pwr,
                        });
                    }
                    // Glowing plasma burn spark at the laser impact point.
                    if let Some(glow_tex) = self.disc_textures.radial_glow {
                        let flare_r = if is_burning {
                            21.0 + 6.5 * (t_sec * 62.0).sin()
                        } else {
                            10.0
                        };
                        out.push(Draw::Tex {
                            x: tip_xy[0] - flare_r,
                            y: tip_xy[1] - flare_r,
                            w: flare_r * 2.0,
                            h: flare_r * 2.0,
                            tex: glow_tex,
                            alpha: 0.96 * pwr,
                        });
                    }
                    // 4-point white-cyan diffraction star during active burn.
                    if is_burning {
                        if let Some(star_tex) = self.disc_textures.diffraction_star {
                            let arm = 22.0 + 6.0 * (t_sec * 70.0).sin();
                            out.push(Draw::Tex {
                                x: tip_xy[0] - arm,
                                y: tip_xy[1] - arm,
                                w: arm * 2.0,
                                h: arm * 2.0,
                                tex: star_tex,
                                alpha: 0.96 * pwr,
                            });
                        }
                    }
                }

                // Tight powering-up cyan lens glow peeking at the bottom edge.
                if let Some(glow_tex) = self.disc_textures.radial_glow {
                    let lr = 7.5;
                    out.push(Draw::Tex {
                        x: lens_xy[0] - lr,
                        y: lens_xy[1] - lr,
                        w: lr * 2.0,
                        h: lr * 2.0,
                        tex: glow_tex,
                        alpha: (0.28 + 0.62 * power) * presence,
                    });
                }
            }

            // 5. Ballistic micro-sparks flying from the burn tip.
            if !state.sparks.sparks.is_empty() {
                if let Some(glow_tex) = self.disc_textures.radial_glow {
                    for sp in &state.sparks.sparks {
                        let t = (sp.life / sp.max_life).clamp(0.0, 1.0);
                        let r = sp.size * (0.4 + 0.6 * t);
                        out.push(Draw::Tex {
                            x: sp.x - r,
                            y: sp.y - r,
                            w: r * 2.0,
                            h: r * 2.0,
                            tex: glow_tex,
                            alpha: (t * 1.15).min(1.0),
                        });
                    }
                }
            }
        }

        // 6. Standard Slot keycap legends (B Cancel, Swap, A Choose) at y = 386.
        let legends = if self.shelf_ink().is_some() {
            self.core_legend_dark
        } else {
            self.core_legend_faces
        };
        let widths = legends.map(|(_, w)| w.saturating_sub(HINT_EDGE));
        let positions = crate::core_legend::positions(widths);
        let fixed = state.picker.fixed();
        let burning_dim = if state.picker.is_burning_sequence() {
            0.35
        } else {
            1.0
        };
        let toast_alpha = self.shelf_toast.as_ref().map_or(1.0, |(_, long, at)| {
            slot_ui::shelf_feedback_mix(
                at.elapsed().as_millis() as u64,
                if *long { 3500 } else { 2000 },
            )
            .0
        });
        let base_alpha = slot_ui::ease(openness) * toast_alpha * burning_dim;
        for (at, ((tex, w), (x, scale))) in legends.into_iter().zip(positions).enumerate() {
            let dim = if fixed && at == 1 { 0.35 } else { 1.0 };
            let height = HINT_H as f32 * scale;
            out.push(Draw::Tex {
                x: x.round(),
                y: 386.0 + (HINT_H as f32 - height) / 2.0,
                w: w as f32 * scale,
                h: height,
                tex,
                alpha: base_alpha * dim,
            });
        }
    }
}
