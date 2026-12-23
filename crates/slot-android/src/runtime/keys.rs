//! Keys: what each one does where it is pressed. Engine::handle sends
//! every Input::Key here; the pages and overlays each have their own part.
use super::*;

/// B held this long in a menu goes back to the carousel, or the game.
pub(super) const MENU_BACK_HOLD: Duration = Duration::from_millis(450);

impl Engine {
    /// A key from Android (a keyboard code; controllers come through pad_key
    /// as the key they are mapped to).
    pub(super) fn key(&mut self, code: i32, pressed: bool) {
        // A Map or Detect waits for a controller's button (pad_key);
        // the slot. button cancels it.
        if self.controls_listen.is_some() {
            if pressed && code == crate::controls::MODE { self.controls_listen = None; }
            return;
        }
        // B held in a menu (Siham 2026-12-11): the press goes back as
        // ever; held on, tick_menu_back_hold goes the rest of the way.
        if code == 97 && pressed && self.overlay != ShelfOverlay::None
            && !matches!(self.overlay, ShelfOverlay::Shelves { .. }) {
            if self.menu_back_hold.is_none() { self.menu_back_hold = Some(Instant::now()); }
        } else if code == 97 || pressed {
            self.menu_back_hold = None;
        }
        // A key during the double-tap wait shows the game menu at once.
        if pressed && code != crate::controls::MODE && self.menu_reveal_at.take().is_some() {
            self.menu_seen = 0;
        }
        // Changed hotkeys have their own dispatcher; untouched ones
        // run through slot.'s original gestures below.
        // A key let go is let go (#138): changed hotkeys take their
        // releases below, which must not leave SELECT, or the
        // Hotkey Button on the Screen page, held for the session.
        if !pressed {
            if code == 109 { self.select_physical = false; }
            if code == self.controls.hotkeys.hotkey_button() { self.screen_hotkey_held = false; }
        }
        if self.game.is_none() && self.share_key(code, pressed) { return; }
        if self.collection_picker_key(code,pressed) || self.collection_edit_key(code,pressed) {return;}
        if self.organizer_button(code, pressed) { return; }
        if self.shelves_back_button(code,pressed) {return;}
        if self.game.is_some() && !self.controls.hotkeys.is_default()
            && self.custom_hotkey(code, pressed) { return; }
        if code == 109 { self.select_physical = pressed; }
        if self.select_slot_combo(code, pressed) { return; }
        // APPS moves sideways too, held as up and down.
        if matches!(code, 19 | 20) || (matches!(code, 21 | 22) && self.overlay == ShelfOverlay::Apps) {
            if !pressed {
                if self.menu_held.is_some_and(|(held,_,_)|held==code) {
                    self.menu_held=None;
                }
            } else if !self.menu_repeat_dispatch
                && !matches!(self.overlay,ShelfOverlay::None)
            {
                self.menu_held=Some((code,self.born.elapsed().as_millis() as u64+400,0));
            }
        } else if pressed && matches!(code,96|97|108) {
            self.menu_held=None;
        }
        if code == 110 {
            match select_home_action(
                pressed,
                self.select_down_at.is_some(),
                self.game.is_some(),
                matches!(self.overlay, ShelfOverlay::None | ShelfOverlay::GameMenu { .. }),
                &mut self.select_home_consumed,
            ) {
                SelectHomeAction::Swallow => return,
                SelectHomeAction::OpenLink => {
                    self.open_multiplayer_shortcut();
                    return;
                }
                SelectHomeAction::Pass => {}
            }
        }
        if code == 110 && matches!(self.overlay, ShelfOverlay::Multiplayer) {
            if !pressed {
                if matches!(self.link_phase, LinkMenu::Linked { opened: true, .. }) {
                    self.overlay = ShelfOverlay::None;
                } else if !matches!(self.link_phase, LinkMenu::Unplug { .. }) {
                    self.dismiss_link();
                }
            }
            return;
        }
        // KONKR's top-round controller key emits Linux BTN_MODE. Android
        // normally delivers that as KEYCODE_BUTTON_MODE (110); this is
        // separate from the system HOME launcher key.
        if code == 110 {
            // On the carousel ONLY, Home/MODE mirrors A's insert and
            // 400ms fresh-launch logic. Consumed releases never enter
            // the game menu or the system launcher.
            if self.home_launch_held {
                if !pressed {
                    self.home_launch_held = false;
                    if self.game.is_none() {
                        self.handle(Input::Key(96, false));
                    } else {
                        self.a_down_at = None;
                    }
                }
                return;
            }
            if pressed && self.game.is_none() && !self.inserted
                && matches!(self.overlay, ShelfOverlay::None)
                && self.shelves.get(self.active).is_some_and(|s| !s.carts.is_empty())
            {
                self.home_launch_held = true;
                self.handle(Input::Key(96, true));
                return;
            }
            // Second press of a double tap: Save States at once,
            // without waiting for the release.
            if pressed && self.game.is_some()
                && matches!(self.overlay, ShelfOverlay::GameMenu { .. })
                && self.mode_last_tap.is_some_and(|t| t.elapsed().as_millis() < DOUBLE_TAP_MS)
            {
                self.mode_last_tap = None;
                self.menu_reveal_at = None;
                self.states_from_menu = false;
                self.mode_double_press = true;
                self.open_polaroids();
                return;
            }
            if !pressed && self.mode_double_press {
                self.mode_double_press = false;
                return;
            }
            if pressed {
                if self.mode_down_at.is_none() {
                    self.mode_down_at = Some(Instant::now());
                }
            } else if let Some(since) = self.mode_down_at.take() {
                if since.elapsed().as_millis() >= 650 {
                    self.mode_last_tap = None;
                    if self.game.is_some() {
                        crate::game::log_launch_timing(&format!(
                            "Exit requested by MODE key release (rewind_held={})",
                            self.rewind_held));
                        self.handle(Input::Exit);
                    }
                } else {
                    self.slot_button_tap();
                }
                // START remains the ONLY menu key on the carousel.
            }
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::Multiplayer) {
            self.key_multiplayer_in_game(code, pressed);
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::States)
            && self.polaroids.as_ref().is_some_and(Polaroids::confirming) {
            self.key_state_delete_confirm(code, pressed);
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::States) {
            self.key_states(code, pressed);
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::Cheats { .. }) {
            if pressed { self.cheats_menu_key(code); }
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::GameMenu { .. }) {
            self.key_game_menu(code, pressed);
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::PauseSettings { .. }
            | ShelfOverlay::PauseScreenSettings { .. }
            | ShelfOverlay::PauseGameplaySettings { .. }
            | ShelfOverlay::PauseEmulationSettings { .. }
            | ShelfOverlay::LayoutPorts { game: true, .. }
            | ShelfOverlay::LayoutPort { game: true, .. }) {
            self.key_pause_settings(code, pressed);
            return;
        }

        if self.game.is_some() {
            self.key_game(code, pressed);
            return;
        }
        if matches!(self.overlay, ShelfOverlay::Shelves { .. }) && matches!(code, 104 | 105) {
            self.shelves_trigger(code, pressed);
            return;
        }
        if matches!(self.overlay, ShelfOverlay::Shelves { .. }) && !pressed && matches!(code, 21 | 22) {
            self.shelves_release(code);
            return;
        }
        if self.overlay != ShelfOverlay::None {
            self.key_shelf_overlay(code, pressed);
            return;
        }
        // L2 / R2 on the carousel: a tap shows the GBA Video shelf,
        // both held delete the game (Siham 2026-11-10).
        if matches!(code, 104 | 105) {
            if !self.inserted && self.progress == 0.0 { self.carousel_trigger(code, pressed); }
            return;
        }
        if pressed && self.key_carousel_press(code) {
            return;
        }
        if code == 96 && !pressed {
            if let Some(when) = self.a_down_at.take() {
                self.fresh_launch = when.elapsed().as_millis() >= 400;
            }
            return;
        }
        let ms = self.born.elapsed().as_millis() as u64;
        if !self.inserted && pressed && matches!(code,19..=22) {
            self.last_cart_navigation=Instant::now();
        }
        let shelf = &mut self.shelves[self.active];
        let before = shelf.index;
        match (code, pressed) {
            (21, true) if !self.inserted => shelf.hold_left(ms),
            (22, true) if !self.inserted => shelf.hold_right(ms),
            (21, false) => shelf.release_left(),
            (22, false) => shelf.release_right(),
            (19, true) if !self.inserted => shelf.hold_up(ms),
            (20, true) if !self.inserted => shelf.hold_down(ms),
            (19, false) => shelf.release_up(),
            (20, false) => shelf.release_down(),
            _ => {}
        }
        let jumped= !self.inserted && pressed && (code==19 || code==20)
            && shelf.index!=before;
        if jumped { self.show_selected_letter(); }
    }

