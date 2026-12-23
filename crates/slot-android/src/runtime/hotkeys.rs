//! The slot. button and SELECT chords, shortcuts, rewind and fast forward.
use super::*;

impl Engine {
    pub(super) fn reset_time_controls(&mut self) {
        self.ff_held = false;
        self.ff_latched = false;
        self.ff_last_release = None;
        self.rewind_held = false;
        self.rewind_accum = 0.0;
        self.game_accum = 0.0;
        self.select_down_at = None;
        self.select_home_consumed = false;
        self.select_chorded = false;
        self.select_forwarded = false;
        self.select_tap_frames = 0;
        self.chord_releases = 0;
        self.hud.set_ff(FfState::Off);
        self.hud.release_rewind();
        AUDIO_SPEED_PERMILLE.store(1000, Ordering::Release);
        clear_rumble();
    }

    /// A short press of the slot. button in game: the game menu, or the
    /// Polaroids when it follows another press within 360 ms.
    pub(super) fn slot_button_tap(&mut self) {
        if self.game.as_ref().is_some_and(GameSession::requires_relaunch) {
            self.mode_last_tap = None;
            self.overlay = ShelfOverlay::GameMenu { row: 0 };
            set_message("Press A, then reinsert to play solo.".into());
        } else if self.game.is_some() {
            let is_double=self.mode_last_tap.take()
                .is_some_and(|t|t.elapsed().as_millis()<360);
            self.buttons=0;
            self.game_accum=0.0;
            AUDIO.lock().unwrap_or_else(|e|e.into_inner()).clear();
            self.reset_time_controls();
            clear_rumble();
            if is_double {
                self.menu_reveal_at=None;
                self.states_from_menu=false;
                self.open_polaroids();
            } else {
                self.mode_last_tap=Some(Instant::now());
                // Opening: show the menu only once a second tap (Save
                // States) can no longer come. The game is paused already.
                if matches!(self.overlay, ShelfOverlay::None) {
                    self.menu_reveal_at=Some(Instant::now()+Duration::from_millis(MENU_REVEAL_MS));
                }
                self.overlay=match self.overlay {
                    ShelfOverlay::GameMenu { .. }
                    | ShelfOverlay::PauseSettings { .. }
                    | ShelfOverlay::PauseScreenSettings { .. }
                    | ShelfOverlay::PauseGameplaySettings { .. }
                    | ShelfOverlay::PauseEmulationSettings { .. }
                    | ShelfOverlay::LayoutPorts { game: true, .. }
                    | ShelfOverlay::LayoutPort { game: true, .. }
                    | ShelfOverlay::Cheats { .. }
                    | ShelfOverlay::States => ShelfOverlay::None,
                    _=>ShelfOverlay::GameMenu {row:0},
                };
            }
        }
    }

    /// The slot. button on any handheld, in game: SELECT+X is a short press
    /// (game menu, twice for the Polaroids) and SELECT+START ejects at once
    /// (save and eject). Both keys' releases are consumed too.
    pub(super) fn select_slot_combo(&mut self, code: i32, pressed: bool) -> bool {
        let bit = match code { 99 => 1u8, 108 => 2, _ => return false };
        if !pressed {
            if self.combo_releases & bit == 0 { return false; }
            self.combo_releases &= !bit;
            return true;
        }
        if !self.select_physical || self.game.is_none()
            || !matches!(self.overlay, ShelfOverlay::None | ShelfOverlay::GameMenu { .. }) {
            return false;
        }
        // A+B+START+SELECT is the Game Boy soft reset: leave it to the game.
        if code == 108 && self.buttons & (ButtonMask::A | ButtonMask::B) != 0 {
            return false;
        }
        self.combo_releases |= bit;
        // SELECT belongs to the gesture, never to the game.
        self.select_chorded = true;
        self.select_forwarded = false;
        self.select_tap_frames = 0;
        self.buttons &= !ButtonMask::SELECT;
        if code == 99 {
            self.slot_button_tap();
        } else {
            self.mode_last_tap = None;
            self.mode_down_at = None;
            crate::game::log_launch_timing("Exit requested by SELECT+START");
            self.handle(Input::Exit);
        }
        true
    }

