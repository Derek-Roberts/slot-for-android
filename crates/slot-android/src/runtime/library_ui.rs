//! The library on the shelves: updates from Android, recents, favourites,
//! collections, the organizer and the scan.
use super::*;

impl Engine {
    pub(super) fn recents_root() -> Option<PathBuf> {
        PATHS.lock().unwrap_or_else(|e|e.into_inner())
            .as_ref().map(|(root,_)|root.clone())
    }

    pub(super) fn persist_focus_if_idle(&mut self) {
        let current=self.shelves.get(self.active)
            .and_then(|shelf|shelf.carts.get(shelf.index))
            .map(|cart|(self.active,cart.rom.to_string_lossy().into_owned()));
        if current!=self.focus_seen {
            self.focus_seen=current;
            self.focus_dirty_since=Some(Instant::now());
        }
        if self.focus_dirty_since.is_some_and(|since|since.elapsed().as_millis()>=500) {
            self.focus_dirty_since=None;
            if let Some((rack,uri))=self.focus_seen.as_ref() {
                if let Some(root)=Self::recents_root() {
                    let focus=crate::selection::Focus { rack:*rack,uri:uri.clone() };
                    let id=rack.checked_sub(COLLECTION_BASE).and_then(|slot|self.organization.collection(slot)).map(|c|c.id.clone());
                    crate::later_write::write(root.join("selection"), move || {
                        if let Err(err)=crate::selection::store_for_collection(&root,&focus,id.as_deref()) {
                            crate::log_warn(&format!("last selection could not persist: {err}"));
                        }
                    });
                }
            }
        }
    }

    /// Every system's carts, GBA Video's included (Recents and Favorites
    /// draw from them).
    pub(super) fn system_carts(&self) -> Vec<&[slot_store::Cart]> {
        self.shelves.iter().take(Platform::ALL.len())
            .chain(self.shelves.get(VIDEO_RACK))
            .map(|shelf| shelf.carts.as_slice()).collect()
    }

    /// A new library with other ROMs (a scan after RomM downloads, Refresh
    /// Library): the shelves take it in place, every unchanged cart keeping
    /// its face, so no shelf has to be drawn again (Siham 2026-11-10: L1/R1
    /// froze after RomM downloads). The very same carts sent again: nothing
    /// to do (true). The same ROMs with other titles or shells are taken
    /// in place as well, each changed cart drawn again (beta19).
    pub(super) fn update_library(&mut self, version: u64, library: Option<&[RomEntry]>) -> bool {
        self.update_library_prepared(version, Self::prepare_library(library))
    }

    /// The shelf update the same, `library` taken already by the
    /// worker of prepare_library.
    pub(super) fn update_library_prepared(&mut self, version: u64, prepared: PreparedLibrary) -> bool {
        // Before the shelf is looked at: a cart received takes its real
        // address, so the update sees no game leave and none arrive.
        self.adopt_received_carts(&prepared);
        let seen = self.shelf_seen();
        let done = self.apply_library(version, prepared);
        if done { self.play_shelf_changes(seen); }
        done
    }

    /// What an update reads from the disk (the organizer's data, shells,
    /// labels, saves) and makes of the library: off the GL thread, as a
    /// worker can (beta21.2: 50 to 80 ms a frame on the KPA at each
    /// Shared/Local switch or each collection's Games page left).
    pub(super) fn prepare_library(library: Option<&[RomEntry]>) -> PreparedLibrary {
        let root = Self::recents_root();
        let organization = crate::organizer::load(root.as_deref());
        let (systems, video) = library_carts(library, root.as_deref(), &organization);
        let keys = if organization.hidden_games.is_empty() { Default::default() }
            else { crate::library::game_keys(library.unwrap_or_default()) };
        PreparedLibrary { organization, systems, video, keys, given: library.is_some(),
            has_games: library.is_some_and(|entries| !entries.is_empty()) }
    }

