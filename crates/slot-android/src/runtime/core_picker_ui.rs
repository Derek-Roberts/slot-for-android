//! The core picker: the board with its chips that opens when a cart is held.
use super::*;

impl Engine {
    /// Select's core picker for the selected cart (also a finger pushing
    /// the middle cart up, touch.rs).
    pub(super) fn open_core_picker(&mut self) {
        let Some(selected) = self.shelves[self.active].carts.get(self.shelves[self.active].index) else { return };
        if !slot_ui::cart_opens(selected) {
            // One core only: the cart shakes, as on an empty shelf
            // (Siham 2026-11-22).
            self.refusal = Some(slot_ui::Refusal::started(self.born.elapsed().as_millis() as u64));
            return;
        }
        if selected.platform == Platform::Psx {
            self.open_disc_picker();
            return;
        }
        // PokeDaisy's chip on the board of a Pokemon game it plays, when
        // this slot. carries its core.
        let uri = selected.rom.to_string_lossy().into_owned();
        let carried = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            .is_some_and(|(_, library)| library.join(format!("lib{}_libretro.so", Core::PokeDaisy.as_str())).is_file());
        let three = (carried && core_selection::pokedaisy_plays(&uri, selected.platform))
            .then(|| slot_ui::three_chips(selected)).flatten();
        let picker_at = Instant::now();
        // PC Engine's board is prepared during an idle carousel frame.
        // Match the complete cart, including its material, title and battery.
        let warm = selected.platform == Platform::Pce && three.is_none()
            && self.picker_pce_ready.as_ref().is_some_and(|(cart,_)| cart == selected);
        let cold;
        let face = if warm {
            &self.picker_pce_ready.as_ref().expect("checked above").1
        } else {
            cold = if three.is_some() { slot_ui::board_face_three(selected) } else { board_face(selected) };
            &cold
        };
        if three.as_ref().is_some_and(|t| t.socket.is_none()) && self.pak_three_textures.is_none() {
            let gpu = &mut self.gpu;
            self.pak_three_textures = Some([Some(Core::PokeDaisy), Some(Core::Mgba), Some(Core::Gambatte), None]
                .map(|core| gpu.create_face(&slot_ui::three_pak_chip_face(core))));
        }
        if let Some(texture) = self.board_texture {
            self.gpu.update_face(texture, face);
        } else {
            self.board_texture = Some(self.gpu.create_face(face));
        }
        // Only one cached lifted-lid shadow per mould; no work per frame.
        // Generate it on opening, not while the animation is already moving.
        if self.settings.cart_shadow != 0 && slot_ui::is_clear(selected) {
            let shape = slot_ui::body_of(selected);
            if !self.picker_clear_shadows.contains_key(&shape) {
                let shadow = slot_ui::cartridge_shadow::protected_lid_drop(shape).upload(&mut self.gpu);
                self.picker_clear_shadows.insert(shape, shadow);
            }
        }
        let lid = slot_ui::lid_face(selected);
        self.picker_lid.1 = lid.is_some();
        if let Some(lid) = lid {
            match self.picker_lid.0 {
                Some(texture) => self.gpu.update_face(texture, &lid),
                None => self.picker_lid.0 = Some(self.gpu.create_face(&lid)),
            }
        }
        let now = self.born.elapsed().as_millis() as u64;
        let current_core = PATHS.lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(storage, _)| core_selection::selected_for(
                storage, &selected.rom.to_string_lossy(), selected.platform))
            .unwrap_or_else(|| Core::default_for(selected.platform));
        // The file's own core, whatever the saved choice (Siham 2026-11-27).
        let current_core = core_selection::imposed(&uri, selected.platform).unwrap_or(current_core);
        let [primary, alternate] = slot_ui::board_cores(selected);
        // A 3.0 test cart keeps no core: its first chip is seated.
        let current_core = if slot_ui::is_test_cart(selected) { primary } else { current_core };
        let mut picker = match three {
            Some(three) => CorePicker::open_three(current_core, three.cores, now),
            None => CorePicker::open_between(current_core, primary, alternate, now),
        };
        if core_selection::is_splore(&selected.rom.to_string_lossy()) {
            picker = picker.only(Core::Pico8);
        }
        // A Neo Geo .zip or .neo, a SuperGrafx game: the file's core only,
        // the other chip greyed, no swap (Siham 2026-11-27).
        if let Some(core) = core_selection::imposed(&uri, selected.platform) {
            picker = picker.only(core);
        }
        self.picker_three = three;
        // The chips drawn to this mould's footprints, not stretched from
        // the system's standard mould's (Siham 2026-11-28).
        self.picker_mould_cores = None;
        if let (slot_ui::Body::Home(mould), None) = (slot_ui::body_of(selected), three) {
            let key = (mould,[primary,alternate]);
            if self.picker_mould_cache != Some(key) {
                let faces = [Some(primary), Some(alternate), None]
                    .map(|core| slot_ui::home_mould_chip_face(mould, core));
                match self.picker_mould_chips {
                    Some(textures) => for (texture, face) in textures.into_iter().zip(&faces) {
                        self.gpu.update_face(texture, face);
                    },
                    None => {
                        let gpu = &mut self.gpu;
                        self.picker_mould_chips = Some([0, 1, 2].map(|i| gpu.create_face(&faces[i])));
                    }
                }
                self.picker_mould_cache = Some(key);
            }
            self.picker_mould_cores = Some([primary, alternate]);
        }
        if selected.platform == Platform::Pce {
            crate::log_info(&format!("PC Engine picker preparation: {} ms, warm board: {warm}",picker_at.elapsed().as_millis()));
        }
        // Begin the animation only after its textures are ready.
        let now = self.born.elapsed().as_millis() as u64;
        if self.picker_lid_ready() { picker.start(now); }
        self.picker = Some(picker);
        self.picker_auto_seat = None;
        self.overlay = ShelfOverlay::Core;
    }

    /// Validate that `core` is installed, persist it for `uri`, and refresh the
    /// cached emulation profile. Returns true when saved (or no storage root).
    pub(super) fn save_picked_core(&mut self, core: Core, uri: &str, platform: Platform) -> bool {
        let paths = PATHS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some((storage, library)) = paths else {
            return true;
        };
        let core_file = library.join(format!("lib{}_libretro.so", core.as_str()));
        if !core_file.is_file() {
            set_message(format!("{} isn't installed.", core.text()));
            return false;
        }
        if core == Core::Pico8 && !crate::pico8::installed(&storage) {
            set_message(crate::pico8::MISSING.to_string());
            return false;
        }
        match core_selection::choose(&storage, uri, platform, core) {
            Ok(()) => {
                // A core swap must invalidate the previous core's cached
                // profile immediately, even when Y was opened before choosing.
                self.game_emulation = EmulationProfile::load(&storage, uri, core);
                true
            }
            Err(err) => {
                set_error_message("Couldn't save the selected core.", &err);
                false
            }
        }
    }

    /// A on the core picker: the chip's core becomes the cart's.
    pub(super) fn seat_core_picker(&mut self) {
        let now = self.born.elapsed().as_millis() as u64;
        let Some(core) = self.picker.map(|picker| picker.seat()) else { return };
        let cart = &self.shelves[self.active].carts[self.shelves[self.active].index];
        if slot_ui::is_test_cart(cart) {
            set_message(format!("{} comes with slot. 3.0.", core.text()));
            return;
        }
        let uri = cart.rom.to_string_lossy().into_owned();
        let platform = cart.platform;
        if self.save_picked_core(core, &uri, platform) {
            if let Some(picker) = self.picker.as_mut() { picker.press(Press::Keep, now); }
        }
    }

    /// Whether the selected cart's lid can lift: not clear, or its clear
    /// layers are uploaded.
    pub(super) fn picker_lid_ready(&self) -> bool {
        let shelf = &self.shelves[self.active];
        !shelf.carts.get(shelf.index).is_some_and(slot_ui::is_clear) || self.clear_layers().1.is_some()
    }

    /// A core picker held for a clear cart's lid opens once the lid is
    /// ready, or after PICKER_LID_WAIT_MS at worst (Siham 2026-11-09).
    pub(super) fn start_waiting_picker(&mut self) {
        let now = self.born.elapsed().as_millis() as u64;
        let ready = self.picker_lid_ready();
        if let Some(picker) = self.picker.as_mut() {
            if picker.waiting() && (ready || picker.waited(now) >= PICKER_LID_WAIT_MS) {
                picker.start(now);
            }
        }
    }

    /// Warm a single selected PCE board away from the render thread.
    /// No queue of abandoned boards when the user scrolls.
    pub(super) fn warm_pce_picker(&mut self) {
        use std::sync::mpsc::TryRecvError;
        if let Some(rx) = &self.picker_pce_rx {
            match rx.try_recv() {
                Ok(result) => { self.picker_pce_ready = Some(result); self.picker_pce_rx = None; }
                Err(TryRecvError::Disconnected) => self.picker_pce_rx = None,
                Err(TryRecvError::Empty) => return,
            }
        }
        let shelf = &self.shelves[self.active];
        let Some(cart) = shelf.carts.get(shelf.index).filter(|c| c.platform == Platform::Pce) else { return };
        if self.picker_pce_ready.as_ref().is_some_and(|(ready,_)| ready == cart) { return; }
        let cart = cart.clone();
        let density = slot_ui::density::scale();
        let (tx,rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new().name("slot-pce-board".into()).spawn(move || {
            let face = slot_ui::density::with_scale(density,|| slot_ui::board_face(&cart));
            let _ = tx.send((cart,face));
        }).is_ok() { self.picker_pce_rx = Some(rx); }
    }

    /// Slot's original board/lid/socket/chip geometry and timelines.
    /// The picker state machine is the unmodified upstream core_picker.rs.
    pub(super) fn draw_original_core_picker(&self, out: &mut Vec<Draw>) {
        let Some(picker) = self.picker else { return };
        let now = self.born.elapsed().as_millis() as u64;
        let progress = picker.openness(now);
        let lift = lift_of(progress);
        let shelf = &self.shelves[self.active];
        let (rest, scale) = shelf.selected_at();
        let platform = shelf.carts.get(shelf.index).map_or(Platform::Gba, |c| c.platform);
        let shape = shelf.carts.get(shelf.index).map_or(slot_ui::Body::Gba, slot_ui::body_of);
        let cart = slot_ui::shelf_cart_body(shape, rest, scale);
        let layout = slot_ui::board_layout_body(shape);
        let board = board_toward(cart, layout.rest, progress);
        let zoom = layout.zoom(board);
        // Interface > Cart Shadow: the model keeps its shadow while it is
        // opened, half as strong once it is, and the lid casts its own.
        let drop = shelf.cast_shadow(shelf.index);
        if let Some(drop) = drop {
            out.push(drop.draw(board.x, board.y, board.w, board.h, 1.0 - 0.5 * lift));
        }

        if let Some(tex) = self.board_texture {
            out.push(Draw::Tex {
                x: board.x, y: board.y, w: board.w, h: board.h,
                tex, alpha: 1.0,
            });
        }
        // Where the sockets sit: the two of the board, or a Pokemon game's
        // three (PokeDaisy's where the title chip was).
        let sockets: Vec<(Core, f32, f32)> = match self.picker_three {
            Some(three) => three.socket.map_or_else(Vec::new, |at| three.cores.into_iter()
                .zip(at).map(|(core, (u, v))| (core, u, v)).collect()),
            None if layout.sockets => [picker.left(), picker.right()].into_iter().enumerate()
                .map(|(i, core)| (core, layout.socket_u[i], layout.socket_v)).collect(),
            None => Vec::new(),
        };
        for (core, su, sv) in sockets {
            let tex = self.socket_textures[core.index()];
            let (x, y) = layout.at(board, su, sv);
            out.push(Draw::Tex {
                x: x.round(), y: y.round(),
                w: SOCKET_W as f32 * zoom, h: SOCKET_H as f32 * zoom,
                tex, alpha: 1.0,
            });
        }

        let chip = picker.chip(now);
        let (u, chip_v, shadow_at, chip_size) = match self.picker_three {
            Some(three) => {
                let ((u0, v0), (u1, v1)) = (three.chip[chip.from.min(2)], three.chip[chip.to.min(2)]);
                (u0 + (u1 - u0) * chip.along, v0 + (v1 - v0) * chip.along, three.shadow_at, three.size)
            }
            None => (layout.chip_u[0] + (layout.chip_u[1] - layout.chip_u[0]) * chip.across,
                layout.chip_v, layout.shadow_at, layout.chip),
        };
        if chip.lift > 0.0 {
            let (cx, cy) = layout.at(board,
                u + shadow_at.0, chip_v + shadow_at.1);
            let (w, h) = (layout.shadow.0 * zoom, layout.shadow.1 * zoom);
            out.push(Draw::Tex {
                x: cx - w / 2.0, y: cy - h / 2.0, w, h,
                tex: self.chip_shadow, alpha: 0.6 * chip.lift * lift,
            });
        }
        let (chips, blank) = if layout.sockets {
            (&self.chip_textures, self.chip_blank)
        } else {
            let blank = match platform {
                Platform::Nes => self.home_chip_blanks[0],
                Platform::Snes => self.home_chip_blanks[1],
                Platform::Md => self.home_chip_blanks[2],
                Platform::Sms => self.home_chip_blanks[3],
                Platform::Gg => self.home_chip_blanks[4],
                Platform::Ngp => self.home_chip_blanks[5],
                Platform::Ws => self.home_chip_blanks[6],
                Platform::Lynx => self.home_chip_blanks[7],
                Platform::Pokemini => self.home_chip_blanks[8],
                Platform::Pico8 => self.home_chip_blanks[9],
                _ => self.pak_chip_blank,
            };
            (&self.pak_chip_textures, blank)
        };
        let mut tex = chip.seated.map(|core| chips[core.index()]).unwrap_or(blank);
        if let (Some(cores), Some(mould)) = (self.picker_mould_cores, self.picker_mould_chips) {
            tex = chip.seated.and_then(|core| cores.iter().position(|c| *c == core))
                .map_or(mould[2], |at| mould[at]);
        }
        // The three-chip pak board's shorter chips.
        if let (Some(three), Some(short)) = (self.picker_three.filter(|t| t.socket.is_none()), self.pak_three_textures) {
            tex = chip.seated.and_then(|core| three.cores.iter().position(|c| *c == core))
                .map_or(short[3], |at| short[at]);
        }
        let (x, y) = layout.at(board, u, chip_v - layout.hop * chip.lift);
        let body = grown(slot_ui::Placed {
            x: x + chip.shake, y,
            w: chip_size.0 * zoom, h: chip_size.1 * zoom,
        }, TURN_PAD as f32 * zoom);
        out.push(Draw::Turned {
            x: body.x.round(), y: body.y.round(),
            w: body.w, h: body.h, tex, alpha: 1.0, turn: chip.tip,
        });

        // The original lid slides up first (160ms), lifts and tilts (260ms)
        // and returns smoothly from any partial openness on B/A (320ms).
        let (lid, turn) = lid_toward(cart, slot_ui::lid_rest_body(shape), progress);
        // For clear plastic, its contour knockout must stay registered to
        // the actual lid. A half-angle rotation or extra displacement exposes
        // the shadow through the front, creating a false edge.
        if let Some(drop) = drop {
            if drop.contour_locked() {
                // A separate projection for the lifted clear front. Crossfade
                // from the resting projection as the lid separates.
                let strength = self.settings.cart_shadow_strength();
                if let Some(lifted) = self.picker_clear_shadows.get(&shape).copied() {
                    out.push(drop.draw_turned(lid.x,lid.y,lid.w,lid.h,
                        LID_SHADOW * lift * (1.0-lift),turn));
                    out.push(lifted.draw_turned(lid.x,lid.y,lid.w,lid.h,
                        strength * 0.85 * lift * lift,turn));
                } else {
                    out.push(drop.draw_turned(lid.x,lid.y,lid.w,lid.h,LID_SHADOW*lift,turn));
                }
            } else {
                out.push(drop.shifted(LID_DROP * lift).draw_turned(lid.x,lid.y,lid.w,lid.h,
                    LID_SHADOW * lift, turn * 0.5));
            }
        }
        // OFF removes the lid's cast shadow, not the chip's own small shadow.
        let (mut behind,front)=self.clear_layers();
        // The board has left the cart: its lifted front shows only its own
        // plastic and label, not the board a clear shell shows on the shelf.
        if front.is_some() { behind = [None, None]; }
        let face=grown(lid,TURN_PAD as f32*lid.w/slot_ui::body_box(shape).0 as f32);
        for tex in behind.into_iter().flatten()
            .chain(front
                .or_else(|| self.picker_lid.0.filter(|_| self.picker_lid.1))
                .or_else(|| shelf.face(shelf.index))) {
            out.push(Draw::Turned {
                x:face.x,y:face.y,w:face.w,h:face.h,
                tex,alpha:1.0,turn,
            });
        }

        // Restore the original Slot keycap legends. The original positions
        // anchor Cancel to the board's left edge, Swap in the centre and
        // Choose to the board's right edge. Shrink uniformly only if needed
        // to preserve >=12px spacing on small screens / font changes.
        let legends = if self.shelf_ink().is_some() { self.core_legend_dark } else { self.core_legend_faces };
        let widths = legends.map(|(_, w)| w.saturating_sub(HINT_EDGE));
        let positions = crate::core_legend::positions(widths);
        // A chip that can't move (a Neo Geo file's core, Splore).
        let fixed = self.picker.is_some_and(|picker| picker.fixed());
        let hint_alpha = self.shelf_toast.as_ref().map_or(1.0, |(_, long, at)| {
            slot_ui::shelf_feedback_mix(at.elapsed().as_millis() as u64,
                if *long { 3500 } else { 2000 }).0
        });
        for (at, ((tex, w), (x, scale))) in legends.into_iter().zip(positions).enumerate() {
            // A chip that can't move keeps Swap in its place, greyed: the
            // three keys never shift and it says the chip stays.
            let dim = if fixed && at == 1 { 0.35 } else { 1.0 };
            let height = HINT_H as f32 * scale;
            out.push(Draw::Tex {
                x: x.round(),
                y: 386.0 + (HINT_H as f32 - height) / 2.0,
                w: w as f32 * scale,
                h: height,
                tex,
                alpha: lift * hint_alpha * dim,
            });
        }
    }
}
