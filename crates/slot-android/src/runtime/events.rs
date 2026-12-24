//! What each Input does, other than keys (runtime/keys.rs): Engine::handle
//! sends them here.
use super::*;

impl Engine {
    /// The other player answered whether their cart may be sent.
    pub(super) fn on_link_peer_rom_consent(&mut self, choice: i32) {
        if let Some(starter) = self.link_starter.as_ref() {
            let decision = match choice {
                1 => crate::link::trusted::PeerPermission::AllowOnce,
                2 => crate::link::trusted::PeerPermission::Remember,
                _ => crate::link::trusted::PeerPermission::Reject,
            };
            starter.approve_peer_rom(decision);
            if choice != 1 && choice != 2 {
                self.cancel_link_discovery();
                self.fail_multiplayer("Link cancelled. The cartridge wasn't shared.",
                    LinkFail::Cancelled);
            }
        }
    }

    /// Wi-Fi for the link is up at `address`.
    pub(super) fn on_link_network_ready(&mut self, address: String) {
        if matches!(self.overlay, ShelfOverlay::Multiplayer) &&
            matches!(self.link_phase, LinkMenu::Working {..}) {
            let start = address.parse::<Ipv4Addr>()
                .map_err(|_| "Couldn't read this console's Wi-Fi address.".to_string())
                .and_then(|ip| {
                    let config = self.link_config()?;
                    let role = if self.link_role == LinkRow::Host {
                        LinkRole::Host
                    } else { LinkRole::Join };
                    LinkStarter::spawn(role, ip, config).map_err(|e| e.to_string())
                });
            match start {
                Ok(starter) => self.link_starter = Some(starter),
                Err(e) => self.fail_multiplayer(&e, LinkFail::Radio),
            }
        } else {
            LINK_NEEDS_MULTICAST.store(false, Ordering::Release);
        }
    }

    /// Wallpapers, themes or shaders changed on disk.
    pub(super) fn on_reload_visuals(&mut self) {
        // Triggered from Android SAF, applied on the GL thread only.
        let root = PATHS.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().map(|(root, _)| root.clone());
        if let Some(root) = root {
            self.custom_wallpaper_present = root.join("Wallpapers/user.png").is_file();
            // A freshly imported user.png shows at once, whatever was
            // picked, None included (Siham 2026-11-09). An image
            // imported for a shelf becomes that shelf's wallpaper.
            let stamp = user_wallpaper_stamp(&root);
            if let Some(shelf) = self.wallpaper_import.take() {
                // A collection's picture, imported under its name: the
                // collection shows it (saved with it, 3.5.0-rc3).
                let collection = shelf.checked_sub(COLLECTION_BASE)
                    .and_then(|slot| self.organization.collection(slot))
                    .map(|c| (c.id.clone(), crate::wallpaper::collection_file(&c.name)));
                if let Some((id, file)) = collection {
                    if root.join("Wallpapers").join(&file).is_file() {
                        self.open_organizer(serde_json::json!({"page": "native_edit", "notice": "",
                            "command": {"action": "wallpaper", "id": id, "mode": "file", "file": file}}));
                    }
                } else if let Some(file) = crate::wallpaper::for_shelf(&root, shelf) {
                    self.settings.set_shelf_wallpaper(shelf,
                        Some(crate::settings::WallpaperPick::File(file)));
                    self.persist_settings();
                }
            } else if stamp.is_some() && stamp != self.user_wallpaper_stamp {
                self.settings.wallpaper =
                    crate::settings::WallpaperPick::File("user.png".into());
                self.persist_settings();
            }
            self.user_wallpaper_stamp = stamp;
            // A deleted custom image falls back to Default only if
            // it was the current selection.
            if let crate::settings::WallpaperPick::File(name) = &self.settings.wallpaper {
                if !crate::wallpaper::list(&root).contains(name) {
                    self.settings.wallpaper = crate::settings::WallpaperPick::Default;
                    self.persist_settings();
                }
            }
            // A shelf whose image is gone shows General's again.
            let gone: Vec<String> = self.settings.wallpaper_shelves.iter()
                .filter(|(_, pick)| matches!(pick, crate::settings::WallpaperPick::File(name)
                    if !root.join("Wallpapers").join(name).is_file()))
                .map(|(key, _)| key.clone()).collect();
            if !gone.is_empty() {
                for key in gone { self.settings.wallpaper_shelves.remove(&key); }
                self.persist_settings();
            }
            self.reload_wallpaper(Some(&root));
            self.refresh_wallpaper_name();
            self.refresh_wallpaper_edit_face();
        }
    }