    /// A cart received (cart share) waits on its shelf as a provisional
    /// cart: it takes the real one's address once the library has it, so
    /// the update sees the same game, nothing fades out and nothing slides
    /// in, however late the read comes (Siham 2026-12-05).
    pub(super) fn adopt_received_carts(&mut self, prepared: &PreparedLibrary) {
        let racks = (0..Platform::ALL.len()).chain(std::iter::once(VIDEO_RACK));
        for (rack, carts) in racks.zip(prepared.systems.iter().chain(std::iter::once(&prepared.video))) {
            let Some(shelf) = self.shelves.get_mut(rack) else { continue };
            for cart in shelf.carts.iter_mut().filter(|c| c.rom.to_string_lossy().starts_with("share://")) {
                let file = cart.rom.to_string_lossy().trim_start_matches("share://").to_lowercase();
                if let Some(real) = carts.iter().find(|c| crate::library::file_name_of(&c.rom.to_string_lossy()).to_lowercase() == file) {
                    *cart = real.clone();
                }
            }
        }
    }

    pub(super) fn apply_library(&mut self, version: u64, prepared: PreparedLibrary) -> bool {
        let PreparedLibrary { organization, systems, video, keys, given, has_games } = prepared;
        self.library_has_games = has_games;
        self.ghosts.clear();
        if SHOW_HIDDEN.load(Ordering::Acquire) && !organization.hidden_games.is_empty() {
            self.ghosts = systems.iter().flatten().chain(video.iter())
                .filter(|cart| organization.hidden(cart, &keys)).map(|cart| cart.rom.clone()).collect();
        }
        let roms = |carts: &mut dyn Iterator<Item = &slot_store::Cart>| {
            let mut roms: Vec<PathBuf> = carts.map(|c| c.rom.clone()).collect();
            roms.sort();
            roms
        };
        let before = roms(&mut self.system_carts().into_iter().flatten());
        let after = roms(&mut systems.iter().flatten().chain(video.iter()));
        if self.shelves.len() <= VIDEO_RACK { return false; }
        if before == after {
            // The very same carts (a library sent again): nothing to do. A
            // rebuild threw every face away for nothing, 5 s on an empty
            // shelf (2.4.1-beta15 log).
            let racks = (0..Platform::ALL.len()).chain(std::iter::once(VIDEO_RACK));
            let same = racks.zip(systems.iter().chain(std::iter::once(&video)))
                .all(|(rack, carts)| self.shelves[rack].carts == *carts);
            if same {
                self.rebuild_favorites();
                self.rebuild_collections(organization);
                self.library_version = version;
                self.has_library |= given;
                return true;
            }
            // Other titles, labels or shells: taken in place below too, each
            // changed cart drawn again over its old face. A whole rebuild
            // here blanked every shelf a moment (the flash, beta19).
        }
        let racks = (0..Platform::ALL.len()).chain(std::iter::once(VIDEO_RACK));
        for (rack, carts) in racks.zip(systems.into_iter().chain(std::iter::once(video))) {
            // A shelf the download left alone keeps its faces being drawn.
            if self.shelves[rack].carts == carts { continue; }
            self.cart_render.invalidate_shelf(rack);
            // A cart received in place: the provisional cart becomes the
            // real one where it is, without the row moving again.
            let visible = rack == self.active && !self.inserted && self.game.is_none()
                && self.progress == 0.0 && self.share_in.is_none();
            let moves = if visible {
                self.shelves[rack].update_carts_animated(carts)
            } else {
                self.shelves[rack].update_carts(carts)
            };
            self.rekey_rack_visuals(rack, &moves);
        }
        self.rebuild_recents();
        self.rebuild_favorites();
        self.rebuild_collections(organization);
        self.library_version = version;
        self.has_library |= given;
        if self.shelves.get(self.active).is_none_or(|s| s.carts.is_empty()) {
            self.active = self.next_shelf(self.active.min(Platform::ALL.len()), 1);
            self.platform_shown_at = Some(Instant::now());
        }
        self.focus_dirty_since = Some(Instant::now());
        true
    }