    // Upstream slot-input gestures: SELECT chords have priority over game input.
    // Distinct release bits avoid leaking A/B/shoulder releases into libretro.
    pub(super) fn handle_select_chord(&mut self, code: i32, pressed: bool) -> bool {
        let bit = select_chord_bit(code);
        if !pressed && bit != 0 && self.chord_releases & bit != 0 {
            self.chord_releases &= !bit;
            // On PlayStation 1, SELECT + L2 / R2 drive held Rewind and Fast
            // Forward so bare L2 / R2 remain available as PS1 shoulder buttons.
            if self.current_cart_platform() == Platform::Psx {
                if code == 104 { self.rewind_key(false); }
                else if code == 105 { self.fast_forward_key(false); }
            }
            return true;
        }
        if !pressed || bit == 0 || self.select_down_at.is_none() { return false; }
        self.chord_releases |= bit;
        self.select_chorded = true;
        self.select_tap_frames = 0;
        self.select_forwarded = false;
        self.buttons &= !ButtonMask::SELECT;
        if self.current_cart_platform() == Platform::Psx && matches!(code, 104 | 105) {
            if !self.game.as_ref().is_some_and(GameSession::linked) {
                if code == 104 { self.rewind_key(true); }
                else { self.fast_forward_key(true); }
            }
            return true;
        }
        // SELECT + Y: the Screen page (Color Correction is on it).
        if code == 100 { self.open_screen_shortcut(); } else { self.shortcut(code); }
        true
    }

    /// Hotkey + Y: the in-game Screen page straight from the game, the slot
    /// rising with it; Back or slot. sends it down and the game resumes
    /// (Siham 2026-11-06).
    pub(super) fn open_screen_shortcut(&mut self) {
        let Some(game) = self.game.as_ref() else { return };
        if game.requires_relaunch() || !matches!(self.overlay, ShelfOverlay::None) { return; }
        self.buttons = 0;
        self.game_accum = 0.0;
        AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.reset_time_controls();
        clear_rumble();
        self.menu_reveal_at = None;
        self.mode_last_tap = None;
        self.footer = 0.0;
        self.screen_closing = false;
        self.screen_direct = true;
        // Its Hotkey Button is still down: Y again closes the page.
        self.screen_hotkey_held = true;
        self.overlay = ShelfOverlay::PauseScreenSettings { row: 0 };
    }