    /// An Android page opened over slot. closed.
    pub(super) fn on_external_close(&mut self) {
        // A ROM, BIOS or slot. folder chosen from Library: the shelf,
        // as before 2.4, so its scan shows (Siham 2026-11-16). A
        // cancelled picker keeps Library and its row (ExternalReturn).
        // Also after a picker slot. opened by itself (the ROM folder
        // a slot folder names), with nothing pending.
        self.external_pending = false;
        self.menu_held = None;
        self.menu_seen = 0;
        if matches!(self.overlay, ShelfOverlay::Library { .. }) {
            self.overlay = ShelfOverlay::None;
        }
    }

    /// Android paused slot.: every key and touch is let go.
    pub(super) fn on_reset_input(&mut self) {
        self.collection_picker = None;
        self.collection_edit = None;
        self.organizer_hold = None;
        self.shelves_back_hold=None;
        self.reset_time_controls();
        // Shelves open at rest stays open through a pause or a sleep
        // (Siham 2026-12-11); only what was under a finger goes.
        let keep_shelves = self.game.is_none() && !self.external_pending
            && matches!(self.overlay, ShelfOverlay::Shelves { .. }) && !self.shelves_grid.closing();
        self.shelves_grid.reset();
        self.menu_back_hold = None;
        self.menu_held = None;
        self.buttons = 0;
        self.unseen_presses = 0;
        self.held_releases = 0;
        // Nor of SELECT, the Hotkey Button or a controller's keys
        // (#138): a release lost while away left them held.
        self.select_physical = false;
        self.screen_hotkey_held = false;
        self.pad_held = Default::default();
        // Android won't tell the releases of keys held while away.
        self.buttons2 = 0;
        self.sticks = [[0; 4]; 2];
        self.unseen2 = 0;
        self.held_releases2 = 0;
        self.controls_listen = None;
        self.hk_mod_down = false;
        self.hk_releases.clear();
        self.menu_reveal_at = None;
        self.mode_down_at = None;
        self.mode_last_tap = None;
        self.home_launch_held = false;
        self.select_home_consumed = false;
        self.a_down_at = None;
        self.polaroids = None;
        // Android calls Reset onPause. Retain the *native menu* behind
        // Apps/Studio while the new Activity animates in, otherwise
        // the user briefly sees the cartridge carousel again. An
        // Internet host away sharing its code keeps its room screen.
        let sharing_room = matches!(self.overlay, ShelfOverlay::Multiplayer)
            && self.link_inet.keeps_room_in_background(self.link_phase);
        // Library > RomM closed by Android (Home, another app): its
        // page is left as with B, so the games downloading go to
        // the shelf one by one (they waited for a page shut long ago).
        if !self.external_pending && matches!(self.overlay, ShelfOverlay::Romm) {
            self.leave_romm(ShelfOverlay::None);
        }
        if !self.external_pending && !sharing_room && !keep_shelves {
            self.overlay = if self.game.as_ref().is_some_and(GameSession::requires_relaunch) {
                ShelfOverlay::GameMenu { row: 0 }
            } else { ShelfOverlay::None };
        }
        self.picker = None;
        self.disc_picker = None;
        for shelf in &mut self.shelves {
            shelf.release_hold();
        }
    }