    /// The carousel before an update: its rack, carts, ghosts, the cart in
    /// the middle and each cart on screen with its face and place.
    pub(super) fn shelf_seen(&self) -> ShelfSeen {
        let rack = self.active;
        let shelf = &self.shelves[rack];
        let visible = !self.inserted && self.game.is_none() && self.progress == 0.0
            && matches!(self.overlay, ShelfOverlay::None) && self.collection_picker.is_none();
        let on_screen = if visible {
            shelf.transition_poses().into_iter().filter(|(_, i, _)| shelf.face(*i).is_some())
                .filter_map(|(_, i, rect)| Some((shelf.carts.get(i)?.rom.clone(), shelf.face(i)?, rect)))
                .collect()
        } else { Vec::new() };
        ShelfSeen {
            rack, roms: shelf.carts.iter().map(|c| c.rom.clone()).collect(),
            ghosts: self.ghosts.clone(), selected: shelf.index, on_screen,
        }
    }

    /// After an update, on the carousel seen before it (beta19): a cart
    /// gone flies up and fades (the selected one's neighbours closing the
    /// gap), a cart hidden while editing fades into a ghost, one shown
    /// again comes back. Ghosts leaving with the edit mode just go.
    pub(super) fn play_shelf_changes(&mut self, seen: ShelfSeen) {
        if seen.rack != self.active || seen.on_screen.is_empty() { return; }
        let rack = seen.rack;
        let now: std::collections::HashSet<PathBuf> = self.shelves[rack].carts.iter().map(|c| c.rom.clone()).collect();
        let before: std::collections::HashSet<&PathBuf> = seen.roms.iter().collect();
        let on_screen: std::collections::HashSet<&PathBuf> = seen.on_screen.iter().map(|(rom, _, _)| rom).collect();
        let mut effects = Vec::new();
        for rom in self.shelves[rack].carts.iter().map(|c| &c.rom).filter(|r| before.contains(r) && on_screen.contains(r)) {
            match (seen.ghosts.contains(rom), self.ghosts.contains(rom)) {
                (false, true) => effects.push((rom.clone(), slot_ui::CartFx::ToGhost)),
                (true, false) => effects.push((rom.clone(), slot_ui::CartFx::FromGhost)),
                _ => {}
            }
        }
        for (rom, fx) in effects { self.shelves[rack].play(&rom, fx); }
        // Ghosts leaving with the edit mode fade where they stood (beta20).
        for (_, tex, rect) in seen.on_screen.iter().filter(|(rom, _, _)| !now.contains(rom) && seen.ghosts.contains(rom)) {
            self.leaving.push((*tex, *rect, Instant::now(), slot_ui::GHOST_ALPHA, false));
        }
        let gone: Vec<&(PathBuf, slot_gfx::TexId, [f32; 4])> = seen.on_screen.iter()
            .filter(|(rom, _, _)| !now.contains(rom) && !seen.ghosts.contains(rom)).collect();
        if gone.is_empty() || gone.len() > 3 { return; }
        let selected = seen.roms.get(seen.selected);
        for (rom, tex, rect) in gone {
            self.leaving.push((*tex, *rect, Instant::now(), 1.0, true));
            if Some(rom) == selected && !self.shelves[rack].carts.iter().any(|c| Some(&c.rom) == selected)
                && !self.shelves[rack].has_motion() {
                // Its right neighbour takes its place, the row closing in
                // (when the update itself did not slide the row).
                let i = seen.roms.iter().take(seen.selected).filter(|r| now.contains(*r)).count();
                self.shelves[rack].close_in_at(i);
            }
        }
    }

