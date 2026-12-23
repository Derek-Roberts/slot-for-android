//! The carts on the carousel: their faces, labels and shadows, what is
//! made ready before it shows, the selected title and favourites.
use super::*;

impl Engine {
    pub(super) fn upload_clear_material(&mut self, key:(usize,usize), layers:[slot_ui::CartFace;3]) {
        let textures=if let Some(existing)=self.clear_material {
            for (tex,face) in existing.tex.iter().copied().zip(layers) {
                self.gpu.update_face(tex, &face);
            }
            existing.tex
        } else {
            layers.map(|face|self.gpu.create_face(&face))
        };
        self.clear_material=Some(ClearMaterial{key,tex:textures});
    }

    pub(super) fn clear_layers(&self) -> ([Option<slot_gfx::TexId>;2],Option<slot_gfx::TexId>) {
        let selected=self.shelves.get(self.active).map(|s|(self.active,s.index));
        match (self.clear_material,selected) {
            (Some(layer),Some(key)) if layer.key==key =>
                ([Some(layer.tex[0]),Some(layer.tex[1])],Some(layer.tex[2])),
            _ => ([None,None],None),
        }
    }

    // Upstream Slot rasterizes its artwork on worker threads. Keep the same
    // separation on Android: no slow PNG decode/embossing on the GLES thread.
    // GPU texture uploads stay on their GL owner and are bounded per frame.
    /// A cart's label file changed: redraw its face on every shelf.
    /// One arrived label onto its cart, when no game is on or starting and
    /// the shelf has been still a moment (its face is drawn on this thread).
    pub(super) fn relabel_one(&mut self) {
        if self.relabel.is_empty() || self.game.is_some() || self.inserted || self.awaiting_game
            || self.pending_game.is_some()
            || self.shelves.get(self.active).is_some_and(|s| s.is_scrolling())
            || self.last_cart_navigation.elapsed() < Duration::from_millis(250)
            // Nor while a cart flies to or from Cart Studio.
            || self.studio_flight.is_some_and(|f| f.flying()) { return; }
        if let Some(uri) = self.relabel.pop_front() {
            self.reload_cart_label(&uri);
            crate::frame_watch::did(crate::frame_watch::WORK_LABEL);
        }
    }

    /// Labels came from the slot. folder (beta19): every cart with a face
    /// drawn again over it by the raster workers, the on-screen ones first.
    pub(super) fn redraw_faces(&mut self) {
        for (sid, shelf) in self.shelves.iter().enumerate() {
            for index in 0..shelf.carts.len() {
                if shelf.face(index).is_some() && !self.relabelled.contains(&(sid, index)) {
                    self.cart_render.invalidate((sid, index));
                    self.relabelled.push((sid, index));
                }
            }
        }
    }

    pub(super) fn reload_cart_label(&mut self, uri: &str) {
        // A label downloaded: the cart in the middle shows it put on (beta21).
        let rom = PathBuf::from(uri);
        if !self.label_arrivals.contains(&rom) {
            if self.label_arrivals.len() >= 32 { self.label_arrivals.remove(0); }
            self.label_arrivals.push(rom);
        }
        for (sid, shelf) in self.shelves.iter().enumerate() {
            for (index, cart) in shelf.carts.iter().enumerate() {
                if cart.rom.to_string_lossy() == uri {
                    // A face rendered before the label came is never shown.
                    self.cart_render.invalidate((sid, index));
                    // A face on the shelf is drawn again by the raster
                    // workers, not here: drawing it on this thread held the
                    // shelf up to 250ms per label on the KONKR (beta41).
                    if shelf.face(index).is_some() {
                        if !self.relabelled.contains(&(sid, index)) { self.relabelled.push((sid, index)); }
                        self.cart_render.request((sid, index), cart, false);
                    }
                }
            }
        }
    }