    /// The link menu over a game.
    fn key_multiplayer_in_game(&mut self, code: i32, pressed: bool) {
        if pressed && self.internet_link_key(code) { return; }
        if pressed {
            match self.link_phase {
                LinkMenu::Pick(_) => match code {
                    109 if self.link_mode_switchable() => {
                        self.link_mode = self.link_mode.other();
                        self.link_mode_override = Some(self.link_mode);
                        // The actual gpSP option is applied by an
                        // atomic core reload before linking.
                    }
                    21 | 22 => {
                        self.link_role = if self.link_role == LinkRow::Host {
                            LinkRow::Join
                        } else { LinkRow::Host };
                        self.link_phase = LinkMenu::Pick(self.link_role);
                    }
                    96 => self.request_multiplayer_network(),
                    97 | 108 => {
                        self.cancel_link_discovery();
                        self.overlay = self.link_entry.back(
                            self.game.as_ref().is_some_and(GameSession::linked),
                            self.game.as_ref().is_some_and(GameSession::requires_relaunch));
                    }
                    _ => {}
                },
                LinkMenu::Working { .. } => {
                    if code == 97 || code == 108 { self.dismiss_link(); }
                }
                LinkMenu::Failed { .. } => {
                    if code == 96 || code == 97 || code == 108 { self.dismiss_link(); }
                }
                LinkMenu::Linked { opened: true, .. } => match code {
                    96 => {
                        // End Link is a virtual unplug, not a
                        // cartridge ejection. Solo save states and
                        // Polaroids become available ONLY after
                        // a verified one-GBA recovery + promotion.
                        match self.return_link_to_solo() {
                            Ok(()) => {
                                self.hud.set_link(LinkBadge::Off);
                                // The physical unplug animation is the success cue.
                                // No additional transient toast over gameplay.
                                self.show_unplug(ReleaseFrom::Seated);
                            }
                            Err(reason) => {
                                // Never continue in a stale Link
                                // core and never overwrite solo
                                // progress following recovery error.
                                self.link_recovery_failed("Couldn't return to solo. Your solo progress is safe.", &reason);
                            }
                        }
                    }
                    97 | 108 => self.overlay = self.link_entry.back(
                            self.game.as_ref().is_some_and(GameSession::linked),
                            self.game.as_ref().is_some_and(GameSession::requires_relaunch)),
                    _ => {}
                },
                LinkMenu::Linked { opened: false, .. } | LinkMenu::Unplug { .. } => {}
            }
        }
    }

    /// "Delete this state?" over Save States: only X deletes and B keeps.
    fn key_state_delete_confirm(&mut self, code: i32, pressed: bool) {
        // Original Slot 1.8: while "Delete this state?" shows,
        // only X deletes and B keeps; every other key is ignored.
        if pressed {
            match code {
                99 => self.delete_selected_polaroid(),
                97 => {
                    if let Some(p) = self.polaroids.as_mut() { p.keep(); }
                    self.update_polaroid_title();
                }
                _ => {}
            }
        }
    }