    pub(super) fn collection_order(&self) -> Vec<usize> {
        self.organization.visible_collections()
            .map(|c| COLLECTION_BASE + c.slot)
            .filter(|&rack| self.shelves.get(rack).is_some_and(|s| !s.carts.is_empty()))
            .collect()
    }

    pub(super) fn rebuild_collections(&mut self, next: crate::organizer::Data) {
        let previous_order = self.shelf_grid_order();
        let carts = next.racks(&self.system_carts());
        let favorite_ids = Self::recents_root().as_deref().map(crate::favorites::load).unwrap_or_default();
        for (slot, carts) in carts.into_iter().enumerate() {
            let rack = COLLECTION_BASE + slot;
            let same_identity = self.organization.collection(slot).map(|c| &c.id)
                == next.collection(slot).map(|c| &c.id);
            if self.shelves[rack].carts != carts || !same_identity {
                self.cart_render.invalidate_shelf(rack);
                // The collection on screen: games taken out close in (beta20).
                let visible = same_identity && rack == self.active && !self.inserted && self.game.is_none()
                    && self.progress == 0.0;
                let moves = if visible { self.shelves[rack].update_carts_animated(carts) }
                    else { self.shelves[rack].update_carts(carts) };
                self.rekey_rack_visuals(rack, &moves);
                if !same_identity && !self.shelves[rack].carts.is_empty() { self.shelves[rack].select(0); }
                self.shelves[rack].mark_starred(|cart| crate::favorites::holds(&favorite_ids, cart.rom.to_string_lossy().as_ref()));
            }
            // Keep at most one pair of name textures per slot. Rename
            // updates them in place; deleted slots retain their allocation.
            if let Some(collection) = next.collection(slot) {
                if self.collection_faces[slot].as_ref().is_none_or(|(name, _, _)| name != &collection.name) {
                    let platform = platform_name_face(&collection.name);
                    let tile = quick_value_face(&collection.name, true);
                    let (p, t) = match &self.collection_faces[slot] {
                        Some((_, old, (tex, _, _))) if old.face.is_some() => {
                            let p = old.face.unwrap();
                            self.gpu.update_face(p, &platform);
                            self.gpu.update_face(*tex, &tile);
                            (p, *tex)
                        }
                        _ => (self.gpu.create_face(&platform), self.gpu.create_face(&tile)),
                    };
                    self.collection_faces[slot] = Some((collection.name.clone(),
                        Printed::new(p, platform.w), (t, tile.w, tile.h)));
                }
            }
        }
        let wallpaper_changed=(0..COLLECTION_COUNT).any(|slot| {
            let old=self.organization.collection(slot).and_then(|c|c.wallpaper.as_ref().map(|w|(&c.id,w)));
            let new=next.collection(slot).and_then(|c|c.wallpaper.as_ref().map(|w|(&c.id,w)));
            // A collection without an override inherits General's wallpaper.
            // Adding/removing it does not require decoding every shelf again.
            old!=new
        });
        if wallpaper_changed {
            for slot in 0..COLLECTION_COUNT {
                let rack=COLLECTION_BASE+slot;
                if let Some(ready)=self.shelf_wallpaper_ready.get_mut(rack) {*ready=false;}
            }
        }
        self.organization = next;
        if wallpaper_changed {
            self.reload_shelf_wallpapers(Self::recents_root().as_deref());
            self.refresh_wallpaper_edit_face();
        }
        // Interface > Wallpaper on a collection renamed or gone.
        if self.wallpaper_edit.is_some_and(|rack| rack >= COLLECTION_BASE) {
            if self.edited_collection().is_some() { self.refresh_collection_name_face(); }
            else { self.wallpaper_edit = None; }
        }
        if matches!(self.overlay, ShelfOverlay::Organizer { .. }) { self.org_refresh(); }
        let order = self.shelf_grid_order();
        if previous_order != order {
            // Preserve a valid open page and all no-op refresh transitions.
            // If a tile really vanished, rebase selection rather than
            // closing the entire page without animation.
            if let ShelfOverlay::Shelves { rack } = self.overlay {
                if let Some(&next) = order.iter().find(|&&r| r == rack).or_else(|| order.first()) {
                    self.overlay = ShelfOverlay::Shelves { rack: next };
                    if next != rack { self.shelves_grid.reset(); }
                } else {
                    self.overlay = ShelfOverlay::None;
                    self.shelves_grid.reset();
                }
            }
        }
        if self.shelves[self.active].carts.is_empty() ||
            (self.active>=COLLECTION_BASE && !self.collection_order().contains(&self.active)) {
            if let Some(first)=self.group_target(self.active>=COLLECTION_BASE).or_else(||self.group_target(false)).or_else(||self.group_target(true)) {self.active=first;}
            else {self.active=next_nonempty_shelf(&self.shelves,self.active,1);}
            self.platform_shown_at=Some(Instant::now());
        }
    }