    pub(super) fn prepare_visible(&mut self) {
        // The other themes' bars, four a frame once the shelf is up.
        if self.has_pending_bars() && self.born.elapsed() >= Duration::from_millis(300) {
            self.upload_pending_bars(4);
        }
        // During scrolling cap uploads to one per frame and never work on
        // background disk tasks on the OpenGL thread.
        // A launch owns the CPU: an inserted cartridge stops the idle fill.
        let quiet=!self.inserted
            && self.last_cart_navigation.elapsed()>=CART_IDLE_GRACE
            && !self.shelves[self.active].is_scrolling()
            && matches!(self.overlay,ShelfOverlay::None);
        if quiet && self.game.is_none() && self.cart_render.is_idle() {
            self.warm_pce_picker();
        }
        // A cartridge transition needs the selected face, not a second
        // unrelated upload in the same frame. Keep the existing 2ms budget
        // and all requests/ordering; only defer one ready face to next frame.
        let cart_transition = self.inserted || self.progress > 0.0
            || self.exiting_screen || self.eject_hold_remaining > 0.0;
        let limit=if cart_transition { 1 } else { 2 };
        let upload_started=Instant::now();
        let mut uploads=0u32;
        for _ in 0..limit {
            if upload_started.elapsed()>=CART_GPU_UPLOAD_BUDGET {break}
            let Some(((shelf_id,index),face,layers,cast))=self.cart_render.ready() else {break};
            crate::frame_watch::did(crate::frame_watch::WORK_LABEL);
            uploads+=1;
            let cast = cast.and_then(|(key, pixels)| {
                if shelf_id != romm::ROMM_RACK &&
                    self.shelves.get(shelf_id).and_then(|s| s.carts.get(index))
                        .is_none_or(|cart| slot_ui::cartridge_shadow::render_key(cart,key.2) != key) {
                    return None;
                }
                if slot_ui::cartridge_shadow::ShadowKind::from_level(self.settings.cart_shadow) != Some(key.2) {
                    return None;
                }
                let shadow = if let Some(&cached) = self.cast_shadows.get(&key) { cached }
                else {
                    let shadow = pixels.upload(&mut self.gpu);
                    self.cast_shadows.insert(key, shadow);
                    shadow
                };
                Some((key.2, shadow))
            });
            // Library > RomM's carts live on its page, not on a shelf.
            if shelf_id==romm::ROMM_RACK { self.romm_face(index,&face); continue; }
            let Some(shelf)=self.shelves.get(shelf_id) else {continue};
            if index>=shelf.carts.len(){continue}
            if let Some(layers)=layers {
                if shelf_id==self.active && index==shelf.index {
                    self.upload_clear_material((shelf_id,index),layers);
                }
            }
            if let Some(tex) = self.shelves[shelf_id].face(index) {
                if let Some((kind, shadow)) = cast { self.shelves[shelf_id].set_render_shadow(index, kind, shadow); }
                // A new label's face over the old one.
                if let Some(at) = self.relabelled.iter().position(|k| *k == (shelf_id, index)) {
                    self.relabelled.swap_remove(at);
                    // Downloaded for the cart in the middle: put on as
                    // slot. original does (beta21).
                    if let Err(face) = self.begin_label_fetch(shelf_id, index, tex, face) {
                        self.gpu.update_face(tex, &face);
                    }
                }
                continue
            }
            let texture = if self.texture_cache.len() >= CART_TEXTURE_CACHE_CAPACITY {
                // Pin selected +/- one cart from each nonempty shelf (up to
                // 15 across GBA/GB/GBC/Recents/Favorites). Preserve warm art
                // while the 96-face LRU bounds shared GPU memory.
                // Distances wrap: on the first cart the left neighbour is the
                // last one, and evicting it made it flicker on every upload.
                // Nothing on screen on the active shelf is ever taken.
                let active = self.active;
                let on_screen = self.shelves[active].on_screen();
                // Nor what the next and previous systems show (3.3.2).
                let beside: Vec<(usize, Vec<usize>)> = [1, -1].into_iter()
                    .map(|d| next_nonempty_shelf(&self.shelves, active, d))
                    .filter(|&sid| sid != active)
                    .map(|sid| (sid, self.shelves[sid].on_screen())).collect();
                let flying=self.studio_flight.filter(|f|f.from_library&&(f.flying()||f.opening)).map(|f|f.texture());
                let leaving=&self.leaving;
                let victim = self.texture_cache.iter().position(|(sid, index, tex)| {
                    if flying==Some(*tex) || leaving.iter().any(|(t,..)|t==tex) || self.label_scene_holds(*tex){return false;}
                    self.shelves.get(*sid).is_none_or(|shelf|
                        shelf.carts.is_empty()
                            || (cyclic_distance(shelf.index, *index, shelf.carts.len()) > 1
                                && !(*sid == active && on_screen.contains(index))
                                && !beside.iter().any(|(b, shown)| b == sid && shown.contains(index))))
                }).unwrap_or_else(||self.texture_cache.iter().position(|(_,_,tex)|flying!=Some(*tex)).unwrap_or(0));
                let (old_shelf, old_index, tex) = self.texture_cache
                    .remove(victim).expect("nonempty texture pool");
                if let Some(shelf) = self.shelves.get_mut(old_shelf) {
                    shelf.take_face(old_index);
                }
                self.gpu.update_face(tex, &face);
                tex
            } else {
                self.gpu.create_face(&face)
            };
            // GB/GBC and transparent plastic use continuous transforms:
            // a native-size snap on only the face causes a one-frame seam.
            let cart = &self.shelves[shelf_id].carts[index];
            self.gpu.set_texture_continuous(texture, matches!(slot_ui::body_of(cart),slot_ui::Body::Gb(_)) || slot_ui::is_clear(cart));
            self.shelves[shelf_id].set_face(index, texture);
            if let Some((kind, shadow)) = cast { self.shelves[shelf_id].set_render_shadow(index, kind, shadow); }
            self.texture_cache.push_back((shelf_id, index, texture));
        }
        let shelf_id = self.active;
        let selected = self.shelves[shelf_id].index;
        let blank = if matches!(self.overlay, ShelfOverlay::None) && !self.inserted {
            self.shelves[shelf_id].on_screen().into_iter()
                .filter(|index| self.shelves[shelf_id].face(*index).is_none()).count() as u32
        } else { 0 };
        crate::frame_watch::labels_frame(uploads, blank);
        if quiet && self.last_cart_navigation.elapsed() >= DISK_FILL_AFTER
            && self.cart_render.is_idle() && self.game.is_none() {
            self.fill_disk_cache();
        }
        // Priorities are recomputed every frame, so a rapid D-pad or L1/R1
        // turn promotes new visible carts ahead of stale background requests.
        // Order: selected, active +/-1, next/previous system, the rest.
        let mut priority: Vec<(usize,usize)> = selected_prefetch_entry(&self.shelves,shelf_id)
            .into_iter().collect();
        if self.collection_edit.is_some() || self.collection_picker.is_some() {
            for &(rack,index) in &self.collection_edit_fan {
                if self.shelves.get(rack).is_some_and(|s|index<s.carts.len()) && !priority.contains(&(rack,index)) {
                    priority.push((rack,index));
                }
            }
        }
        for delta in [-1isize,1] {
            let pos=(selected as isize+delta).rem_euclid(
                self.shelves[shelf_id].carts.len().max(1) as isize) as usize;
            if !self.shelves[shelf_id].carts.is_empty()
                && !priority.contains(&(shelf_id,pos)) {
                priority.push((shelf_id,pos));
            }
        }
        for direction in [1,-1] {
            let sid=next_nonempty_shelf(&self.shelves,shelf_id,direction);
            if sid!=shelf_id && !priority.contains(&(sid,self.shelves[sid].index)) {
                priority.push((sid,self.shelves[sid].index));
            }
        }
        for index in self.shelves[shelf_id].on_screen() {
            if !priority.contains(&(shelf_id,index)) {
                priority.push((shelf_id,index));
            }
        }
        // While the shelf moves, the carts about to come on screen, the
        // way it goes (3.2 perf): their faces are ready when they arrive.
        for index in self.shelves[shelf_id].coming(CART_LOOK_AHEAD) {
            if !priority.contains(&(shelf_id,index)) {
                priority.push((shelf_id,index));
            }
        }
        // The next and previous systems: every cart they show, not only
        // the ones beside the middle. Narrow carts (PC Engine HuCards) show
        // three a side, which came in after the switch (3.3.2).
        for direction in [1,-1] {
            let sid=next_nonempty_shelf(&self.shelves,shelf_id,direction);
            if sid==shelf_id { continue; }
            for index in self.shelves[sid].on_screen() {
                if !priority.contains(&(sid,index)) {
                    priority.push((sid,index));
                }
            }
        }
        for (sid,shelf) in self.shelves.iter().enumerate() {
            if !shelf.carts.is_empty() && !priority.contains(&(sid,shelf.index)) {
                priority.push((sid,shelf.index));
            }
        }
        // All tiles use the same selected identity and neighbours,
        // including Favorites and Recents after a reorder.
        if matches!(self.overlay, ShelfOverlay::Shelves { .. }) || self.shelves_grid.animating() || self.collection_picker.is_some() {
            for (sid,shelf) in self.shelves.iter().enumerate() {
                for index in shelf.showcase_indices() {
                    if !priority.contains(&(sid,index)) { priority.push((sid,index)); }
                }
            }
        }
        if quiet {
            // Fill the 160-entry LRU while idle, not while the D-pad is
            // moving. Active system first; other systems around their focus.
            // A set says what is listed already (3.2 perf: the list was
            // searched for each of up to 155 carts, every frame).
            let mut listed: std::collections::HashSet<(usize,usize)> = priority.iter().copied().collect();
            for (sid,shelf) in self.shelves.iter().enumerate() {
                let radius=if sid==shelf_id {80} else {16};
                for index in shelf.around(radius) {
                    if priority.len()>=CART_IDLE_PREFETCH_CAP {break}
                    if listed.insert((sid,index)) {priority.push((sid,index));}
                }
                if priority.len()>=CART_IDLE_PREFETCH_CAP {break}
            }
        }
        priority.truncate(CART_TEXTURE_CACHE_CAPACITY.saturating_sub(24));
        // Cart Studio's library page: the carts it shows come first.
        let mut cells = self.cart_library_cells();
        if !cells.is_empty() {
            let rest: Vec<(usize,usize)> = priority.into_iter().filter(|p| !cells.contains(p)).collect();
            cells.extend(rest);
            priority = cells;
        }
        priority.truncate(CART_TEXTURE_CACHE_CAPACITY.saturating_sub(16));
        // Library > RomM: its page's carts before anything else.
        let romm = if matches!(self.overlay, ShelfOverlay::Romm) { self.romm_render_wants() } else { Vec::new() };
        if !romm.is_empty() {
            let mut first: Vec<(usize,usize)> = romm.iter().map(|(key, _)| *key).collect();
            first.extend(priority.iter().copied());
            self.cart_render.prioritize(&first);
            for (key, cart) in &romm { self.cart_render.request(*key, cart, false); }
        } else {
            self.cart_render.prioritize(&priority);
        }
        // Touch the LRU least important first, so the selected cart and its
        // neighbours end up the most recently used: the faces wanted go to
        // the back in that order, the others keep theirs in front (one
        // stable sort, 3.2 perf, instead of a search per wanted cart).
        let rank: std::collections::HashMap<(usize,usize),usize> = priority.iter().copied().enumerate()
            .filter(|(_, (sid, index))| self.shelves.get(*sid).is_some_and(|shelf| shelf.face(*index).is_some()))
            .map(|(rank, key)| (key, rank)).rev().collect();
        if !rank.is_empty() {
            self.texture_cache.make_contiguous().sort_by_key(|(sid, index, _)|
                rank.get(&(*sid, *index)).map_or((0, 0), |rank| (1, usize::MAX - rank)));
        }
        for (sid, index) in priority {
            // Clear-cart composite is expensive: delay its three material
            // uploads until the carousel has settled.
            // The core picker lifts a clear cart's lid: its plastic without
            // the board is wanted at once, settled carousel or not.
            let wants_material=(quiet || self.any_picker_open()) && sid==self.active && index==selected &&
                self.shelves[sid].carts.get(index).is_some_and(slot_ui::is_clear) &&
                self.clear_material.map(|m|m.key)!=Some((sid,index));
            if self.shelves[sid].face(index).is_some() {
                let mut wants_shadow = false;
                if let Some(kind) = self.shelves[sid].shadow_kind() {
                    if self.shelves[sid].cast_shadow(index).is_none() {
                        // Switching levels keeps the face and reuses an existing
                        // shared shape texture if possible. Only a genuine cache
                        // miss is sent back to the raster workers.
                        if let Some(key) = self.shelves[sid].carts.get(index)
                            .map(|cart| slot_ui::cartridge_shadow::render_key(cart, kind)) {
                            if let Some(&shadow) = self.cast_shadows.get(&key) {
                                self.shelves[sid].set_render_shadow(index, kind, shadow);
                            } else { wants_shadow = true; }
                        }
                    }
                }
                if !wants_material && !wants_shadow && !self.relabelled.contains(&(sid, index)) {continue;}
            }
            // A freshly configured AVD has no ROMs yet. Skip the empty
            // shelf instead of indexing carts[0] and aborting the GL thread.
            let Some(cart) = self.shelves.get(sid).and_then(|shelf| shelf.carts.get(index))
            else { continue; };
            self.cart_render.request((sid, index), cart, wants_material);
        }
    }