    /// The SELECT + button shortcuts, also played by L1/R1 when a system's
    /// Controls give them a shortcut (Load / Save, Shader, Palette).
    pub(super) fn shortcut(&mut self, code: i32) {
        let time = self.born.elapsed().as_millis() as u64;
        match code {
            96 | 97 => {
                let platform = self.current_cart_platform();
                let key = if platform == Platform::Gba { 0 } else {
                    crate::settings::Settings::home_shader_key(platform).unwrap_or(1)
                };
                if self.game.is_some() {
                    self.change_game_screen_or_gameplay(key,code == 96);
                } else { self.change_setting(key,code == 96); }
                let shader = self.game_shader();
                self.apply_game_look();
                // One of the player's own: its name.
                if let Some(name) = self.game_custom_shader_name() {
                    let label = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
                    let face = slot_ui::shader_toast_face(label);
                    if let Some(tex) = self.hud.toast_texture(Toast::ShaderCustom) {
                        self.gpu.update_face(tex, &face);
                        self.hud.toast(Toast::ShaderCustom, time);
                    } else { set_message(format!("Shader: {label}")); }
                    return;
                }
                self.hud.toast(match shader {
                    crate::settings::Shader::Off => Toast::ShaderOff,
                    crate::settings::Shader::Lcd3x => Toast::ShaderLcd3x,
                    crate::settings::Shader::Grid => Toast::ShaderGrid,
                    crate::settings::Shader::Dot => Toast::ShaderDot,
                    crate::settings::Shader::Simpletex => Toast::ShaderSimpletex,
                     crate::settings::Shader::LcdGridV2 => Toast::ShaderLcdGridV2,
                     crate::settings::Shader::LcdGridV2Gba => Toast::ShaderLcdGridV2Gba,
                     crate::settings::Shader::ZfastLcd => Toast::ShaderZfastLcd,
                     crate::settings::Shader::Lcd1x => Toast::ShaderLcd1x,
                     crate::settings::Shader::SimpletexGba => Toast::ShaderSimpletexGba,
                     crate::settings::Shader::Agb001 => Toast::ShaderAgb001,
                     crate::settings::Shader::Ags001 => Toast::ShaderAgs001,
                     crate::settings::Shader::SharpBilinear => Toast::ShaderSharpBilinear,
                     crate::settings::Shader::ZfastCrt => Toast::ShaderZfastCrt,
                     crate::settings::Shader::CrtGdvTrinitron => Toast::ShaderCrtGdv,
                     crate::settings::Shader::CrtGeomDeluxe => Toast::ShaderCrtGeomDeluxe,
                     crate::settings::Shader::CrtPi => Toast::ShaderCrtPi,
                     crate::settings::Shader::Fakelottes => Toast::ShaderFakelottes,
                     crate::settings::Shader::CrtAperture => Toast::ShaderCrtAperture,
                     crate::settings::Shader::DotMatrix => Toast::ShaderDotMatrix,
                     crate::settings::Shader::CrtEasymode => Toast::ShaderCrtEasymode,
                     crate::settings::Shader::CrtHyllian => Toast::ShaderCrtHyllian,
                     crate::settings::Shader::Sabr => Toast::ShaderSabr,
                     crate::settings::Shader::SuperEagle => Toast::ShaderSuperEagle,
                     crate::settings::Shader::XbrLv2 => Toast::ShaderXbrLv2,
                     crate::settings::Shader::DotMatrixColor => Toast::ShaderDotMatrixColor,
                     crate::settings::Shader::CrtRoyale => Toast::ShaderCrtRoyale,
                }, time);
            }
            100 => {
                let platform=self.current_cart_platform();
                // Game Boy colours are the palette's: nothing to correct.
                if platform==Platform::Gb {return;}
                if self.game_settings().look_shader(platform).includes_gba_color() {
                    set_message("This shader already corrects color.".into());
                    return;
                }
                if self.game.is_some() {
                    self.change_game_screen_or_gameplay(2,true);
                } else {
                    // Global shortcut should toggle the selected platform,
                    // not the old GBA-only compatibility setting.
                    let key=match platform {
                        Platform::Gba=>22, Platform::Gbc=>23, Platform::Gb=>24,
                        _=>return,
                    };
                    self.change_setting(key,true);
                }
                self.hud.toast(if self.game_settings().colour_for(platform) {
                    Toast::ColourOn
                } else { Toast::ColourOff }, time);
            }
            102 => {
                if let Some(game) = self.game.as_mut() {
                    match game.load_latest() {
                        Ok(()) => self.hud.toast(Toast::StateLoaded, time),
                        Err(err) => set_error_message("Couldn't load this save state.", &err),
                    }
                }
            }
            103 => {
                if let Some(game) = self.game.as_mut() {
                    match game.save_manual() {
                        Ok(stamp) => {
                            self.hud.toast(Toast::StateSaved, time);
                            if let Some(uri) = self.requested_uri.as_deref() {
                                let core = game.core_kind().as_str();
                                let event = serde_json::json!({
                                    "uri": uri, "core": core, "manual_stamp": stamp
                                }).to_string();
                                SAVE_SYNC.lock().unwrap_or_else(|e| e.into_inner())
                                    .push_back(event);
                            }
                        }
                        Err(err) => set_error_message("State saved, but not copied to your folder.", &err),
                    }
                }
            }
            // SELECT + Up / Down: one screen size up / down on every system.
            19 | 20 => self.step_screen_size(code == 19),
            // SELECT + Left / Right: Run-Ahead OFF, 1 FRAME, 2 FRAMES.
            21 | 22 => {
                let frames = |s: &Self| s.game_emulation
                    .map_or(s.settings.run_ahead_frames, |p| p.run_ahead_frames);
                let before = frames(self);
                self.change_game_emulation(12, code == 22);
                let after = frames(self);
                if after != before {
                    self.hud.toast(match after {
                        1 => Toast::RunAhead1, 2 => Toast::RunAhead2, _ => Toast::RunAheadOff,
                    }, time);
                }
            }
            // Boktai's sun, like L3 / R3, for handhelds without stick clicks.
            104 | 105 if self.game.as_ref().is_some_and(GameSession::solar) => {
                self.nudge_sun(code == 105);
            }
            // A tilt or gyro game's sensitivity, on the same keys.
            104 | 105 if self.game.as_ref().is_some_and(GameSession::motion) => {
                self.nudge_motion(code == 105);
            }
            // The WonderSwan's and the Pokemon mini's palettes, as the Game
            // Boy's (Siham 2026-11-22). A colour WonderSwan game has none.
            104 | 105 if matches!(self.current_cart_platform(), Platform::Ws | Platform::Pokemini)
                && self.game.as_ref().is_some_and(|g| !g.linked())
                && !(self.current_cart_platform() == Platform::Ws
                    && self.game.as_ref().is_some_and(|g| crate::game::colour_cart(Platform::Ws, g.rom_path()))) => {
                    let platform = self.current_cart_platform();
                    let (key, first) = if platform == Platform::Ws {
                        (crate::settings::WS_PALETTE_KEY, 0u8)
                    } else {
                        (crate::settings::POKEMINI_PALETTE_KEY, 4)
                    };
                    // This game's palette, as the Screen page's row (2026-11-22).
                    self.change_game_screen_or_gameplay(key, code == 105);
                    let view = self.game_settings();
                    let at = if platform == Platform::Ws { view.ws_palette } else { view.pokemini_palette };
                    self.hud.toast(Toast::OwnPalette(first + at), time);
                }
            // Also valid for GB-compatible .gbc ROMs (CGB flag bit 7 unset).
            104 | 105 if self.game_settings().gb_palettes
                && self.game.as_ref().is_some_and(|g| g.can_change_gb_palette()) => {
                    let index = if code == 105 {
                        (self.settings.gb_palette + 1) % slot_store::GbPalette::COUNT as u8
                    } else {
                        let count = slot_store::GbPalette::COUNT as u8;
                        (self.settings.gb_palette + count - 1) % count
                    };
                    self.settings.gb_palette = index;
                    if let Some(game) = self.game.as_mut() {
                        game.set_gb_palette(self.settings.palette_name());
                    }
                    let palette = slot_store::GbPalette::all().nth(index as usize)
                        .unwrap_or(slot_store::GbPalette::DEFAULT);
                    self.hud.toast(Toast::Palette(palette), time);
                    self.persist_settings();
                }
            _ => {}
        }
    }