    pub(super) fn open_organizer(&mut self, target: serde_json::Value) {
        if self.external_pending || self.game.is_some() || self.inserted { return; }
        *ORGANIZER_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = Some(target.to_string());
        self.external_pending = true;
        self.shelves[self.active].release_hold();
        self.organizer_hold = None;
        self.cancel_shelves_triggers();
        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(91);
    }

    /// Shelves' X (beta17): a collection's page (Games, Rename, Sort, Hide,
    /// Delete), or the system's own settings; B comes back to Shelves.
    pub(super) fn organizer_tile(&mut self, rack: usize) {
        use organizer_ui::OrgPage;
        let from = self.overlay;
        if rack >= COLLECTION_BASE {
            let Some(page) = self.organization.collection(rack - COLLECTION_BASE).map(|c| OrgPage::Collection(c.id.clone()))
                else { return };
            self.shelves_grid.reset();
            self.open_organizer_page(page, from);
            return;
        }
        let platform = if rack == VIDEO_RACK { Some(Platform::Gba) } else { Platform::ALL.get(rack).copied() };
        let Some(platform) = platform else { return };
        self.shelves_grid.reset();
        self.load_default_cores();
        self.system_settings_return = Some(from);
        self.refresh_custom_overlays();
        self.overlay = ShelfOverlay::ScreenSystemSettings { platform, row: 0 };
    }

    pub(super) fn organizer_button(&mut self, code: i32, pressed: bool) -> bool {
        if !pressed && matches!(code, 99 | 100 | 109) && self.organizer_hold_fired == Some(code) {
            self.organizer_hold_fired = None;
            return true;
        }
        if pressed && self.organizer_hold.as_ref().is_some_and(|(key, _, _)| *key != code) {
            self.organizer_hold = None;
        }
        if !matches!(code, 99 | 100 | 109) || self.game.is_some() || self.inserted
            || self.progress != 0.0 || self.overlay != ShelfOverlay::None || self.any_picker_open()
            || self.external_pending || self.lid_covered || self.lid_t > 0.0
            || self.triggers.hold.is_some() || self.triggers.ejecting.is_some()
        {
            if self.organizer_hold.as_ref().is_some_and(|(key, _, _)| *key == code) {
                self.organizer_hold = None;
            }
            return false;
        }
        if pressed {
            self.organizer_hold_fired = None;
            if self.organizer_hold.is_none() {
                if let Some(uri) = self.selected_rom_uri() {
                    self.organizer_hold = Some((code, Instant::now(), uri));
                }
            }
        } else if self.organizer_hold_fired == Some(code) {
            // The long press already acted while held: its release does nothing.
            self.organizer_hold_fired = None;
        } else if let Some((key, since, uri)) = self.organizer_hold.take() {
            if key == code && self.selected_rom_uri().as_deref() == Some(uri.as_str()) {
                if since.elapsed() >= Duration::from_millis(organizer_hold_ms(code)) {
                    self.organizer_long(code, uri);
                } else if code == 100 {
                    self.toggle_favorite();
                } else if code == 99 {
                    self.open_cart_studio();
                } else {
                    self.open_core_picker();
                }
            }
        }
        true
    }