    /// While the shelf rests, every system's carts drawn into the disk
    /// cache once, two at a time behind any face wanted (3.2 perf): later
    /// each one comes back from the disk instead of being drawn again from
    /// its label. One pass per library; a library of another size starts
    /// a new one. At most DISK_FILL_CAP carts.
    pub(super) fn fill_disk_cache(&mut self) {
        let systems = Platform::ALL.len().min(self.shelves.len());
        let total: usize = self.shelves[..systems].iter().map(|shelf| shelf.carts.len()).sum();
        if total != self.disk_fill.2 { self.disk_fill = (0, 0, total, 0); }
        while self.disk_fill.3 < total.min(DISK_FILL_CAP) {
            let (sid, index, _, _) = self.disk_fill;
            if sid >= systems { self.disk_fill.3 = total; break; }
            let Some(cart) = self.shelves[sid].carts.get(index) else {
                self.disk_fill.0 += 1;
                self.disk_fill.1 = 0;
                continue;
            };
            if !self.cart_render.fill_disk((sid, index), cart) { break; }
            self.disk_fill.1 += 1;
            self.disk_fill.3 += 1;
        }
    }

    pub(super) fn toggle_favorite(&mut self) {
        if self.selected_test_cart() { return; }
        let Some(uri)=self.selected_rom_uri() else {return};
        let Some(root)=Self::recents_root() else {return};
        match crate::favorites::toggle(&root,&uri) {
            Ok(added) => {
                self.rebuild_favorites();
                if added {
                    if let Some(shelf)=self.shelves.get_mut(self.active){
                        shelf.pulse_favorite(&uri);
                        // A small hop as its star pops (beta19).
                        shelf.play(std::path::Path::new(&uri), slot_ui::CartFx::Hop);
                    }
                } else if let Some(shelf)=self.shelves.get_mut(self.active) {
                    // Its star shrinks away (beta20).
                    shelf.play(std::path::Path::new(&uri), slot_ui::CartFx::Unstar);
                }
            },
            Err(error)=>set_error_message("Couldn't save this favorite.", &error),
        }
    }