    /// Save States over a game.
    fn key_states(&mut self, code: i32, pressed: bool) {
        if pressed {
            match code {
                21 => {
                    if let Some(p) = self.polaroids.as_mut() { p.left(); }
                    self.update_polaroid_title();
                }
                22 => {
                    if let Some(p) = self.polaroids.as_mut() { p.right(); }
                    self.update_polaroid_title();
                }
                96 => {
                    if let (Some(game),Some(p))=(self.game.as_mut(),self.polaroids.as_ref()) {
                        if let Some(entry)=p.selected() {
                            if let Err(err)=game.load_manual(&entry.stamp) {
                                set_error_message("Couldn't load this save state.", &err);
                            }
                        }
                    }
                    self.overlay=ShelfOverlay::None;
                }
                100 => { // Y asks before deleting one Slot history entry.
                    if self.polaroids.as_mut().is_some_and(Polaroids::ask_delete) {
                        self.update_polaroid_title();
                    }
                }
                99 => { // X: original Slot's 30-second undo.
                    let undone=self.game.as_mut().map(|game|
                        (game.core_kind().as_str(), game.undo_manual()));
                    match undone {
                        Some((core, Ok(Some(stamp)))) => self.forget_polaroid(core, &stamp),
                        Some((_, Err(err))) => set_message(err),
                        _ => {}
                    }
                    self.overlay=ShelfOverlay::None;
                }
                // Back where Save States was opened from.
                97=>self.overlay=if self.states_from_menu {
                    ShelfOverlay::GameMenu {
                        row: self.game_menu_rows().iter()
                            .position(|item| *item==PauseRow::States).unwrap_or(0),
                    }
                } else { ShelfOverlay::None },
                _=>{}
            }
        }
    }