    /// Y or SELECT held long enough: as in the original, the action comes
    /// while the button is still down (Y 485 ms, SELECT 600 ms), not on release.
    pub(super) fn organizer_long(&mut self, code: i32, uri: String) {
        if code == 99 {
            // Held to the top already: it goes from there.
            self.request_share();
            if let Some(out) = self.share_out.as_mut() { out.from_lift = 1.0; }
            return;
        }
        let name = crate::organizer::game_id(self.current_cart_platform(), &uri);
        if code==100 {
            if self.active>=COLLECTION_BASE {self.confirm_remove_current(vec![name],None);}
            else {self.open_collection_picker(uri,name);}
        } else {self.begin_collection_selection(name);}
    }

    /// Every frame: fire a held Y / SELECT (organizer) or B (Shelves) once
    /// its time is up, without waiting for the release.
    pub(super) fn tick_long_presses(&mut self) {
        if let Some((code, since, uri)) = self.organizer_hold.clone() {
            if since.elapsed() >= Duration::from_millis(organizer_hold_ms(code)) {
                let still = self.game.is_none() && !self.inserted && self.progress == 0.0
                    && self.overlay == ShelfOverlay::None && !self.any_picker_open()
                    && !self.external_pending && !self.lid_covered && self.lid_t <= 0.0
                    && self.selected_rom_uri().as_deref() == Some(uri.as_str());
                self.organizer_hold = None;
                if still {
                    self.organizer_hold_fired = Some(code);
                    self.organizer_long(code, uri);
                }
            }
        }
        self.tick_shelves_back_hold();
        self.tick_menu_back_hold();
    }

    pub(super) fn rebuild_favorites(&mut self) {
        let Some(root)=Self::recents_root() else {return};
        let ids=crate::favorites::load(&root);
        let system_carts = self.system_carts();
        let carts=crate::favorites::carts(&ids, &system_carts);
        let was_favorite=self.active==FAVORITES_RACK;
        let previous_index=self.shelves[FAVORITES_RACK].index;
        let previous_uri=self.shelves[FAVORITES_RACK].carts.get(previous_index).map(|c|c.rom.clone());
        if self.shelves[FAVORITES_RACK].carts != carts {
            self.cart_render.invalidate_shelf(FAVORITES_RACK);
            let moves=self.shelves[FAVORITES_RACK].update_carts(carts);
            self.rekey_rack_visuals(FAVORITES_RACK,&moves);
        }
        // Unstarring from Favorites selects the next cart, exactly as upstream.
        if was_favorite && !self.shelves[FAVORITES_RACK].carts.is_empty() &&
            previous_uri.as_ref().is_some_and(|uri|
                !self.shelves[FAVORITES_RACK].carts.iter().any(|cart|&cart.rom==uri)) {
            let last=self.shelves[FAVORITES_RACK].carts.len()-1;
            self.shelves[FAVORITES_RACK].select(previous_index.min(last));
        }
        for shelf in &mut self.shelves {
            shelf.mark_starred(|cart|crate::favorites::holds(&ids, cart.rom.to_string_lossy().as_ref()));
        }
        if was_favorite && self.shelves[FAVORITES_RACK].carts.is_empty() {
            self.active=self.next_shelf(0,1);
            self.platform_shown_at=Some(Instant::now());
        }
    }