    /// The carts leaving the carousel: each rises 150 px and fades in
    /// 300 ms (slot. original's REMOVE_RISE).
    pub(super) fn draw_leaving(&self, out: &mut Vec<Draw>) {
        for &(tex, [x, y, w, h], at, from, rising) in &self.leaving {
            let t = at.elapsed().as_secs_f32();
            if rising {
                let g = t / 0.3;
                if g >= 1.0 { continue; }
                out.push(Draw::Tex { x, y: y - 150.0 * g * g, w, h, tex, alpha: from * (1.0 - g).powi(3) });
            } else {
                // A ghost fades where it stood, the row closing after it.
                let g = t / slot_ui::REMOVE_FADE_S;
                if g >= 1.0 { continue; }
                out.push(Draw::Tex { x, y, w, h, tex, alpha: from * (1.0 - g * g * (3.0 - 2.0 * g)) });
            }
        }
    }

    /// One lookup for every non-carousel cart surface. No new raster work
    /// occurs in a draw function, and a changed mould never uses a stale key.
    pub(super) fn cached_cart_shadow(&self, cart: &slot_store::Cart) -> Option<slot_ui::cartridge_shadow::CastShadow> {
        use slot_ui::cartridge_shadow::{self, ShadowKind};
        let kind = ShadowKind::from_level(self.settings.cart_shadow)?;
        let key = cartridge_shadow::render_key(cart, kind);
        let shadow = *self.cast_shadows.get(&key)?;
        Some(shadow.scaled_alpha(match kind {
            ShadowKind::Soft => 1.0,
            ShadowKind::Drop => self.settings.cart_shadow_strength(),
        }))
    }