    /// The app goes to the background: the game is saved and paused.
    pub(super) fn on_suspend(&mut self) {
        self.collection_picker = None;
        self.collection_edit = None;
        self.organizer_hold = None;
        self.cancel_link_discovery();
        self.stop_cart_share();
        if let Some(session) = self.game.as_mut() { session.end_multiplayer(); }
        self.hud.set_link(LinkBadge::Off);
        // Android can go to sleep while a linked game is fullscreen,
        // not just while its Multiplayer menu is visible. The peer
        // has now been disconnected and continuing in-game would
        // accidentally run a private Link core as SOLO. Always
        // resume through the safe Eject-to-solo menu in this case.
        if suspend_returns_to_eject_menu(
            self.game.as_ref().is_some_and(GameSession::requires_relaunch),
            matches!(self.overlay, ShelfOverlay::Multiplayer)) {
            self.overlay = ShelfOverlay::GameMenu { row: 0 };
            self.game_accum = 0.0;
        }
        if let Some(session) = self.game.as_mut() {
            if session.save(true) && !session.is_link_sandbox() {
                if let Some(uri) = self.requested_uri.as_deref() {
                    let core = session.core_kind().as_str();
                    let event = serde_json::json!({"uri": uri, "core": core}).to_string();
                    SAVE_SYNC.lock().unwrap_or_else(|e| e.into_inner()).push_back(event);
                }
            }
        }
        self.buttons = 0;
        AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// RG Rotate's lid closed or opened (`now`: at once, no animation).
    pub(super) fn on_lid_cover(&mut self, closed: bool, now: bool) {
        if closed == self.lid_covered { return; }
        self.lid_covered = closed;
        if closed {self.collection_picker=None;self.collection_edit=None;self.organizer_hold=None;}
        self.lid_title_started = None;
        // Animations are always on (Siham 2026-11-15).
        if now { self.lid_t = if closed { 1.0 } else { 0.0 }; }
        if self.game.is_some() { return; }
        // Shut over the Android game, slot. back for its cover: the cart
        // stays seated and Game Info counts Android's time; opened, the
        // game goes back to Android (step_android_lid).
        if self.android_handed {
            if closed {
                self.android_lid = true;
                if let Some(since) = self.android_since.take() {
                    self.play_time += since.elapsed().as_secs_f32();
                }
                crate::game::log_launch_timing("Rotate: lid closed over the Android game: its cover");
            }
            return;
        }
        if closed { self.shut_menus_for_lid(); }
        if closed {
            self.lid_ticks = 0;
            self.lid_shelf_index = self.shelves.get(self.active).map(|s| (self.active, s.index));
            // Drifting Shelf drifts on from the cart in view
                // (Siham 2026-11-15); Random Cart draws one.
            match self.settings.rotate_shelf_cover {
                2 => self.lid_random_cart(),
                1 => self.lid_last_played(),
                _ => {}
            }
        } else if let Some((active, index)) = self.lid_shelf_index.take() {
            // Drifting Shelf, Last Played, Random Cart: opened on the
            // cart shown while closed (Siham 2026-11-15). The clocks
            // and the black screen give the cart left before.
            if matches!(self.settings.rotate_shelf_cover, 0..=2) { return; }
            if active < self.shelves.len() && !self.shelves[active].carts.is_empty() {
                self.active = active;
                if index < self.shelves[active].carts.len() { self.shelves[active].select(index); }
            }
        }
    }

    /// One step of the lid's cover animation.
    /// The lid closed over a menu (beta 9): it shuts, so the cover shows
    /// and the shelf drifts; Shelves opens again with the lid
    /// (reopen_lid_shelves). Not a page waiting on Android, nor Multiplayer
    /// (its link goes as ever, at the sleep).
    fn shut_menus_for_lid(&mut self) {
        if self.external_pending { return; }
        self.picker = None;
        self.disc_picker = None;
        self.menu_held = None;
        self.menu_back_hold = None;
        self.shelves_back_hold = None;
        match self.overlay {
            ShelfOverlay::None | ShelfOverlay::Multiplayer => return,
            ShelfOverlay::Shelves { rack } => {
                self.lid_shelves = Some(rack);
                self.shelves_grid.end_edit();
                self.shelves_grid.reset();
                self.overlay = ShelfOverlay::None;
            }
            ShelfOverlay::Romm => self.leave_romm(ShelfOverlay::None),
            _ => self.overlay = ShelfOverlay::None,
        }
        crate::game::log_launch_timing("Rotate: lid closed over a menu: shut for the cover");
    }

    /// Every frame: the lid open again (its animation done) over the
    /// carousel it left, Shelves opens as it was.
    pub(super) fn reopen_lid_shelves(&mut self) {
        if self.lid_shelves.is_none() || self.lid_covered || self.lid_t > 0.0 { return; }
        let Some(rack) = self.lid_shelves.take() else { return };
        if self.game.is_some() || self.inserted || self.progress != 0.0 || self.external_pending
            || self.overlay != ShelfOverlay::None || self.settings.shelves_off { return; }
        self.open_shelves((rack >= COLLECTION_BASE) != (self.active >= COLLECTION_BASE));
    }

    pub(super) fn on_lid_step(&mut self) {
        if self.lid_covered && self.game.is_none() && !self.android_handed
            && matches!(self.overlay, ShelfOverlay::None) {
            match self.settings.rotate_shelf_cover {
                0 => if let Some(shelf) = self.shelves.get_mut(self.active) { shelf.right(); },
                2 => {
                    self.lid_ticks += 1;
                    // One a minute: ten of Android's 6 s steps.
                    if self.lid_ticks >= 10 { self.lid_ticks = 0; self.lid_random_cart(); }
                }
                _ => {}
            }
        }
    }

    /// Save and eject: the game is saved, the cart comes out.
    pub(super) fn on_exit_game(&mut self) {
        // A failed battery/RTC/auto-state write must not destroy the
        // only live emulator state. Keep gameplay and the save menu
        // available so a storage issue can be resolved and retried.
        let with_state = self.live_game_options().eject_save;
        let mut eject_save_took = None;
        let eject_saved = match self.game.as_mut() {
            Some(session) if session.runahead_rollback_failed() => {
                // The in-memory core may be from speculative time.
                // First Exit must NEVER persist it; require a second
                // explicit Exit to discard and reload from last disk
                // checkpoint. This branch has NO SAVE_SYNC event.
                if !session.confirm_rollback_discard() {
                    set_message("Save protected. Eject again to quit.".into());
                    self.overlay = ShelfOverlay::GameMenu { row: 0 };
                    self.game_accum = 0.0;
                    return;
                }
                crate::game::log_launch_timing(
                    "Unsafe Run-Ahead core discarded WITHOUT SRAM/state/RetroArch export");
                false
            }
            Some(session) => match {
                let save_at = Instant::now();
                let saved = session.save_for_eject_in_background(with_state);
                eject_save_took = Some(save_at.elapsed());
                saved
            } {
                Ok(saved) => {
                    if session.take_kept_flash_save() {
                        set_message("Save kept: this state has none.".into());
                    }
                    saved
                }
                Err(error) => {
                    crate::game::log_launch_timing(&format!(
                        "Save & Eject cancelled; core preserved: {error}"));
                    set_error_message("Couldn't save. Try Save and Eject again.", &error);
                    self.overlay = ShelfOverlay::GameMenu { row: 0 };
                    self.game_accum = 0.0;
                    return;
                }
            },
            None => false,
        };
        self.hud.set_link(LinkBadge::Off);
        self.cancel_link_discovery();
        self.link_identity = None;
        self.reset_time_controls();
        // A changed hotkey's Save and Eject (#139): its keys are let
        // go once the game is gone, where custom_hotkey no longer
        // runs, so nothing must stay held into the next game.
        self.hk_mod_down = false;
        self.hk_chorded = false;
        self.hk_forwarded = false;
        self.hk_releases.clear();
        self.pending_game = None; self.screen_ready = None;
        // Preserve the final video texture for the original 160ms CRT
        // power-off before the mechanical 450ms cartridge ejection.
        if self.game.is_some() {
            // The game's start notice leaves now, not once Android
            // sees the shelf again: it reappeared there (beta16.1).
            self.ra_popup.dismiss_launch();
            self.exiting_screen = true;
            crate::frame_watch::eject_started(eject_save_took);
            self.eject_hold_remaining = EJECT_HOLD_S;
            // The next input is most likely a scroll: keep the shelf
            // at full rate (no 4 Hz idle) for 3.2 s after the eject.
            self.last_cart_navigation = Instant::now();
        }
        // The reversed cart animation will emit the original eject sound.
        if self.progress > 0.0 || self.inserted { self.eject_sound_armed = true; }
        if let Some(session) = self.game.take() {
            // A durable checkpoint was verified BEFORE taking/drop-
            // ping the session. Never report a false success from a
            // battery error masked by an unrelated RTC/state write.
            let event = (eject_saved && !session.is_link_sandbox()).then(|| {
                self.requested_uri.as_deref().map(|uri| serde_json::json!(
                    {"uri": uri, "core": session.core_kind().as_str()}).to_string())
            }).flatten();
            // Unloaded first: a core that writes its own save as the
            // game closes (fake-08's cartdata) has written it when the
            // save is copied on.
            let mut session = session;
            let parts = session.take_save_parts();
            let drop_at = Instant::now();
            drop(session);
            crate::frame_watch::eject_detail(format!("{parts}{}core closed {}ms",
                if parts.is_empty() { "" } else { ", " }, drop_at.elapsed().as_millis()));
            // Once the state is on disk (a big one is written off
            // this thread: the eject doesn't wait for it).
            if crate::game::state_writes_pending() {
                *STATE_WRITTEN_FOR.lock().unwrap_or_else(|e| e.into_inner()) = self.requested_uri.clone();
            }
            crate::game::after_state_writes(move |written| match written {
                Ok(()) => if let Some(event) = event {
                    SAVE_SYNC.lock().unwrap_or_else(|e| e.into_inner()).push_back(event);
                },
                Err(error) => {
                    crate::game::log_launch_timing(&format!("Save & Eject's state not written: {error}"));
                    set_message("Couldn't save the game's state.".into());
                }
            });
        }
        PLAYING.store(false, Ordering::Release);
        SAMPLE_RATE.store(0, Ordering::Release);
        AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.buttons = 0;
        self.unseen_presses = 0;
        self.held_releases = 0;
        self.awaiting_game = false;
        self.inserted = false;
        self.overlay = ShelfOverlay::None;
        self.picker = None;
        self.disc_picker = None;
        self.a_down_at = None;
        self.home_launch_held = false;
        self.fresh_launch = false;
        self.mode_down_at = None;
        self.mode_last_tap = None;
        self.select_home_consumed = false;
        self.polaroids = None;
        self.requested_uri = None;
        self.prepared_rom = None;
        self.link_identity = None;
        self.link_mode_override = None;
        self.game_emulation = None;
        *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The app update's state, as SlotUpdater reports it.
    pub(super) fn on_update_status(&mut self, status: u8, installed: String, available: String, automatic: bool) {
        // A new download starts without a percentage until the first.
        if status == 3 && self.update_status != 3 { self.set_download_text(MENU_TEXT[114]); }
        self.update_status = status.min(5);
        self.update_auto = automatic;
        // Two selection rows regardless of update status.
        for (label, is_installed) in [(installed, true), (available, false)] {
            if label.is_empty() || !label.is_ascii() || label.len() > 48 {
                continue;
            }
            let face = quick_value_face(&label, true);
            let existing = if is_installed { self.update_installed_face }
                else { self.update_version_face };
            let tex = match existing {
                Some((tex,_,_)) => {
                    self.gpu.update_face(tex, &face);
                    tex
                }
                None => self.gpu.create_face(&face),
            };
            if is_installed {
                self.update_installed_face = Some((tex,face.w,face.h));
            } else {
                self.update_version_face = Some((tex,face.w,face.h));
            }
        }
    }

    /// The game could not start.
    pub(super) fn on_game_error(&mut self, uri: String, message: String) {
        if !self.inserted || !self.awaiting_game
            || self.requested_uri.as_deref() != Some(uri.as_str())
        {
            return;
        }
        // "say:" a sentence for the player as is; "quiet:" the player
        // chose not to play (B in a window): no message (beta38).
        if let Some(text) = message.strip_prefix("say:") {
            crate::game::log_launch_timing(&format!("Launch held: {text}"));
            set_message(text.to_string());
        } else if let Some(why) = message.strip_prefix("quiet:") {
            crate::game::log_launch_timing(&format!("Launch cancelled: {why}"));
        } else {
            set_error_message(game_error_text(&message), &message);
        }
        crate::frame_watch::cancel();
        self.awaiting_game = false;
        self.android_handed = false;
        self.android_powering = false;
        self.inserted = false;
        self.requested_uri = None;
        self.prepared_rom = None;
    }

    /// The Android game came back: its screen, still on, goes off once
    /// Android's transition is over, then its cart comes out, as after
    /// Save & Eject (frame_steps::step_android_screen). It shows the
    /// game's last picture when slot.'s service could take one, else black.
    pub(super) fn on_android_return(&mut self) {
        if !self.android_handed || self.android_back_at.is_some() { return; }
        let picture = ANDROID_PICTURE.lock().unwrap_or_else(|e| e.into_inner()).take();
        match picture {
            Some((pixels, width, height)) => {
                self.gpu.upload_game_sized(&pixels, (width, height));
                crate::game::log_launch_timing(&format!("Android game left, its picture {width}x{height}"));
            }
            None => crate::game::log_launch_timing("Android game left"),
        }
        self.overlay = ShelfOverlay::None;
        self.screen_power = 1.0;
        self.gpu.set_screen_power(1.0);
        self.android_back_at = Some(Instant::now());
    }
}