    // Preserve cart textures/material across Recents or Favorites reorder.
    pub(super) fn rekey_rack_visuals(&mut self, rack:usize, moves:&[(usize,usize)]) {
        let moved: std::collections::HashMap<usize,usize> = moves.iter().copied().collect();
        for (shelf,index,_) in &mut self.texture_cache {
            if *shelf!=rack {continue;}
            if let Some(new)=moved.get(index) {
                *index=*new;
            } else {
                *shelf=usize::MAX;
                *index=usize::MAX;
            }
        }
        if let Some(material)=self.clear_material.as_mut() {
            if material.key.0==rack {
                if let Some(new)=moved.get(&material.key.1) {
                    material.key.1=*new;
                } else {
                    material.key=(usize::MAX,usize::MAX);
                }
            }
        }
        // A redraw still to come follows its cart to its new place.
        self.relabelled.retain_mut(|(shelf, index)| *shelf != rack || moved.get(&*index)
            .copied().map(|new| *index = new).is_some());
        // Carts changed in the same plastic (another title, label, code)
        // keep their old faces and are drawn again over them, as an arrived
        // label is: no blank cart, no flash (beta19).
        let Some(shelf) = self.shelves.get_mut(rack) else { return };
        for index in shelf.take_restyled() {
            if self.clear_material.is_some_and(|m| m.key == (rack, index)) {
                if let Some(material) = self.clear_material.as_mut() { material.key = (usize::MAX, usize::MAX); }
            }
            if !self.relabelled.contains(&(rack, index)) { self.relabelled.push((rack, index)); }
        }
    }

    /// Interface > 3.0 Test Shelf turned on or off (3.0.0-cartes1).
    pub(super) fn rebuild_test_shelf(&mut self) {
        let carts = if self.settings.test_shelf { test_carts() } else { Vec::new() };
        let Some(shelf) = self.shelves.get_mut(TEST_RACK) else { return };
        if shelf.carts == carts { return; }
        self.cart_render.invalidate_shelf(TEST_RACK);
        let moves = self.shelves[TEST_RACK].update_carts(carts);
        self.rekey_rack_visuals(TEST_RACK, &moves);
        if self.active == TEST_RACK && self.shelves[TEST_RACK].carts.is_empty() {
            self.active = self.next_shelf(0, 1);
        }
    }

    /// The selected cart is one of the 3.0 test shelf's.
    pub(super) fn selected_test_cart(&self) -> bool {
        let shelf = &self.shelves[self.active];
        shelf.carts.get(shelf.index).is_some_and(slot_ui::is_test_cart)
    }

    pub(super) fn rebuild_recents(&mut self) {
        let Some(root)=Self::recents_root() else { return };
        let ids=crate::recents::load(&root);
        self.rebuild_recents_from(&root, &ids);
    }

    /// Recents as `ids` lists them, whether or not the file has them yet.
    fn rebuild_recents_from(&mut self, root: &std::path::Path, ids: &[String]) {
        let system_carts = self.system_carts();
        let carts=crate::recents::carts(ids, &system_carts);
        let was_recent=self.active==RECENTS_RACK;
        let carts=if self.settings.show_recents { carts } else { Vec::new() };
        if self.shelves[RECENTS_RACK].carts != carts {
            // Reject completed worker art from the previous URI->index mapping.
            self.cart_render.invalidate_shelf(RECENTS_RACK);
            let moves=self.shelves[RECENTS_RACK].update_carts(carts);
            self.rekey_rack_visuals(RECENTS_RACK,&moves);
        }
        // Restocking Recents must not erase Favorite stars: its Shelf rebuild
        // necessarily reconstructs the per-cart starred flags from scratch.
        let favorites=crate::favorites::load(root);
        self.shelves[RECENTS_RACK].mark_starred(|cart|crate::favorites::holds(&favorites,
            cart.rom.to_string_lossy().as_ref()));
        if was_recent && self.shelves[RECENTS_RACK].carts.is_empty() {
            self.active=self.next_shelf(0,1);
        }
    }