    /// Change the drawing mode and worker policy together; cached faces and
    /// textures stay valid. Returning to a level reuses its original handles.
    pub(super) fn apply_cart_shadow(&mut self) {
        self.cart_render.set_shadow_level(self.settings.cart_shadow);
        for shelf in &mut self.shelves { shelf.set_cart_shadow_level(self.settings.cart_shadow); }
    }

    /// Rasterise only when the selected game changes; no repeated label
    /// processing on 60/120Hz draw callbacks.
    pub(super) fn show_selected_letter(&mut self) {
        let Some(letter) = self.shelves.get(self.active)
            .and_then(Shelf::selected_letter) else { return };
        let face=slot_ui::word_ink(&letter.to_string(),[255,255,255]);
        let tex=match self.letter_texture {
            Some(tex)=>{self.gpu.update_face(tex, &face);tex},
            None=>{let tex=self.gpu.create_face(&face);
                self.letter_texture=Some(tex);tex},
        };
        self.letter_face=Printed::new(tex,face.w);
        // Upstream clears the previous system-name display when a letter jump
        // occurs. Otherwise a quick UP just after L1/R1 stays invisible.
        self.platform_shown_at=None;
        self.letter_shown_at=Some(Instant::now());
    }

    pub(super) fn refresh_selected_title(&mut self) {
        if !self.settings.show_titles || self.game.is_some() {return;}
        // Original v1.7 shelf Game Titles use label_text() (cleaned
        // filename), NOT the GBA internal ROM header. Reuse the same value
        // and Slot's native fit/ellipsis, without arbitrary 39-char clipping.
        let name=self.shelves.get(self.active)
            .and_then(|s|s.carts.get(s.index))
            .map(slot_ui::label_text).unwrap_or_default();
        // The screen's width is part of it: the title fits its window.
        let name=format!("{name}\u{1f}{}", out_w());
        if name==self.selected_title_name {return;}
        self.selected_title_name=name.clone();
        let name=name.split('\u{1f}').next().unwrap_or_default().to_string();
        if name.is_empty(){self.selected_title_face=Printed::default();return;}
        let image=slot_ui::title_line_face(&name);
        if image.w==0 || image.h==0 {
            self.selected_title_face=Printed::default();
            return;
        }
        let tex=if let Some(tex)=self.selected_title_texture {
            self.gpu.update_face(tex, &image);
            tex
        }else{
            let tex=self.gpu.create_face(&image);
            self.selected_title_texture=Some(tex);
            tex
        };
        self.selected_title_face=Printed::new(tex,image.w);
    }
}