    /// The game menu.
    fn key_game_menu(&mut self, code: i32, pressed: bool) {
        if pressed {
            let linked = self.game.as_ref().is_some_and(GameSession::linked);
            let relaunch = self.game.as_ref().is_some_and(GameSession::requires_relaunch);
            if let ShelfOverlay::GameMenu { row } = self.overlay {
                match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::GameMenu {
                        row: move_menu_row(row, code, self.game_menu_rows().len(), self.menu_repeat_dispatch),
                    },
                    96 => match self.game_menu_rows().get(row).copied() {
                        Some(PauseRow::SaveEject) => self.handle(Input::Exit),
                        Some(PauseRow::Resume) => self.overlay = ShelfOverlay::None,
                        Some(PauseRow::States) if !linked && !relaunch => {
                            self.states_from_menu=true;
                            self.open_polaroids();
                        }
                        Some(PauseRow::DiscSwap) if !linked && !relaunch => {
                            if let Some(game) = self.game.as_mut() {
                                let count = game.disc_count();
                                if let Some(next) = crate::disc_swap::next_disc_index(game.disc_index(), count, true) {
                                    match game.swap_disc(next) {
                                        Ok(()) => {
                                            let msg = match game.disc_label(next) {
                                                Some(label) if !label.trim().is_empty() =>
                                                    format!("Disc {} of {} inserted ({})", next + 1, count, label.trim()),
                                                _ => format!("Disc {} inserted", next + 1),
                                            };
                                            set_message(msg);
                                            self.overlay = ShelfOverlay::None;
                                        }
                                        Err(err) => set_error_message("Couldn't swap disc.", &err),
                                    }
                                }
                            }
                        }
                        Some(PauseRow::Multiplayer) => {
                            self.link_entry = LinkEntry::GameMenu;
                            if linked {
                                // Show existing connected adapter, never unplug
                                // when merely opening the Multiplayer menu.
                                self.link_phase = LinkMenu::Linked {
                                    role: self.link_role,
                                    worked: self.link_worked_at,
                                    since: self.link_millis(), opened: true,
                                };
                                self.overlay = ShelfOverlay::Multiplayer;
                            } else { self.enter_multiplayer_menu(); }
                        },
                        Some(PauseRow::Cheats) if !linked && !relaunch => self.open_cheats(),
                        Some(PauseRow::Settings) if !relaunch =>
                            self.overlay = ShelfOverlay::PauseSettings { row: 0 },
                        _ => {}
                    },
                    21 | 22 if !linked && !relaunch
                        && self.game_menu_rows().get(row).copied() == Some(PauseRow::DiscSwap) =>
                    {
                        if let Some(game) = self.game.as_mut() {
                            let count = game.disc_count();
                            if let Some(next) = crate::disc_swap::next_disc_index(game.disc_index(), count, code != 21) {
                                match game.swap_disc(next) {
                                    Ok(()) => {
                                        let msg = match game.disc_label(next) {
                                            Some(label) if !label.trim().is_empty() =>
                                                format!("Disc {} of {} inserted ({})", next + 1, count, label.trim()),
                                            _ => format!("Disc {} inserted", next + 1),
                                        };
                                        set_message(msg);
                                    }
                                    Err(err) => set_error_message("Couldn't swap disc.", &err),
                                }
                            }
                        }
                    }
                    97 => if !relaunch {
                        self.overlay = ShelfOverlay::None
                    } else { set_message("Eject the cartridge to play solo.".into()); },
                    _ => {}
                }
            }
        }
    }

    /// The settings pages opened from the game menu.
    fn key_pause_settings(&mut self, code: i32, pressed: bool) {
        // The Screen hotkey (Hotkey + Y) again on the Screen
        // page: the slot slides down and the game resumes.
        let hotkey = self.controls.hotkeys.hotkey_button();
        if code == hotkey { self.screen_hotkey_held = pressed; }
        if pressed && self.screen_hotkey_held && code != hotkey && !self.screen_closing
            && matches!(self.overlay, ShelfOverlay::PauseScreenSettings { .. })
            && self.controls.hotkeys.action_for(true, code, false)
                == Some(crate::controls::Action::Screen) {
            self.screen_direct = true;
            self.screen_closing = true;
            return;
        }
        if pressed {
            match self.overlay {
                ShelfOverlay::LayoutPorts { .. } | ShelfOverlay::LayoutPort { .. } =>
                    self.controls_menu_key(code),
                ShelfOverlay::PauseSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::PauseSettings {
                        row: move_menu_row(row, code, self.pause_settings_rows().len(), self.menu_repeat_dispatch),
                    },
                    96 => {
                        let linked=self.game.as_ref().is_some_and(GameSession::linked);
                        self.overlay=match row {
                            0 => ShelfOverlay::PauseScreenSettings { row: 0 },
                            1 if linked => ShelfOverlay::PauseEmulationSettings { row: 0 },
                            1 if !linked => ShelfOverlay::PauseGameplaySettings { row: 0 },
                            2 if !linked => ShelfOverlay::PauseEmulationSettings { row: 0 },
                            3 if !linked => Self::layout_entry(self.current_cart_platform(), true),
                            4 if !linked => {self.reset_game_emulation();
                                ShelfOverlay::PauseSettings { row }},
                            _ => ShelfOverlay::PauseSettings { row },
                        };
                    },
                    97 => self.overlay = ShelfOverlay::GameMenu {
                        row: self.game_menu_rows()
                            .iter().position(|item| *item==PauseRow::Settings).unwrap_or(0),
                    },
                    _ => {}
                },
                ShelfOverlay::PauseScreenSettings { row } => match code {
                    // The slot is sliding down on the way out.
                    _ if self.screen_closing => {}
                    // L1 / R1: the picture one size up / down, for
                    // every system (the game doesn't get them here).
                    102 | 103 => if self.screen_page_sizes() {
                        self.step_screen_size(code == 102);
                    },
                    19 | 20 => self.overlay = ShelfOverlay::PauseScreenSettings {
                        row: move_menu_row(row,code,self.pause_screen_page_rows().len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 => if let Some(key)=self.pause_screen_page_key(row) {
                        self.change_game_screen_or_gameplay(key,code==22);
                        // Shader keys can switch the core's own GBA Color.
                        // (Frame Blending acts between frames: a
                        // still picture can't show it.)
                        // The 3.0 systems' picture options too
                        // (Siham 2026-11-22): seen in the pause.
                        if matches!(key, 0..=3 | 21..=24 | 66..=69)
                            || Self::previewed_extra(key) {
                            // A Game Boy palette shows only once
                            // the game draws again (key 3).
                            self.redraw_paused_game(key == 3);
                        }
                    },
                    // Back: the slot slides down, then Settings.
                    97 => self.screen_closing = true,
                    _ => {}
                },
                ShelfOverlay::PauseGameplaySettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::PauseGameplaySettings {
                        row: move_menu_row(row,code,self.pause_gameplay().1.len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 => if let Some(&key) = self.pause_gameplay().1.get(row) {
                        self.change_game_screen_or_gameplay(key,code==22)
                    },
                    97 => self.overlay = ShelfOverlay::PauseSettings { row: 1 },
                    _ => {}
                },
                ShelfOverlay::PauseEmulationSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::PauseEmulationSettings {
                        row: move_menu_row(row, code, self.pause_emulation_rows().len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 => match self.pause_emulation().1.get(row).copied() {
                        Some(MOTION_KEY) => self.change_game_motion(code == 22),
                        Some(SUN_KEY) => self.change_game_sun(code == 22),
                        Some(key) => self.change_game_emulation(key, code == 22),
                        None => {}
                    },
                    97 => self.overlay = ShelfOverlay::PauseSettings {
                        row: if self.game.as_ref().is_some_and(GameSession::linked) { 1 } else { 2 },
                    },
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// A game on screen, no menu over it.
    fn key_game(&mut self, code: i32, pressed: bool) {
        // Defer SELECT to reserve chord handling, as in upstream Gestures.
        if code == 109 {
            if pressed {
                self.select_down_at = Some(Instant::now());
                self.select_chorded = false;
                self.select_forwarded = false;
                self.select_tap_frames = 0;
                self.buttons &= !ButtonMask::SELECT;
            } else {
                if self.select_down_at.take().is_some() && !self.select_chorded {
                    if self.select_forwarded {
                        self.buttons &= !ButtonMask::SELECT;
                    } else {
                        self.buttons |= ButtonMask::SELECT;
                        self.select_tap_frames = SELECT_TAP_FRAMES;
                    }
                } else { self.buttons &= !ButtonMask::SELECT; }
                self.select_chorded = false;
                self.select_forwarded = false;
            }
            return;
        }
        if self.handle_select_chord(code, pressed) { return; }
        if pressed && self.select_down_at.is_some() && !self.select_chorded {
            self.select_forwarded = true;
            self.buttons |= ButtonMask::SELECT;
        }
        // Linked frames are ordered by both players. Never allow
        // local time travel or accelerated single-player frames.
        if self.game.as_ref().is_some_and(GameSession::linked)
            && (code == 104 || code == 105) { return; }
        // L3 opens PokeDaisy's quick menu, as in its own app.
        if code == 106 && self.pokedaisy_running() {
            if pressed { self.buttons |= ButtonMask::L3; }
            else { self.buttons &= !ButtonMask::L3; }
            return;
        }
        // Stick clicks (L3 / R3) set Boktai's sun, as in mGBA.
        if code == 106 || code == 107 {
            if pressed && self.game.as_ref().is_some_and(GameSession::solar) {
                self.nudge_sun(code == 107);
            } else if pressed && self.game.as_ref().is_some_and(GameSession::motion) {
                self.nudge_motion(code == 107);
            }
            return;
        }
        if code == 104 && self.current_cart_platform() != Platform::Psx {
            self.rewind_key(pressed);
            return;
        }
        if code == 105 && self.current_cart_platform() != Platform::Psx {
            self.fast_forward_key(pressed);
            return;
        }
        // GB/GBC: L1 = one size up, R1 = one size down
        // (Integer, Original Ratio, Stretch).
        // On GBA the shoulder buttons remain owned by the core.
        // SELECT+shoulder save/load is handled below and takes priority.
        // SNES and Mega Drive games use L/R themselves.
        // Systems > Controls can give L1/R1 another shortcut, or
        // make them buttons (then they reach the game below).
        // C / Z (six-button pads) take the same shortcuts.
        let cz_key = code == 98 || code == 101;
        // PokeDaisy: L1 / R1 are its companion's tabs (and the
        // GBA's shoulders); its views are SELECT + Up / Down.
        let pokedaisy_shoulder = !cz_key && self.pokedaisy_running();
        if self.buttons & ButtonMask::SELECT == 0 && !pokedaisy_shoulder
            && (code == 102 || code == 103 || cz_key) {
            use crate::controls::ShoulderRole as Role;
            let platform = self.current_cart_platform();
            let session = self.game.as_ref();
            let role = match session {
                Some(game) if game.has_layouts() =>
                    if cz_key { game.cz_role() } else { game.shoulder_role() },
                _ if !cz_key && !matches!(platform, Platform::Gba | Platform::Snes | Platform::Md | Platform::Psx) =>
                    Some(Role::ScreenSize),
                _ => None,
            };
            let linked = session.is_some_and(GameSession::linked);
            let first = code == 102 || code == 98;
            let shortcut = match role {
                Some(Role::ScreenSize) => Some(0),
                // A Link never loads or saves a state on its own.
                Some(Role::States) if linked => Some(-1),
                // L1 loads and R1 saves; C saves and Z loads.
                Some(Role::States) => Some(if first != cz_key { 102 } else { 103 }),
                Some(Role::Shader) => Some(if first { 97 } else { 96 }),
                Some(Role::Palette) => Some(if first { 104 } else { 105 }),
                _ => None,
            };
            if let Some(shortcut) = shortcut {
                if pressed {
                    match shortcut {
                        0 => self.step_screen_size(first),
                        -1 => {}
                        other => self.shortcut(other),
                    }
                }
                return;
            }
        }
        let mask = controls_for(self.current_cart_platform(), code);
        if pressed {
            self.buttons |= mask;
            self.unseen_presses |= mask;
            self.held_releases &= !mask;
        } else if self.unseen_presses & mask != 0 {
            self.held_releases |= mask;
        } else {
            self.buttons &= !mask;
        }
    }

    /// A page over the shelf (settings, Shelves, the organizer...).
    fn key_shelf_overlay(&mut self, code: i32, pressed: bool) {
        if pressed {
            match self.overlay {
                ShelfOverlay::Shelves { .. } => self.shelves_key(code),
                ShelfOverlay::Menu { row } => match code {
                    19 | 20 | 102 | 103 => {
                        self.overlay = ShelfOverlay::Menu { row: move_menu_row(row, code, 6, self.menu_repeat_dispatch) };
                    }
                    // Debounce taps while Apps, Studio or RA is opening.
                    96 if !self.external_pending => {
                        self.overlay = match row {
                            0 => ShelfOverlay::Library { row: 0 },
                            // Cart Studio's library page.
                            1 => if self.open_cart_library() { ShelfOverlay::CartLibrary }
                                else { ShelfOverlay::Menu { row } },
                            // RetroAchievements: slot.'s own page (beta15);
                            // its sign-in and dashboard stay Android's.
                            // Signed out, straight to the sign-in window,
                            // as before that page (Siham 2026-12-06).
                            2 if organizer_ui::RA_PAGE.lock().unwrap_or_else(|e| e.into_inner())
                                .as_ref().is_some_and(|ra| ra.user.is_empty()) => {
                                UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(3);
                                self.external_pending = true;
                                ShelfOverlay::Menu { row }
                            },
                            2 => {
                                UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(92);
                                self.org_stack.clear();
                                self.org_return = ShelfOverlay::Menu { row };
                                self.org_page = organizer_ui::OrgPage::Ra;
                                self.menu_opened = Instant::now();
                                ShelfOverlay::Organizer { row: 0 }
                            },
                            // slot.'s own page (3.5.0).
                            3 => { self.open_apps(); ShelfOverlay::Apps },
                            4 => ShelfOverlay::Settings { row: 0 },
                            _ => {
                                self.prepare_about();
                                ShelfOverlay::About { row: 0 }
                            },
                        };
                    }
                    97 | 108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::Library { row } => match code {
                    19 | 20 | 102 | 103 => {
                        let n = LIBRARY_ROWS.len();
                        let next = move_menu_row(row, code, n, self.menu_repeat_dispatch);
                        self.overlay = ShelfOverlay::Library { row: next };
                    }
                    96 if row == LIBRARY_SAVES_ROW =>
                        self.overlay = ShelfOverlay::SavesStates { row: 0 },
                    // RomM, after Saves & States (Siham 2026-11-16).
                    96 if row == LIBRARY_ROMM_ROW && !self.external_pending => self.open_romm(),
                    // slot. Folder: slot.'s own page, its place and
                    // the lists it shares (beta16).
                    96 if row == LIBRARY_SLOT_ROW && !self.external_pending =>
                        self.open_organizer_page(organizer_ui::OrgPage::Folder,
                            ShelfOverlay::Library { row: LIBRARY_SLOT_ROW }),
                    96 if !self.external_pending => if let Some(action) = match row {
                        // ROM, BIOS, Refresh.
                        1 => Some(1),
                        2 => Some(4),
                        5 => Some(2),
                        _ => None,
                    } {
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner())
                            .push_back(action);
                        // Keep Library and its row behind the Android picker:
                        // both selection and cancellation send ExternalReturn.
                        // Refresh has no picker and shows its scan on the shelf.
                        if action == 2 { self.overlay = ShelfOverlay::None; }
                        else {
                            if action == 91 {
                                *ORGANIZER_TARGET.lock().unwrap_or_else(|e| e.into_inner()) =
                                    Some(serde_json::json!({"page":"home"}).to_string());
                            }
                            self.external_pending = true;
                        }
                    },
                    97 => self.overlay = ShelfOverlay::Menu { row: 0 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::SavesStates { row } => match code {
                    19 | 20 | 102 | 103 => {
                        let next = move_menu_row(row, code, SAVES_ROWS.len(), self.menu_repeat_dispatch);
                        self.overlay = ShelfOverlay::SavesStates { row: next };
                    }
                    // Identical left/right + A toggle to Settings.
                    // Keep the selected row and refresh value in place.
                    21 | 22 | 96 if row == SAVES_SHARE_ROW => {
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(17);
                    }
                    21 | 22 | 96 if row == SAVES_ROMM_ROW => {
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(71);
                    }
                    21 | 22 | 96 if row == SAVES_STATES_ROW => {
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(72);
                    }
                    96 if row < SAVES_SHARE_ROW && !self.external_pending => {
                        // SRAM root, State root.
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner())
                            .push_back(if row == 0 { 5 } else { 6 });
                        self.external_pending = true;
                    }
                    97 => self.overlay = ShelfOverlay::Library { row: LIBRARY_SAVES_ROW },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::ControlsSettings { .. } | ShelfOverlay::ControlsPort { .. }
                | ShelfOverlay::LayoutPorts { .. } | ShelfOverlay::LayoutPort { .. }
                | ShelfOverlay::Hotkeys { .. } =>
                    self.controls_menu_key(code),
                ShelfOverlay::CartStudio => self.cart_studio_key(code),
                ShelfOverlay::CartLibrary => self.cart_library_key(code),
                ShelfOverlay::Apps => self.apps_key(code),
                ShelfOverlay::Romm => self.romm_key(code),
                ShelfOverlay::Organizer { .. } => self.organizer_key(code),
                ShelfOverlay::Settings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::Settings {
                        row: move_menu_row(row, code, settings_rows().len(), self.menu_repeat_dispatch),
                    },
                    96 => match settings_rows().get(row).copied() {
                        Some(81) => self.overlay = ShelfOverlay::GeneralSettings { row: 0 },
                        Some(117) => self.overlay = ShelfOverlay::ScreenSettings { row: 0 },
                        Some(33) => self.overlay = ShelfOverlay::GameplaySettings { row: 0 },
                        Some(49) => self.overlay = ShelfOverlay::EmulationSettings { row: 0 },
                        Some(125) => self.overlay = ShelfOverlay::ControlsSettings { row: 0 },
                        Some(146) => self.overlay = ShelfOverlay::RotateSettings { row: 0 },
                        _ => return,
                    },
                    97 => self.overlay = ShelfOverlay::Menu { row: 4 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::GeneralSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::GeneralSettings {
                        row: move_menu_row(row, code, self.general_rows().len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 | 96 => {
                        self.cycle_general_row(row,code!=21,code==96);
                    },
                    97 => self.overlay = ShelfOverlay::Settings { row: 0 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::WallpaperSettings { row } => {
                    // Its rows; a row past the end (an older
                    // page) comes back onto it.
                    let count = self.wallpaper_rows().0.len();
                    let row = row.min(count - 1);
                    match code {
                        19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::WallpaperSettings {
                            row: move_menu_row(row, code, count, self.menu_repeat_dispatch),
                        },
                        21 | 22 | 96 => self.cycle_wallpaper_row(row, code != 21, code == 96),
                        97 => self.overlay = ShelfOverlay::GeneralSettings { row: INTERFACE_WALLPAPER_ROW },
                        108 => self.overlay = ShelfOverlay::None,
                        _ => {}
                    }
                },
                ShelfOverlay::InterfaceSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::InterfaceSettings {
                        row: move_menu_row(row, code, interface_rows().0.len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 | 96 => {
                        if let Some(&key) = interface_rows().1.get(row) {
                            self.change_setting(key, code != 21);
                        }
                    },
                    97 => self.overlay = ShelfOverlay::GeneralSettings { row: INTERFACE_STATUS_ROW },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::RotateSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::RotateSettings {
                        row: move_menu_row(row, code, ROTATE_ROWS.len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 | 96 => match ROTATE_KEYS.get(row).copied() {
                        // Android's own page grants the right; slot. gives it back,
                        // asked first, on the arrows as on A (Siham 2026-11-15).
                        Some(85) => UI_ACTION.lock().unwrap_or_else(|e| e.into_inner())
                            .push_back(match ROTATE_SLEEP_STATE.load(Ordering::Acquire) {
                                1 => 61, 2 => 62, _ => 60 }),
                        Some(key) => self.change_setting(key, code != 21),
                        None => {}
                    },
                    97 => self.overlay = ShelfOverlay::Settings {
                        row: settings_rows().iter().position(|&r| r == 146).unwrap_or(0),
                    },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::ScreenSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::ScreenSettings {
                        row: move_menu_row(row.min(self.shelf_systems().len().saturating_sub(1)), code,
                            self.shelf_systems().len(), self.menu_repeat_dispatch),
                    },
                    96 => {
                        let systems=self.shelf_systems();
                        if let Some(&platform)=systems.get(row.min(systems.len().saturating_sub(1))) {
                            self.load_default_cores();
                            self.system_settings_return=None;
                            self.refresh_custom_overlays();
                            self.overlay=ShelfOverlay::ScreenSystemSettings {platform,row:0};
                        }
                    },
                    97 => self.overlay = ShelfOverlay::Settings { row: 1 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::ScreenSystemSettings { platform,row } => match code {
                    19 | 20 | 102 | 103 => self.overlay=ShelfOverlay::ScreenSystemSettings {
                        platform,row:move_menu_row(row,code,self.page_rows(platform).len(), self.menu_repeat_dispatch),
                    },
                    // Android's two rows of Android's own settings: the MODE
                    // service turned on there (◀▶ or A) or off here (◀▶);
                    // the Home app chosen there (A only).
                    21 | 22 | 96 if platform.external() && !self.external_pending => {
                        let mode_on = ANDROID_STATUS.load(Ordering::Acquire) & 1 != 0;
                        let action = match self.page_keys(platform).get(row).copied() {
                            Some(crate::settings::ANDROID_MODE_KEY) if mode_on && code != 96 => {
                                ANDROID_STATUS.fetch_and(!1, Ordering::AcqRel);
                                UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(ANDROID_MODE_OFF_ACTION);
                                None
                            }
                            Some(crate::settings::ANDROID_MODE_KEY) => Some(ANDROID_MODE_ACTION),
                            Some(crate::settings::ANDROID_HOME_KEY) if code == 96 => Some(ANDROID_HOME_ACTION),
                            Some(crate::settings::ANDROID_HOME_KEY) => None,
                            Some(key) => { self.change_setting(key, code != 21); None }
                            None => None,
                        };
                        if let Some(action) = action {
                            UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(action);
                            self.external_pending = true;
                        }
                    }
                    96 if !platform.external() && row+1==self.page_rows(platform).len() =>
                        self.overlay=Self::layout_entry(platform, false),
                    21 | 22 | 96 => if let Some(key)=self.page_keys(platform).get(row).copied()
                        .filter(|key| *key!=usize::MAX) {
                        self.change_setting(key,code!=21);
                    },
                    97 => self.overlay=self.system_settings_return.take().unwrap_or(ShelfOverlay::ScreenSettings {
                        row:self.shelf_systems().iter().position(|p|*p==platform).unwrap_or(0),
                    }),
                    108 => { self.system_settings_return=None; self.overlay=ShelfOverlay::None; }
                    _=>{}
                },
                ShelfOverlay::EmulationSettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::EmulationSettings {
                        row: move_menu_row(row, code, 3, self.menu_repeat_dispatch),
                    },
                    21 | 22 => self.change_setting(row + 10, code == 22),
                    97 => self.overlay = ShelfOverlay::Settings { row: 3 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::GameplaySettings { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::GameplaySettings {
                        row: move_menu_row(row, code, GAMEPLAY_KEYS.len(), self.menu_repeat_dispatch),
                    },
                    21 | 22 => self.change_setting(GAMEPLAY_KEYS[row], code == 22),
                    97 => self.overlay = ShelfOverlay::Settings { row: 2 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::About { row } => match code {
                    19 | 20 | 102 | 103 => self.overlay = ShelfOverlay::About {
                        row: move_menu_row(row, code, 2, self.menu_repeat_dispatch),
                    },
                    96 => {
                        let action = if row == 0 {
                            about_primary_action(self.update_status)
                        } else { 22 };
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner())
                            .push_back(action);
                    },
                    21 | 22 if row == 1 =>
                        UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(22),
                    // X: slot.'s logs saved to a file (#107).
                    99 => UI_ACTION.lock().unwrap_or_else(|e| e.into_inner())
                        .push_back(EXPORT_LOGS_ACTION),
                    97 => self.overlay = ShelfOverlay::Menu { row: 5 },
                    108 => self.overlay = ShelfOverlay::None,
                    _ => {}
                },
                ShelfOverlay::Core => {
                    if self.disc_picker.is_some() {
                        self.disc_picker_key(code);
                    } else {
                        let now = self.born.elapsed().as_millis() as u64;
                        // A pak board's PokeDaisy chip sits over mGBA's.
                        let column = self.picker_three.is_some_and(|t| t.socket.is_none());
                        if let Some(picker) = self.picker.as_mut() {
                            match code {
                                21 | 22 => {
                                    let press = if code == 21 { Press::Left } else { Press::Right };
                                    // A chip that stays on its one core: say why.
                                    let to = if code == 21 { picker.left() } else { picker.right() };
                                    if picker.press(press, now) == crate::core_picker::Outcome::Refused
                                        && !picker.allows(to) {
                                        if let Some(only) = picker.only_core() {
                                            set_message(crate::core_picker::refusal_message(only));
                                        }
                                    }
                                }
                                19 if column => { picker.press(Press::To(0), now); }
                                20 if column => { picker.press(Press::To(1), now); }
                                96 => self.seat_core_picker(),
                                97 | 109 => { picker.press(Press::Back, now); }
                                _ => {}
                            }
                        }
                    }
                },
                ShelfOverlay::GameMenu { .. } | ShelfOverlay::Multiplayer |
                ShelfOverlay::PauseSettings { .. } | ShelfOverlay::PauseScreenSettings { .. } |
                ShelfOverlay::PauseGameplaySettings { .. } | ShelfOverlay::PauseEmulationSettings { .. } |
                ShelfOverlay::States | ShelfOverlay::Cheats { .. } | ShelfOverlay::None => {}
            }
        }
    }

    /// A key pressed on the carousel. True when it was taken and nothing else
    /// should see it.
    /// B held MENU_BACK_HOLD in a menu: B again, page by page, until the
    /// carousel, or the game from its menu. Each page's own B, so each
    /// leaves as it would (a game that must be relaunched keeps its menu).
    /// Stops where B no longer changes the page.
    pub(super) fn tick_menu_back_hold(&mut self) {
        let Some(at) = self.menu_back_hold else { return };
        if at.elapsed() < MENU_BACK_HOLD { return; }
        self.menu_back_hold = None;
        if self.lid_covered || self.external_pending || self.controls_listen.is_some()
            || self.link_inet.entry.is_some() || self.studio.as_ref().is_some_and(|s| s.typing()) { return; }
        for _ in 0..16 {
            let before = self.overlay;
            if before == ShelfOverlay::None || matches!(before, ShelfOverlay::Shelves { .. }) { break; }
            self.key(97, true);
            self.key(97, false);
            self.menu_back_hold = None;
            if self.overlay == before { break; }
        }
    }

    pub(super) fn key_carousel_press(&mut self, code: i32) -> bool {
        match code {
            // X: Cart Studio on its release, the cart shared when held
            // (organizer_button); with no cart to hold, nothing.
            99 if !self.inserted && !self.shelves[self.active].carts.is_empty() => {
                self.open_cart_studio();
                return true;
            }
            // Original Slot v1.7: Y silently toggles the star.
            // All per-ROM settings remain in Pause -> Settings.
            100 if !self.inserted => {
                self.toggle_favorite();
                return true;
            }
            108 if !self.inserted => {
                self.shelves[self.active].release_hold();
                self.overlay = ShelfOverlay::Menu { row: 0 };
                return true;
            }
            // An Android game has no core to choose.
            109 if !self.inserted && self.selected_rom_uri()
                .is_some_and(|uri| crate::library::android_package(&uri).is_some()) => return true,
            109 if !self.inserted && !self.shelves[self.active].carts.is_empty() => {
                self.open_core_picker();
                return true;
            }
            102 | 103 if !self.inserted => {
                let delta = if code == 102 { -1 } else { 1 };
                // An empty platform is never a visible stop.
                let next = self.next_shelf(self.active, delta);
                if next != self.active {
                    self.shelves[self.active].release_hold();
                    self.active = next;
                    self.remember_shelf_group();
                    self.progress = 0.0;
                    self.letter_shown_at = None;
                    self.platform_shown_at = Some(Instant::now());
                    self.last_cart_navigation = Instant::now();
                }
                return true;
            }
            96 if !self.inserted && self.shelves[self.active].carts.is_empty() => {
                self.refusal = Some(slot_ui::Refusal::started(
                    self.born.elapsed().as_millis() as u64));
                return true;
            }
            96 if !self.inserted && ROMS_MISSING.load(Ordering::Acquire) => {
                self.refusal = Some(slot_ui::Refusal::started(
                    self.born.elapsed().as_millis() as u64));
                set_message("Insert the SD card".into());
                return true;
            }
            96 if !self.inserted && !self.shelves[self.active].carts.is_empty()
                && self.selected_test_cart() => {
                // A 3.0 test cart goes in and stays seated: no
                // core to start yet (3.0.0-cartes1).
                self.inserted = true;
                self.prepared_rom = None;
                self.pending_game = None; self.screen_ready = None;
                self.insert_started = Some(Instant::now());
                self.a_down_at = self.insert_started;
                self.fresh_launch = false;
                set_message("No core yet for this test cart.".into());
                return true;
            }
            // Splore without PICO-8 in the BIOS folder (taken out since): say so.
            96 if !self.inserted && self.shelves[self.active].carts
                .get(self.shelves[self.active].index)
                .is_some_and(|cart| core_selection::is_splore(&cart.rom.to_string_lossy()))
                && !PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                    .is_some_and(|(storage, _)| crate::pico8::installed(storage)) => {
                set_message(crate::pico8::MISSING.to_string());
            }
            // A cart received with a save: which save it starts with, first.
            96 if !self.inserted && !self.shelves[self.active].carts.is_empty()
                && self.share_choice_needed() => {
                self.ask_share_choice();
                return true;
            }
            96 if !self.inserted && !self.shelves[self.active].carts.is_empty() => {
                let pressed = Instant::now();
                self.load_selected_emulation();
                let profile_ms = pressed.elapsed().as_millis();
                self.inserted = true;
                // A launch owns the CPU: the disk fill waits.
                self.cart_render.stop_filling();
                // A frame of 1.3 s when A was pressed (3.4.0-beta6 journal,
                // the card busy with a PICO-8 state): which part, if again.
                if pressed.elapsed().as_millis() > 50 {
                    crate::game::log_launch_timing(&format!(
                        "Insert held the screen: game settings read {profile_ms}ms, fill stopped {}ms",
                        pressed.elapsed().as_millis() - profile_ms));
                }
                let selected = &self.shelves[self.active].carts[self.shelves[self.active].index];
                let uri = selected.rom.to_string_lossy();
                            self.prepared_rom = None;
                self.pending_game = None; self.screen_ready = None;
                self.insert_started = Some(Instant::now());
                crate::frame_watch::insert_started();
                self.a_down_at = self.insert_started;
                self.fresh_launch = false;
                self.android_handed = false;
                // An Android game: asked of Android once the cart is
                // seated (frame_steps::open_core_during_insert).
                if crate::library::android_package(&uri).is_some() {
                    self.requested_uri = Some(uri.into_owned());
                    self.awaiting_game = true;
                    return true;
                }
                // ROM files, and Splore (no file: Android hands the
                // core a stand-in, MainActivity.loadGameFromSaf).
                if uri.starts_with("content://") || core_selection::is_splore(&uri) {
                    let uri = uri.into_owned();
                    let platform = selected.platform;
                    *LAUNCH_CORE.lock().unwrap_or_else(|e| e.into_inner()) =
                        PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                            .map(|(storage, _)| (uri.clone(),
                                core_selection::selected_for(storage, &uri, platform)));
                    self.requested_uri = Some(uri.clone());
                    self.awaiting_game = true;
                    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(uri);
                }
                return true;
            }
            97 if !self.inserted && self.progress <= 0.0 && !self.settings.shelves_off
                && self.triggers.hold.is_none() && self.triggers.ejecting.is_none()
                && !self.lid_covered && self.lid_t <= 0.0 => {
                self.open_shelves(false);
                return true;
            }
            97 => {
                if self.inserted && self.progress > 0.0 {
                    self.eject_sound_armed = true;
                }
                if self.inserted { crate::frame_watch::cancel(); }
                self.inserted = false;
                self.a_down_at = None;
                self.fresh_launch = false;
                self.awaiting_game = false;
                self.android_handed = false;
                self.android_powering = false;
                self.android_back_at = None;
                self.screen_power = 0.0;
                self.prepared_rom = None;
                self.pending_game = None; self.screen_ready = None;
                self.requested_uri = None;
                            *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return true;
            }
            _ => {}
        }
        false
    }
}