    pub(super) fn record_recent(&mut self) {
        let Some(root)=Self::recents_root() else { return };
        let Some(uri)=self.selected_rom_uri() else { return };
        // Launches may immediately leave the shelf renderer. Flush the selected
        // game identity now, rather than relying on a 500ms idle debounce.
        // Both files are written by the background writer, in order (each
        // write waits for the card: 1.6 s on the GL thread while a PICO-8
        // state was being written, 3.4.0-beta6); Recents is rebuilt now.
        let focus=crate::selection::Focus {rack:self.active,uri:uri.clone()};
        let id=self.active.checked_sub(COLLECTION_BASE).and_then(|slot|self.organization.collection(slot)).map(|c|c.id.clone());
        self.focus_seen=Some((focus.rack,focus.uri.clone()));
        self.focus_dirty_since=None;
        let at=root.clone();
        crate::later_write::write(root.join("selection"), move || {
            if let Err(err)=crate::selection::store_for_collection(&at,&focus,id.as_deref()) {
                crate::log_warn(&format!("launch shelf-focus save failed: {err}"));
            }
        });
        let next=crate::recents::append(&crate::recents::load(&root),&uri);
        crate::recents::store_later(&root, next.clone());
        self.rebuild_recents_from(&root, &next);
    }

    /// The count under the first scan's bar: carts found while the folders
    /// are listed, then carts read of how many.
    pub(super) fn set_scan_progress(&mut self, done: u32, total: u32) {
        self.scan_progress = (done, total);
        let text = if total == 0 {
            if done == 0 { String::new() } else { format!("{done} FOUND") }
        } else {
            format!("{} / {total}", done.min(total))
        };
        if text == self.scan_count_text { return; }
        self.scan_count_text = text;
        if self.scan_count_text.is_empty() { return; }
        let face = quick_value_face(&self.scan_count_text, false);
        let tex = match self.scan_count {
            Some((tex, _, _)) => { self.gpu.update_face(tex, &face); tex }
            None => self.gpu.create_face(&face),
        };
        self.scan_count = Some((tex, face.w, face.h));
    }

    /// The first scan, on an empty shelf: a smaller "SCANNING CARTRIDGES...",
    /// a thin bar and the count. The bar sweeps while the folders are listed
    /// and fills as the carts are read (Siham 2026-11-09).
    pub(super) fn draw_first_scan(&self, out: &mut Vec<Draw>) {
        let width = out_w() as f32;
        let (tex, w, h) = self.shelf_status_faces[usize::from(self.shelf_status)];
        let s = 0.75;
        let (tw, th) = (w as f32 * s, h as f32 * s);
        out.push(Draw::Tex { x: (width - tw) / 2.0, y: 74.0, w: tw, h: th, tex, alpha: 1.0 });
        let (bw, bh) = (220.0f32, 3.0f32);
        let (bx, by) = ((width - bw) / 2.0, 74.0 + th + 10.0);
        out.push(Draw::Rect { x: bx, y: by, w: bw, h: bh, colour: [1.0, 1.0, 1.0, 0.22] });
        let (done, total) = self.scan_progress;
        let (fx, fw) = if total == 0 {
            let t = (self.born.elapsed().as_millis() % 1600) as f32 / 1600.0;
            let swing = if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 };
            let seg = bw * 0.3;
            (bx + slot_ui::ease(swing) * (bw - seg), seg)
        } else {
            (bx, bw * (done.min(total) as f32 / total as f32))
        };
        out.push(Draw::Rect { x: fx, y: by, w: fw, h: bh, colour: [1.0, 1.0, 1.0, 0.85] });
        if let (Some((tex, w, h)), false) = (self.scan_count, self.scan_count_text.is_empty()) {
            let s = 0.6;
            let (cw, ch) = (w as f32 * s, h as f32 * s);
            out.push(Draw::Tex { x: (width - cw) / 2.0, y: by + bh + 8.0, w: cw, h: ch, tex, alpha: 0.76 });
        }
    }
}