    /// SELECT + slot. (or its hotkey): the Multiplayer screen over the game.
    pub(super) fn open_multiplayer_shortcut(&mut self) {
        // The SELECT+HOME gesture belongs to Slot, not to
        // libretro or Android's normal HOME handler.
        self.select_down_at = None;
        self.select_chorded = true;
        self.select_forwarded = false;
        self.select_tap_frames = 0;
        self.buttons = 0;
        self.mode_down_at = None;
        self.mode_last_tap = None;
        self.game_accum = 0.0;
        if self.game.as_ref().is_some_and(GameSession::linked) {
            self.link_entry = LinkEntry::Shortcut;
            // Upstream SELECT+MENU reopens the animated
            // linked adapter and A=End Link / B=Back.
            self.link_phase = LinkMenu::Linked {
                role: self.link_role,
                worked: self.link_worked_at,
                since: self.link_millis(),
                opened: true,
            };
            self.overlay = ShelfOverlay::Multiplayer;
        } else if self.multiplayer_offered() {
            self.enter_multiplayer_menu();
            if matches!(self.overlay, ShelfOverlay::Multiplayer) {
                self.link_entry = LinkEntry::Shortcut;
            }
        }
    }

    /// Rewind's key (L2 by default) held or released.
    pub(super) fn rewind_key(&mut self, pressed: bool) {
        if !self.live_game_options().rewind { return; }
        if pressed && self.game.as_ref().is_some_and(|g| !crate::game::core_supports_rewind(g.core_kind())) {
            return;
        }
        if pressed {
            self.rewind_held = true;
            self.rewind_accum = 0.0;
            self.ff_held = false;
            self.ff_latched = false;
            self.ff_last_release = None;
            self.hud.set_ff(FfState::Off);
            AUDIO_SPEED_PERMILLE.store(1000, Ordering::Release);
            AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        } else {
            self.rewind_held = false;
            self.rewind_accum = 0.0;
            self.game_accum = 0.0;
            self.hud.release_rewind();
            AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    /// Fast Forward's key (R2 by default): held, or double-tapped to lock.
    pub(super) fn fast_forward_key(&mut self, pressed: bool) {
        // Fast Forward Off (original Slot 1.8.1): R2 does nothing.
        if pressed && self.live_game_options().ff_speed == 0 { return; }
        if pressed {
            if self.ff_latched {
                self.ff_latched = false;
                self.ff_held = false;
                self.ff_last_release = None;
            } else {
                let double = self.ff_last_release.take().is_some_and(
                    |at| at.elapsed().as_millis() <= FF_DOUBLE_TAP_MS);
                self.ff_latched = double;
                self.ff_held = true;
            }
            self.rewind_held = false;
            self.hud.release_rewind();
            AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        } else if self.ff_held {
            self.ff_held = false;
            self.ff_last_release = Some(Instant::now());
        }
        AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        AUDIO_SPEED_PERMILLE.store(
            if self.ff_latched || self.ff_held {
                // MAX: Android stretches sound up to 6x at most.
                i32::from(self.live_game_options().ff_speed.min(6)) * 1000
            } else { 1000 },
            Ordering::Release);
        self.hud.set_ff(match (self.ff_latched, self.ff_held) {
            (true, _) => FfState::Latched,
            (false, true) => FfState::Held,
            (false, false) => FfState::Off,
        });
    }
}
