//! A game's picture and play: video mode, shaders, bezels and overlays,
//! PokeDaisy's views, the emulation options, sun and motion.
use super::*;

impl Engine {
    /// The selected cart is a GBA Video one (game code M...).
    pub(super) fn playing_video(&self) -> bool {
        self.shelves[self.active].carts.get(self.shelves[self.active].index)
            .is_some_and(carousel_delete::is_gba_video)
    }

    /// The global Settings the selected cart starts from: a GBA Video
    /// cart's own Screen in place of the GBA one.
    pub(super) fn cart_globals(&self) -> crate::settings::Settings {
        if self.playing_video() { return self.settings.as_gba_video(); }
        let mut globals = self.settings.clone();
        if self.pokedaisy_running() { globals.apply_pokedaisy_defaults(self.current_cart_platform()); }
        globals
    }

    /// The cart played is an American release: (USA) or (U) in its name,
    /// or a TurboGrafx-16 folder.
    pub(super) fn american_cart(&self) -> bool {
        self.shelves[self.active].carts.get(self.shelves[self.active].index)
            .is_some_and(|cart| video_mode::american_name(&cart.stem)
                || cart.rom.to_string_lossy().to_ascii_lowercase().contains("tg16"))
    }

    pub(super) fn current_cart_platform(&self) -> Platform {
        self.shelves[self.active].carts
            .get(self.shelves[self.active].index)
            .map_or(Platform::Gba, |cart| cart.platform)
    }

    /// Distinct screen ratios for the actual game, including vertical
    /// WonderSwan / Lynx games and a home console's changing resolution.
    pub(super) fn game_screen_modes(&self) -> video_mode::ModeChoices {
        let (platform, panel) = (self.current_cart_platform(), panel_size());
        // The native 3:2 GBA canvas already draws one full-screen picture.
        if platform == Platform::Gba && !fitted_canvas() {
            return video_mode::ModeChoices { integer_ratio: true, ratio_stretch: true };
        }
        match self.game.as_ref() {
            Some(session) if !platform.handheld() && session.display_aspect().is_finite()
                && session.display_aspect() > 0.0 && session.frame_size().0 > 0
                && session.frame_size().1 > 0 => video_mode::home_mode_choices(platform,
                    session.display_aspect(), session.frame_size(), self.game_square(), panel),
            _ => video_mode::mode_choices(platform, panel),
        }
    }

    /// The screen [session]'s game starts with: its screen size, chosen
    /// once from the core's first geometry (later frame changes update the
    /// fit, not the size), PokeDaisy's view and Intro. Reads the game's
    /// files.
    pub(super) fn screen_settings(&self, session: &GameSession) -> ScreenReady {
        let name = self.shelves[self.active].carts
            .get(self.shelves[self.active].index)
            .map_or("", |cart| cart.stem.as_str());
        let platform = self.current_cart_platform();
        let square = video_mode::square_game(platform, panel_size(), session.square_listed());
        let frame = video_mode::launch_frame(platform, session.frame_size(), square, session.fps < 55.0);
        let paths = PATHS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let root = paths.as_ref().map(|(root, _)| root.as_path());
        let mode = match root {
            None => video_mode::game_default_mode(platform, panel_size(), square, frame)
                .at_launch(platform, panel_size()),
            Some(root) => video_mode::video_mode_for(root, name, platform, panel_size(), square, frame),
        };
        let source = root.map_or("auto", |root| video_mode::video_mode_source(root, name, platform));
        let view = root.map_or_else(Default::default, |root| crate::pokedaisy_view::view_for(root, name));
        let intro = root.is_none_or(|root| crate::pokedaisy_view::intro_expands(root, name));
        ScreenReady { mode, source, frame, square, view, intro }
    }

    /// While the cart is seated (3.2 perf): the coming game's screen
    /// settings are read, and its shader compiled and its pictures (paper,
    /// dot matrix) loaded, so its screen goes on without that work. Nothing
    /// is applied: the screen still goes on as before (apply_video_geometry).
    pub(super) fn ready_coming_screen(&mut self) {
        if self.screen_ready.is_some() { return; }
        let Some(session) = self.pending_game.as_ref() else { return };
        let started = Instant::now();
        let ready = self.screen_settings(session);
        let pokedaisy = session.core_kind() == Core::PokeDaisy;
        let effect = self.game_effect_for(ready.mode, pokedaisy);
        let lcd = if pokedaisy { crate::settings::POKEDAISY_LCD_EFFECT }
            else { self.game_lcd_effect(self.current_cart_platform()) };
        self.screen_ready = Some(ready);
        use slot_gfx::ScreenEffect as E;
        if matches!(effect, E::Simpletex | E::SimpletexGba) && !self.gpu.has_paper() {
            if let Some((size, rgba)) = shader_texture(PAPER_PNG) { self.gpu.set_paper(size, &rgba); }
        }
        if matches!(effect, E::DotMatrix | E::DotMatrixColour) && !self.gpu.has_dot_background() {
            if let Some((size, rgba)) = shader_texture(DOT_MATRIX_PNG) { self.gpu.set_dot_background(size, &rgba); }
        }
        let shader_at = Instant::now();
        self.gpu.prepare_screen_effect(effect, lcd.gpu());
        crate::game::log_launch_timing(&format!(
            "Coming screen ready while seated: {}ms ({effect:?}, shader {}ms)",
            started.elapsed().as_millis(), shader_at.elapsed().as_millis()));
    }

    pub(super) fn apply_video_geometry(&mut self) {
        let platform = self.current_cart_platform();
        self.gpu.set_game_bounds(None);
        let custom = self.game_custom_overlay();
        self.custom_shown = custom.as_ref().map(|e| (e.id(), e.hole));
        if let Some(entry) = custom {
            self.place_in_custom_overlay(platform, entry.hole);
            return;
        }
        if let Some(frame) = self.game.as_ref()
            .filter(|session| session.core_kind() == Core::PokeDaisy)
            .map(GameSession::frame_size) {
            // PokeDaisy draws its own canvas at the panel's shape (EXPAND,
            // the companion): the whole screen, no bezel.
            self.gpu.set_picture(slot_gfx::WHOLE_TEXTURE);
            self.gpu.set_game_source_rect(slot_gfx::WHOLE_TEXTURE);
            self.gpu.set_game_fit(video_mode::pokedaisy_fit(self.pokedaisy_view, platform,
                self.video_mode, frame));
            self.gpu.set_game_top(false);
            self.apply_game_look();
            return;
        }
        if !platform.handheld() {
            let aspect = self.game.as_ref().map_or(4.0 / 3.0, GameSession::display_aspect);
            self.gpu.set_picture(slot_gfx::WHOLE_TEXTURE);
            self.gpu.set_game_source_rect(slot_gfx::WHOLE_TEXTURE);
            let frame = self.game.as_ref().map_or((256, 224), GameSession::frame_size);
            self.gpu.set_game_fit(video_mode::home_fit(platform, self.video_mode, aspect,
                frame, self.game_square()));
            self.gpu.set_game_top(self.picture_top);
            self.apply_game_look();
            return;
        }
        self.gpu.set_game_fit(slot_gfx::Fit::Canvas);
        let (w, h) = platform.picture();
        let x = (slot_gfx::SRC_W - w) as f32 / (2 * slot_gfx::SRC_W) as f32;
        let y = (slot_gfx::SRC_H - h) as f32 / (2 * slot_gfx::SRC_H) as f32;
        let x2 = 1.0 - x;
        let y2 = 1.0 - y;
        self.gpu.set_picture([x, y, x2, y2]);
        if fitted_canvas() {
            // Off the 3:2 KONKR each size is laid out on the real panel.
            let panel = panel_size();
            let [px, py, pw, ph] = video_mode::picture_rect(platform, self.video_mode, panel);
            let py = if self.picture_top { 0.0 } else { py };
            let (sx, sy) = (slot_gfx::out_w() as f32 / panel.0 as f32,
                OUT_H as f32 / panel.1 as f32);
            self.gpu.set_game_area([px * sx, py * sy, pw * sx, ph * sy]);
            self.gpu.set_game_source_rect(video_mode::picture_source(platform));
        } else {
            self.gpu.set_game_area(slot_gfx::default_area());
            self.gpu.set_game_source_rect(video_mode::source_rect(platform, self.video_mode));
        }
        self.apply_game_look();
    }

    /// The picture in a player's overlay hole (a share of the screen), at
    /// its Screen Size there, against the top or bottom the hole touches.
    pub(super) fn place_in_custom_overlay(&mut self, platform: Platform, hole: [f32; 4]) {
        let align = crate::custom_overlay::align(hole);
        self.picture_top = false;
        if !platform.handheld() {
            let aspect = self.game.as_ref().map_or(4.0 / 3.0, GameSession::display_aspect);
            self.gpu.set_picture(slot_gfx::WHOLE_TEXTURE);
            self.gpu.set_game_source_rect(slot_gfx::WHOLE_TEXTURE);
            let frame = self.game.as_ref().map_or((256, 224), GameSession::frame_size);
            self.gpu.set_game_fit(video_mode::home_fit(platform, self.video_mode, aspect,
                frame, self.game_square()));
            self.gpu.set_game_top(false);
            self.gpu.set_game_bounds(Some((hole, align)));
            self.apply_game_look();
            return;
        }
        self.gpu.set_game_fit(slot_gfx::Fit::Canvas);
        let (w, h) = platform.picture();
        let x = (slot_gfx::SRC_W - w) as f32 / (2 * slot_gfx::SRC_W) as f32;
        let y = (slot_gfx::SRC_H - h) as f32 / (2 * slot_gfx::SRC_H) as f32;
        self.gpu.set_picture([x, y, 1.0 - x, 1.0 - y]);
        let panel = panel_size();
        let (pw, ph) = (panel.0 as f32, panel.1 as f32);
        let [hx, hy, hw, hh] = [hole[0] * pw, hole[1] * ph, hole[2] * pw, hole[3] * ph];
        let room = (hw.round().max(1.0) as u32, hh.round().max(1.0) as u32);
        let [_, _, mut dw, mut dh] = video_mode::picture_rect(platform, self.video_mode, room);
        // Never cut inside a hole: too big a whole multiple takes its shape.
        if dw > hw + 0.5 || dh > hh + 0.5 {
            let [_, _, aw, ah] = video_mode::picture_rect(platform, VideoMode::Aspect, room);
            (dw, dh) = (aw, ah);
        }
        let px = (hx + (hw - dw) / 2.0).floor();
        let py = match align {
            slot_gfx::Align::Top => hy,
            slot_gfx::Align::Middle => (hy + (hh - dh) / 2.0).floor(),
            slot_gfx::Align::Bottom => hy + hh - dh,
        };
        let (sx, sy) = (slot_gfx::out_w() as f32 / pw, OUT_H as f32 / ph);
        self.gpu.set_game_area([px * sx, py * sy, dw * sx, dh * sy]);
        self.gpu.set_game_source_rect(video_mode::picture_source(platform));
        self.apply_game_look();
    }

    /// Square pixels for the game played (video_mode::square_game).
    pub(super) fn game_square(&self) -> bool {
        video_mode::square_game(self.current_cart_platform(), panel_size(),
            self.game.as_ref().is_some_and(GameSession::square_listed))
    }

    pub(super) fn set_video_mode(&mut self, mode: VideoMode) {
        if self.video_mode == mode
            || (self.current_cart_platform() == Platform::Gba && !fitted_canvas()) {
            return;
        }
        self.video_mode = mode;
        self.apply_video_geometry();
        let name = self.shelves[self.active].carts
            .get(self.shelves[self.active].index)
            .map_or("", |cart| cart.stem.as_str());
        if let Some((root, _)) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if let Err(err) = video_mode::write_video_mode(root, name, mode) {
                set_error_message("Couldn't save the screen size.", &err);
            }
        }
    }

    /// Merge this ROM+core's optional visual/gameplay overrides on top of
    /// globally persisted Settings without mutating them or another ROM.
    pub(super) fn game_settings(&self) -> crate::settings::Settings {
        let mut effective = self.cart_globals();
        if let Some(profile) = self.game_emulation {
            profile.apply_visual_and_gameplay(&mut effective, self.current_cart_platform());
        }
        // An overlay deleted from the system's list.txt gives way to its first.
        crate::custom_overlay::fix_hidden(&mut effective, self.current_cart_platform());
        effective
    }

    /// Frame Blending, LCD Effect and Dither Blending of the game played:
    /// its own when changed in game, else the system's (Siham 2026-11-10).
    /// Read every frame, so without cloning the settings.
    pub(super) fn game_blending(&self, platform: Platform) -> crate::settings::Blending {
        if self.playing_video() { return crate::settings::Blending::Off; }
        self.game_emulation.and_then(|p| p.blending_override)
            .unwrap_or_else(|| if self.pokedaisy_running() { crate::settings::Blending::Off }
                else { self.settings.blending_for(platform) })
    }

    pub(super) fn game_lcd_effect(&self, platform: Platform) -> crate::settings::LcdEffect {
        if Settings::lcd_effect_key(platform).is_none() || self.playing_video() {
            return crate::settings::LcdEffect::Off;
        }
        self.game_emulation.and_then(|p| p.lcd_effect_override)
            .unwrap_or_else(|| if self.pokedaisy_running() { crate::settings::POKEDAISY_LCD_EFFECT }
                else { self.settings.lcd_effect_for(platform) })
    }

    pub(super) fn game_dither(&self) -> bool {
        self.game_emulation.and_then(|p| p.dither_override)
            .unwrap_or(self.settings.dither_blend_md)
    }

    pub(super) fn live_game_options(&self) -> LiveGameOptions {
        LiveGameOptions::from_profile(&self.settings, self.game_emulation)
    }

    pub(super) fn game_shader(&self) -> crate::settings::Shader {
        let (settings, platform) = (self.game_settings(), self.current_cart_platform());
        if self.pokedaisy_running() { settings.shader_for(platform) } else { settings.look_shader(platform) }
    }

    /// The player's shader the game is played with, by file name: none on
    /// PokeDaisy, a GBA Video cart or the Pokemon mini.
    pub(super) fn game_custom_shader_name(&self) -> Option<String> {
        if self.pokedaisy_running() || self.playing_video() { return None; }
        let platform = self.current_cart_platform();
        crate::custom_shader::family(platform)?;
        self.game_settings().custom_shader_for(platform).map(str::to_owned)
    }

    /// Gives the screen the player's shader the game plays with (built once
    /// per choice), or takes it away. One that can't run says why and the
    /// game shows without it (OFF); the choice stays.
    pub(super) fn apply_custom_shader(&mut self) {
        let Some(name) = self.game_custom_shader_name() else {
            if self.custom_shader_on.take().is_some() {
                let _ = self.gpu.set_user_shader(None);
                self.finish_custom_shader_try();
            }
            return;
        };
        let key = name.to_lowercase();
        if self.custom_shader_on.as_deref() == Some(key.as_str()) { return; }
        self.finish_custom_shader_try();
        self.custom_shader_on = Some(key);
        let platform = self.current_cart_platform();
        let root = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(root, _)| root.clone());
        let result = match (crate::custom_shader::find(platform, &name), root) {
            (Some(entry), Some(root)) => crate::custom_shader::load(&root, &entry).and_then(|shader| {
                crate::custom_shader::trying(&root, &entry);
                let built = self.gpu.set_user_shader(Some(shader));
                if built.is_ok() { self.custom_shader_trying = true } else { crate::custom_shader::tried(&root) }
                built
            }),
            _ => Err("its file isn't in the Shaders folder".to_owned()),
        };
        if let Err(why) = result {
            let _ = self.gpu.set_user_shader(None);
            let label = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
            crate::log_info(&format!("Shader {name} can't run: {why}"));
            set_message(format!("Shader {label} can't run: {why}. Shown without it."));
        }
    }

    /// The player's shader drew (or was let go): no longer a suspect.
    pub(super) fn finish_custom_shader_try(&mut self) {
        if !self.custom_shader_trying { return; }
        self.custom_shader_trying = false;
        if let Some((root, _)) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            crate::custom_shader::tried(root);
        }
    }

    /// After a frame: the player's shader's first picture clears it; one
    /// that stopped on this screen says so once.
    pub(super) fn watch_custom_shader(&mut self) {
        if self.custom_shader_on.is_none() { return; }
        if self.custom_shader_trying && self.gpu.user_shader_running() {
            self.finish_custom_shader_try();
        }
        if self.custom_shader_trying {
            if let Some(why) = self.gpu.user_shader_error() {
                self.finish_custom_shader_try();
                set_message(format!("Shader can't run: {why}. Shown without it."));
            }
        }
    }

    /// What a system's page and the in-game Screen page leave out under
    /// one of the player's shaders: LCD Effect, Vignette and Curvature
    /// (kept, back with slot.'s shaders).
    pub(super) fn hidden_look_keys(settings: &Settings, platform: Platform) -> Vec<usize> {
        if crate::custom_shader::family(platform).is_none() || settings.custom_shader_for(platform).is_none() {
            return Vec::new();
        }
        [Settings::lcd_effect_key(platform), Settings::crt_key(platform, false), Settings::crt_key(platform, true)]
            .into_iter().flatten().collect()
    }

    /// The game's shader and what it needs: Simpletex's paper, Dot
    /// Matrix's grain and the game's palette, the system's LCD Effect
    /// (with the accelerometer for Sunlight Shimmer).
    pub(super) fn apply_game_look(&mut self) {
        use slot_gfx::ScreenEffect as E;
        let effect = self.game_effect();
        if matches!(effect, E::Simpletex | E::SimpletexGba) && !self.gpu.has_paper() {
            if let Some((size, rgba)) = shader_texture(PAPER_PNG) { self.gpu.set_paper(size, &rgba); }
        }
        if matches!(effect, E::DotMatrix | E::DotMatrixColour) {
            if !self.gpu.has_dot_background() {
                if let Some((size, rgba)) = shader_texture(DOT_MATRIX_PNG) {
                    self.gpu.set_dot_background(size, &rgba);
                }
            }
            self.gpu.set_dot_palette(dot_matrix_colours(&self.game_settings()));
        }
        let upscaler = if self.playing_video() {
            self.game_settings().upscaler_gbav.gpu()
        } else { slot_gfx::Upscaler::Off };
        self.gpu.set_upscaler(upscaler);
        self.gpu.set_screen_effect(effect);
        self.apply_custom_shader();
        let custom = self.game_custom_shader_name().is_some();
        let lcd = if (self.pokedaisy_menu && self.pokedaisy_running()) || custom {
            crate::settings::LcdEffect::Off
        } else { self.game_lcd_effect(self.current_cart_platform()) };
        self.gpu.set_lcd_effect(lcd.gpu());
        // A home console's Vignette and Curvature, over every shader.
        let crt = if self.playing_video() || self.pokedaisy_running() || custom { (0, 0) } else {
            let (view, platform) = (self.game_settings(), self.current_cart_platform());
            (view.crt_look(platform, false), view.crt_look(platform, true))
        };
        // The line's level: Vignette below 0 GDV Mini Ultra's, Curvature
        // crt-pi's barrel; above 0 crt-royale's (+5 its own look).
        let (vignette, curvature) = (crate::settings::crt_level(crt.0), crate::settings::crt_level(crt.1));
        self.gpu.set_crt(f32::from(vignette) / 10.0, f32::from(curvature) / 10.0);
        let sunlight = lcd == crate::settings::LcdEffect::Sunlight && self.game.is_some();
        if sunlight != self.tilt_on {
            self.tilt_on = sunlight;
            self.tilt.reset();
            self.gpu.set_light(0.5, 0.5);
            slot_retro::sensors::set_tilt_wanted(sunlight);
        }
    }

    pub(super) fn game_effect(&self) -> slot_gfx::ScreenEffect {
        self.game_effect_for(self.video_mode, self.pokedaisy_running())
    }

    /// The game's shader in [mode], PokeDaisy's or another core's.
    pub(super) fn game_effect_for(&self, mode: VideoMode, pokedaisy: bool) -> slot_gfx::ScreenEffect {
        // PokeDaisy's companion: its own drawing, no shader.
        // Its canvas is a whole multiple of the screen on most panels, not
        // all: Sharp Bilinear keeps every pixel the same size (the same
        // picture where the multiple is whole).
        if pokedaisy {
            let effect = video_mode::screen_effect(self.game_shader(),
                self.current_cart_platform(), mode);
            return if self.pokedaisy_menu || effect == slot_gfx::ScreenEffect::None {
                slot_gfx::ScreenEffect::SharpBilinear
            } else { effect };
        }
        let effect = video_mode::screen_effect(self.game_shader(),
            self.current_cart_platform(), mode);
        // Off the KONKR Original Ratio is rarely a whole multiple of the
        // picture: keep every pixel the same size, as on the KONKR.
        let platform = self.current_cart_platform();
        let uneven = fitted_canvas() && mode != VideoMode::Stretch
            && !video_mode::whole_scale(platform,
                video_mode::picture_rect(platform, mode, panel_size()));
        // An upscaled GBA Video picture is already smooth.
        let upscaled = self.playing_video()
            && self.game_settings().upscaler_gbav != crate::settings::Upscaler::Off;
        if effect == slot_gfx::ScreenEffect::None && !upscaled
            && (uneven || !whole_game_scale(panel_size())) {
            slot_gfx::ScreenEffect::SharpBilinear
        } else { effect }
    }

    /// The top banner naming the new screen size.
    /// One screen size up (Integer -> Original Ratio -> Stretch) or down,
    /// with its banner. GBA on the KONKR has a single size.
    pub(super) fn step_screen_size(&mut self, bigger: bool) {
        if self.pokedaisy_running() {
            self.step_pokedaisy_view(bigger);
            return;
        }
        let choices = self.game_screen_modes();
        let mode = choices.step(self.video_mode, bigger);
        if mode == choices.canonical(self.video_mode) { return; }
        self.set_video_mode(mode);
        if self.video_mode != mode { return; }
        self.hud.toast(self.video_mode_toast(), self.born.elapsed().as_millis() as u64);
        self.tell_hidden_bezel();
    }

    /// The game played runs on PokeDaisy.
    pub(super) fn pokedaisy_running(&self) -> bool {
        self.game.as_ref().is_some_and(|session| session.core_kind() == Core::PokeDaisy)
    }

    /// ZOOM, EXPAND, ORIGINAL in place of the screen sizes: PokeDaisy lays
    /// out its own canvas. Kept for this game.
    pub(super) fn step_pokedaisy_view(&mut self, up: bool) {
        use crate::pokedaisy_view::View;
        let steps = self.pokedaisy_zoom_steps();
        let shown = self.pokedaisy_view.within(steps);
        let view = shown.step(up, steps);
        if view == shown { return; }
        if let Some(game) = self.game.as_mut() { game.set_pokedaisy_view(view); }
        self.keep_pokedaisy_view(view);
        self.hud.toast(match view {
            View::Zoom(step) => Toast::ScreenZoom(step),
            View::Expand => Toast::ScreenExpand,
            View::Original => Toast::ScreenOriginal,
        }, self.born.elapsed().as_millis() as u64);
        // A held game (the Screen page) shows it at once.
        if !matches!(self.overlay, ShelfOverlay::None) { self.redraw_paused_game(false); }
    }

    /// The view this game shows from now on, kept for it (from SELECT +
    /// Up / Down, the Screen page or PokeDaisy's companion).
    pub(super) fn keep_pokedaisy_view(&mut self, view: crate::pokedaisy_view::View) {
        self.pokedaisy_view = view;
        let name = self.shelves[self.active].carts
            .get(self.shelves[self.active].index)
            .map_or("", |cart| cart.stem.as_str());
        if let Some((root, _)) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if let Err(err) = crate::pokedaisy_view::write_view(root, name, view) {
                set_error_message("Couldn't save the screen size.", &err);
            }
        }
    }

    /// INTRO: ORIGINAL or EXPAND for this game's start-up screens, kept for
    /// it. The core takes it at its next frame.
    pub(super) fn toggle_pokedaisy_intro(&mut self) {
        let expand = !self.pokedaisy_intro;
        self.pokedaisy_intro = expand;
        if let Some(game) = self.game.as_mut() { game.set_pokedaisy_intro(expand); }
        let name = self.shelves[self.active].carts
            .get(self.shelves[self.active].index)
            .map_or("", |cart| cart.stem.as_str());
        if let Some((root, _)) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if let Err(err) = crate::pokedaisy_view::write_intro(root, name, expand) {
                set_error_message("Couldn't save the intro setting.", &err);
            }
        }
    }

    /// ZOOM's steps for the game played on this panel, as PokeDaisy has them.
    pub(super) fn pokedaisy_zoom_steps(&self) -> u8 {
        crate::pokedaisy_view::zoom_steps(panel_size(),
            crate::pokedaisy_view::game_frame(self.current_cart_platform()))
    }

    pub(super) fn video_mode_toast(&self) -> Toast {
        match self.game_screen_modes().canonical(self.video_mode) {
            VideoMode::Actual => Toast::ScreenInteger,
            VideoMode::Aspect => Toast::ScreenRatio,
            VideoMode::Stretch => Toast::ScreenStretch,
        }
    }

    /// A short Android message when the chosen bezel can't frame this size.
    pub(super) fn tell_hidden_bezel(&self) {
        if self.current_cart_platform() == Platform::Gba {return;}
        if !video_mode::bezel_offered(self.current_cart_platform(),panel_size()) {return;}
        // The player's own overlays take every size, in their hole.
        if self.game_custom_overlay().is_some() {return;}
        let bezel=self.game_settings().bezel_for(self.current_cart_platform());
        if let Some(message)=video_mode::bezel_hidden_message(bezel,self.video_mode) {
            set_message(message.into());
        }
    }

    /// The home console's display aspect and frame size, for its overlay.
    pub(super) fn home_shape(&self) -> (f32, (u32, u32)) {
        let platform = self.current_cart_platform();
        self.game.as_ref().map_or((4.0 / 3.0, (256, 224)), |session| (
            video_mode::home_aspect(platform, session.display_aspect(), session.frame_size(),
                self.game_square()),
            video_mode::logical_frame(platform, session.frame_size())))
    }

    /// Once at launch: the game's or system's own overlay is gone from the
    /// folder, or isn't this screen's shape: slot.'s choice shows instead.
    pub(super) fn tell_missing_custom_overlay(&self) {
        let platform=self.current_cart_platform();
        let settings=self.game_settings();
        let Some(name)=settings.custom_overlay_for(platform) else {return};
        if crate::custom_overlay::find(platform,name).is_none() {
            set_message(format!("Overlay {name} not found or not this screen's shape."));
        }
    }

    /// The player's own overlay for the game played, when one is chosen
    /// (the game's, else its system's), still in the folder, of this
    /// screen's shape, and offered here (custom_overlay.rs).
    pub(super) fn game_custom_overlay(&self) -> Option<crate::custom_overlay::Entry> {
        if !crate::custom_overlay::has_any(self.current_cart_platform()) {return None;}
        if self.game.as_ref().is_some_and(|session| session.core_kind()==Core::PokeDaisy) {return None;}
        let platform=self.current_cart_platform();
        if !video_mode::custom_offered(platform,panel_size()) {return None;}
        let settings=self.game_settings();
        crate::custom_overlay::find(platform,settings.custom_overlay_for(platform)?)
    }

    /// Look at the player's overlays again (slot.'s files, kept by the
    /// slot. folder's sync), and make their names' faces.
    pub(super) fn refresh_custom_overlays(&mut self) {
        let root=PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(root,_)| root.clone());
        let Some(root)=root else {return};
        crate::custom_overlay::refresh(&root,panel_size());
        self.custom_failed=None;
        let before=self.settings.clone();
        for platform in Platform::ALL {
            crate::custom_overlay::fix_hidden(&mut self.settings,platform);
        }
        if self.settings!=before {self.persist_settings();}
        self.refresh_custom_shaders(&root);
        for platform in Platform::ALL {
            for entry in crate::custom_overlay::entries(platform) {
                let key=entry.name.to_lowercase();
                if self.custom_overlay_faces.contains_key(&key) {continue;}
                let label: String=entry.label.to_uppercase().chars().take(24).collect();
                let face=quick_value_face(&label,true);
                let tex=self.gpu.create_face(&face);
                self.custom_overlay_faces.insert(key,(tex,face.w,face.h));
            }
        }
    }

    /// Look at the player's shaders again, put aside one that stopped
    /// slot. last time (said once), and make their names' faces.
    pub(super) fn refresh_custom_shaders(&mut self, root: &Path) {
        if let Some(name) = crate::custom_shader::refresh(root) {
            let label = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem).to_owned();
            crate::log_info(&format!("Shader {name} stopped slot. last time: put aside"));
            set_message(format!("Shader {label} stopped slot. last time: it stays off until its file changes."));
            // A choice of it shows OFF: built again only if the file changed.
            self.custom_shader_on = None;
        }
        let before = self.settings.clone();
        for platform in Platform::ALL {
            crate::custom_shader::fix_hidden(&mut self.settings, platform);
        }
        if self.settings != before { self.persist_settings(); }
        for family in [crate::custom_shader::CRT, crate::custom_shader::LCD] {
            for entry in crate::custom_shader::entries(family) {
                let key = entry.name.to_lowercase();
                if self.custom_shader_faces.contains_key(&key) { continue; }
                let label: String = entry.label.to_uppercase().chars().take(24).collect();
                let face = quick_value_face(&label, true);
                let tex = self.gpu.create_face(&face);
                self.custom_shader_faces.insert(key, (tex, face.w, face.h));
            }
        }
    }

    /// A Shader row's value when it is one of the player's shaders.
    pub(super) fn custom_shader_face(&self, key: usize) -> Option<(slot_gfx::TexId, u32, u32)> {
        let key_platform = Settings::shader_platform(key)?;
        let paused = matches!(self.overlay, ShelfOverlay::PauseScreenSettings { .. });
        let platform = if paused { self.current_cart_platform() } else { key_platform };
        crate::custom_shader::family(platform)?;
        let settings = if paused { self.game_settings() } else { self.settings.clone() };
        let name = settings.custom_shader_for(platform)?.to_lowercase();
        self.custom_shader_faces.get(&name).copied()
    }

    /// A Bezel row's value when it is one of the player's overlays.
    pub(super) fn custom_overlay_face(&self, key: usize) -> Option<(slot_gfx::TexId, u32, u32)> {
        let key_platform=Settings::bezel_platform(key)?;
        let paused=matches!(self.overlay,ShelfOverlay::PauseScreenSettings{..});
        let platform=if paused {self.current_cart_platform()} else {key_platform};
        if !video_mode::custom_offered(platform,panel_size()) {return None;}
        let settings=if paused {self.game_settings()} else {self.settings.clone()};
        let entry=crate::custom_overlay::find(platform,settings.custom_overlay_for(platform)?)?;
        self.custom_overlay_faces.get(&entry.name.to_lowercase()).copied()
    }

    /// Native 3:2 KONKR: GBA fills the panel and has no overlay. GB/GBC
    /// keep the official 720x480 slot. bezel; every system has Watomsk's
    /// overlays, placed by video_mode::watomsk_fit for the real panel (the
    /// picture moves to the top when his logo goes under it). A bezel that
    /// can't frame the screen size is hidden, and the setting is kept.
    /// Returns the texture and the canvas rect it covers.
    pub(super) fn game_bezel(&mut self) -> Option<(slot_gfx::TexId, [f32; 4])> {
        use crate::settings::Bezel;
        use video_mode::WatomskFit;
        // PokeDaisy fills the screen itself: no bezel, no overlay.
        if self.game.as_ref().is_some_and(|session| session.core_kind() == Core::PokeDaisy) {
            return None;
        }
        let platform=self.current_cart_platform();
        // The player's own overlay, over the whole screen; the picture in
        // its hole (apply_video_geometry).
        let custom=self.game_custom_overlay();
        if custom.as_ref().map(|e| (e.id(),e.hole))!=self.custom_shown {
            self.apply_video_geometry();
        }
        if let Some(entry)=custom {
            let panel=panel_size();
            let whole=[0.0,0.0,slot_gfx::out_w() as f32,OUT_H as f32];
            let key=(Bezel::None,platform,panel,[0;4],entry.id());
            if let Some((tex,fitted))=self.fitted_bezel {
                if fitted==key {return Some((tex,whole));}
            }
            if self.custom_failed==Some(entry.id()) {return None;}
            let Some(rgba)=crate::custom_overlay::load_scaled(&entry,panel) else {
                crate::log_warn(&format!("Overlay {} could not be read", entry.name));
                self.custom_failed=Some(entry.id());
                return None;
            };
            let tex=self.bezel_texture(panel,&rgba);
            self.fitted_bezel=Some((tex,key));
            return Some((tex,whole));
        }
        // AUTO: the Neo Geo Pocket Color or WonderSwan Color logo for a
        // Color game, the plain one otherwise.
        let colour=self.game.as_ref().is_some_and(GameSession::colour);
        let bezel=match self.game_settings().bezel_for(platform) {
            Bezel::NgpAuto=>if colour {Bezel::NgpColor} else {Bezel::Ngp},
            Bezel::WsAuto=>if colour {Bezel::WsColor} else {Bezel::Ws},
            // PC Engine AUTO: TurboGrafx-16 for an American HuCard.
            Bezel::PceAuto=>if self.american_cart() {Bezel::TurboGrafx} else {Bezel::PcEngine},
            bezel=>bezel,
        };
        let panel=panel_size();
        let fit=video_mode::watomsk_fit(bezel,platform,self.video_mode,panel,self.home_shape());
        let top=matches!(fit,Some(WatomskFit::Band(_)|WatomskFit::Own(slot_ui::own_overlay::Place::Band,_)));
        if top!=self.picture_top {
            self.picture_top=top;
            self.apply_video_geometry();
        }
        let whole=[0.0,0.0,slot_gfx::out_w() as f32,OUT_H as f32];
        let rect=|r: [f32; 4]| r.map(|v| v.round() as i32);
        let (key,rgba)=if bezel==Bezel::Default {
            if !video_mode::bezel_fits(bezel,self.video_mode) ||
                !matches!(platform,Platform::Gb|Platform::Gbc) {return None;}
            if !fitted_canvas() {
                let tex=if platform==Platform::Gb {self.gb_bezel_tex} else {self.gbc_bezel_tex};
                // Bezels frame the 3:2 game frame, wherever it sits.
                return Some((tex,slot_gfx::default_area()));
            }
            if !video_mode::bezel_has_room(bezel,platform,panel) {return None;}
            let window=video_mode::bezel_window(bezel,platform,panel);
            let key=(bezel,platform,panel,rect(window),0);
            if let Some((tex,fitted))=self.fitted_bezel {
                if fitted==key {return Some((tex,whole));}
            }
            use slot_ui::{bitmaps, fit_overlay::{fit_overlay, slot_bezel_sized}};
            let (master,mw,mh)=slot_ui::decode_png(bitmaps::bezel_master(platform==Platform::Gbc))?;
            (key,fit_overlay(&slot_bezel_sized(&master,(mw,mh)),panel,window))
        } else {
            let fit=fit?;
            let key=(bezel,platform,panel,rect(match fit {
                WatomskFit::Side(_,r)|WatomskFit::Band(r)|WatomskFit::Own(_,r)=>r,
            }),0);
            // On the KONKR the 3:2 game frame is the whole panel.
            let area=if fitted_canvas() {whole} else {slot_gfx::default_area()};
            if let Some((tex,fitted))=self.fitted_bezel {
                if fitted==key {return Some((tex,area));}
            }
            use slot_ui::{watomsk, own_overlay, fit_overlay::{fit_band, fit_overlay}};
            let rgba=match fit {
                WatomskFit::Side(shape,window)=>{
                    let side=watomsk::side(bezel.watomsk()?,shape)?;
                    fit_overlay(&side.art(),panel,window)
                }
                WatomskFit::Band(pic)=>{
                    let band=watomsk::band(bezel.watomsk()?)?;
                    fit_band(&band.art(),panel,pic)
                }
                WatomskFit::Own(place,pic)=>own_overlay::draw(bezel.own(colour)?,place,panel,pic)?,
            };
            let tex=self.bezel_texture(panel,&rgba);
            self.fitted_bezel=Some((tex,key));
            return Some((tex,area));
        };
        let tex=self.bezel_texture(panel,&rgba);
        self.fitted_bezel=Some((tex,key));
        Some((tex,whole))
    }

    pub(super) fn bezel_texture(&mut self, panel: (u32, u32), rgba: &[u8]) -> slot_gfx::TexId {
        match self.fitted_bezel {
            Some((tex,_)) => { self.gpu.update_texture(tex,panel.0,panel.1,rgba); tex }
            None => self.gpu.create_texture(panel.0,panel.1,rgba),
        }
    }

    /// The Pokemon mini's Frame Blending second to last, before Screen
    /// Shake (Siham 2026-11-22).
    pub(super) fn blending_before_shake(rows: &mut Vec<usize>, keys: &mut Vec<usize>) {
        let Some(from) = keys.iter().position(|&k| k == Settings::blending_key(Platform::Pokemini))
            else { return };
        let Some(shake) = keys.iter().position(|&k| k == crate::settings::POKEMINI_SHAKE_KEY)
            else { return };
        if from > shake { return; }
        let (row, key) = (rows.remove(from), keys.remove(from));
        rows.insert(shake - 1, row); keys.insert(shake - 1, key);
    }

    /// Whether the game played has room on this screen for its system's own
    /// overlay (its own shape: a WonderSwan game is wide or upright).
    pub(super) fn game_has_bezel_room(&self) -> bool {
        let (aspect, frame) = self.home_shape();
        video_mode::own_place(aspect, frame, VideoMode::Aspect, panel_size(),
            video_mode::crop_limit(self.current_cart_platform())).is_some()
    }

    /// WS Palette straight after the Shader row (Siham 2026-11-22); the
    /// Pokemon mini's PK Palette already follows its LCD Filter.
    pub(super) fn palette_after_shader(rows: &mut Vec<usize>, keys: &mut Vec<usize>) {
        let Some(from) = keys.iter().position(|&k| k == crate::settings::WS_PALETTE_KEY) else { return };
        let Some(shader) = keys.iter().position(|&k| k == SHADER_WS_KEY) else { return };
        let (row, key) = (rows.remove(from), keys.remove(from));
        let to = if from < shader { shader } else { shader + 1 };
        rows.insert(to, row); keys.insert(to, key);
    }

    /// The new LCD handhelds put LCD Effect directly after Shader, before
    /// the optional bezel and (on WonderSwan) the palette. Keep the original
    /// Game Boy and Mega Drive layouts unchanged.
    /// A home console's Vignette and Curvature straight under its Shader
    /// (Siham 2026-11-27).
    pub(super) fn crt_after_shader(platform: Platform, rows: &mut Vec<usize>, keys: &mut Vec<usize>) {
        let Some(shader) = Settings::home_shader_key(platform) else { return };
        for curve in [false, true] {
            let Some(key) = Settings::crt_key(platform, curve) else { return };
            let Some(from) = keys.iter().position(|&k| k == key) else { continue };
            let (row, key) = (rows.remove(from), keys.remove(from));
            let Some(at) = keys.iter().position(|&k| k == shader) else {
                rows.insert(from, row); keys.insert(from, key); continue
            };
            let to = at + 1 + usize::from(curve);
            rows.insert(to.min(rows.len()), row); keys.insert(to.min(keys.len()), key);
        }
    }

    pub(super) fn lcd_after_shader(platform: Platform, rows: &mut Vec<usize>, keys: &mut Vec<usize>) {
        let shader = match platform {
            Platform::Gg => SHADER_GG_KEY, Platform::Ngp => SHADER_NGP_KEY,
            Platform::Ws => SHADER_WS_KEY, Platform::Lynx => SHADER_LYNX_KEY,
            _ => return,
        };
        let Some(lcd) = Settings::lcd_effect_key(platform) else { return };
        let Some(from) = keys.iter().position(|&k| k == lcd) else { return };
        let Some(at) = keys.iter().position(|&k| k == shader) else { return };
        let (row, key) = (rows.remove(from), keys.remove(from));
        let to = if from < at { at } else { at + 1 };
        rows.insert(to, row); keys.insert(to, key);
    }

    /// The Frame Delay to apply in this callback: only while a solo game
    /// runs at 1x in RETROARCH mode with the display clocking the core.
    pub(super) fn frame_delay_wanted(&self, vsync_frame_ns: i64) -> Option<i64> {
        let session = self.game.as_ref()?;
        let display_hz = f64::from(DISPLAY_REFRESH_MILLIHZ.load(Ordering::Acquire)) / 1000.0;
        let clocked = vsync_frame_ns > 0
            && matches!(self.overlay, ShelfOverlay::None)
            && !self.exiting_screen && !self.rewind_held
            && !self.ff_held && !self.ff_latched && !session.linked()
            && !RA_SWAP_LOOP.load(Ordering::Acquire)
            && crate::ra_sync::display_can_clock_core(display_hz, session.fps);
        clocked.then(|| self.frame_delay.delay_ns())
    }

    /// Called once the frame is drawn: feeds this callback's cost (VSync to
    /// now, minus the delay) back into the automatic Frame Delay.
    pub(super) fn observe_frame_delay(&mut self, vsync_frame_ns: i64) {
        let Some(delay) = self.frame_delay_used_ns.take() else { return };
        let reported = f64::from(DISPLAY_REFRESH_MILLIHZ.load(Ordering::Acquire)) / 1000.0;
        if !(reported > 0.0) { return; }
        let period = (1e9 / self.ra_sync_steps.display_hz(reported)) as i64;
        let cost = crate::ra_sync::monotonic_ns() - vsync_frame_ns - delay;
        self.frame_delay.observe_frame(cost, period);
    }

    pub(super) fn current_emulation(&self) -> EmulationProfile {
        let mut profile = self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        // Legacy per-cart profiles inherit global Show Stats. Newly
        // customized profiles can override it explicitly per cartridge.
        profile.show_fps = profile.show_fps_override.unwrap_or(self.settings.show_fps);
        // Only gpSP needs the private mixer snapshot ABI. If an unexpected
        // unpatched core is loaded, do not run speculative frames with audio
        // corruption; preserve the user's requested profile on disk.
        if self.game.as_ref().is_some_and(|game| !game.runahead_supported()) {
            profile.run_ahead_frames = 0;
        }
        profile
    }

    pub(super) fn selected_emulation_core(&self) -> Core {
        // GB/GBC never invoke gpSP, nor GBA Gambatte, even if a stale core
        // preference exists.
        // A running game names its own core (MBC7 carts run on mGBA).
        if let Some(game) = self.game.as_ref() { return game.core_kind(); }
        let platform = self.current_cart_platform();
        let Some(uri) = self.selected_rom_uri() else { return Core::default_for(platform); };
        PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            .map(|(root, _)| core_selection::selected_for(root, &uri, platform))
            .unwrap_or_else(|| Core::default_for(platform))
    }

    pub(super) fn selected_rom_uri(&self) -> Option<String> {
        self.shelves.get(self.active)?.carts
            .get(self.shelves[self.active].index)
            .map(|cart| cart.rom.to_string_lossy().into_owned())
    }

    pub(super) fn load_selected_emulation(&mut self) {
        let uri = self.selected_rom_uri();
        let core = self.selected_emulation_core();
        self.game_emulation = uri.as_deref().and_then(|uri| {
            PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                .and_then(|(root, _)| EmulationProfile::load(root, uri, core))
        });
    }

    /// The in-game Screen page previews a look option the core draws itself
    /// at once: the paused game redrawn, the game not moved (Siham
    /// 2026-11-06).
    /// PokeDaisy: drawn again without running (its view, its colours), or,
    /// with `runs`, a few frames run and undone as for mGBA (a Game Boy
    /// palette, which the game applies as it draws).
    pub(super) fn redraw_paused_game(&mut self, runs: bool) {
        if self.pokedaisy_running() && !runs {
            let platform = self.current_cart_platform();
            let (view, mode) = (self.pokedaisy_view, self.video_mode);
            let Some(session) = self.game.as_mut() else { return };
            if !session.redraw_held() { return; }
            let size = session.frame_size();
            self.gpu.upload_game_sized(session.frame(), size);
            self.gpu.set_game_fit(video_mode::pokedaisy_fit(view, platform, mode, size));
            if let Some(hud) = session.take_pokedaisy_hud() { self.pokedaisy_hud.update(&mut self.gpu, hud); }
            if let Some(view) = session.take_pokedaisy_view() { self.keep_pokedaisy_view(view); }
            return;
        }
        let platform = self.current_cart_platform();
        let blending = self.game_blending(platform);
        let dither = platform == Platform::Md && self.game_dither();
        let Some(session) = self.game.as_mut() else { return };
        session.set_frame_blending(blending);
        // The frames before the last one go through slot.'s Frame Blending
        // as in play: the paused picture mixes with its own game's frames,
        // not with what was shown before the change.
        let (mode, blend) = (session.slot_blending(), &mut self.frame_blend);
        if !session.redraw_paused(|frame, size| { blend.apply(mode, frame, size); }) { return; }
        if session.frame_size() == (slot_retro::GBA_W, slot_retro::GBA_H)
            && session.display_aspect() <= 0.0 {
            self.gpu.upload_game(session.frame());
        } else {
            let size = session.frame_size();
            let picture = self.frame_blend.apply(session.slot_blending(), session.frame(), size);
            let picture = if dither { self.dither_blend.apply(picture, size) } else { picture };
            self.gpu.upload_game_sized(picture, size);
        }
    }

    pub(super) fn change_game_screen_or_gameplay(&mut self, key: usize, right: bool) {
        if key == POKEDAISY_INTRO_KEY {
            if self.pokedaisy_running() { self.toggle_pokedaisy_intro(); }
            return;
        }
        if key == SCREEN_SIZE_KEY && self.pokedaisy_running() {
            self.step_pokedaisy_view(right);
            return;
        }
        if key == SCREEN_SIZE_KEY {
            self.step_screen_size(right);
            return;
        }
        let Some(uri)=self.selected_rom_uri() else { return };
        let core=self.selected_emulation_core();
        let platform=self.current_cart_platform();
        if key == 2 && self.game_settings().look_shader(platform).includes_gba_color() {
            // These two RetroArch presets bake GBA Color into the shader.
            // Never silently toggle an option that cannot affect the picture.
            set_message("This shader already corrects color.".into());
            return;
        }
        let linked=self.game.as_ref().is_some_and(GameSession::linked);
        let relaunch=self.game.as_ref().is_some_and(GameSession::requires_relaunch);
        // Shader and color-correction are display-only and safe while linked;
        // never change input, save states, emulation speed or rewind in Link.
        if relaunch || (linked && !matches!(key,0|1|2|21|22|23|24|25|26|27|44|45|46|47|48|49|60..=70
            |crate::settings::SHADER_SMS_KEY..=crate::settings::BEZEL_POKEMINI_KEY
            |crate::settings::SHADER_NEOGEO_KEY..=crate::settings::BEZEL_PCE_KEY
            |crate::settings::BEZEL_PICO8_KEY
            |crate::settings::SHADER_PSX_KEY..=crate::settings::CURVATURE_PSX_KEY
            |crate::settings::VIGNETTE_NES_KEY..=crate::settings::CURVATURE_PCE_KEY)
            && Settings::lcd_effect_platform(key) != Some(platform)) {
            set_message("Not available during Multiplayer.".into());
            return;
        }
        // The 3.0 systems' sound and language are the system's (read when a
        // game starts); their picture options are this game's, below.
        if matches!(key, crate::settings::NGP_LANGUAGE_KEY | crate::settings::WS_LANGUAGE_KEY
            | crate::settings::FM_SMS_KEY) {
            if !self.settings.change(key,right) { return; }
            self.persist_settings();
            return;
        }
        // This method is only called from the paused game, not the carousel.
        let mut profile=self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        // The per-game profile keeps only Palette ON/OFF; which palette is
        // the shared choice, exactly as the in-game SELECT shortcut keeps it.
        let palette = (key==3).then(|| {
            let mut view=self.game_settings();
            view.change(3,right);
            view.gb_palette
        });
        if !profile.change_visual_and_gameplay(&self.cart_globals(),platform,key,right) { return; }
        if let Some(index)=palette {
            if self.settings.gb_palette!=index {
                self.settings.gb_palette=index;
                self.persist_settings();
            }
        }
        if !save_profile_later(profile, &uri, core) { return; }
        self.game_emulation=Some(profile);
        if (crate::settings::POKEMINI_FILTER_KEY..=crate::settings::POKEMINI_SHAKE_KEY).contains(&key)
            || key == crate::settings::LEFT_BAR_NES_KEY {
            // The core takes the game's own values at its next frame.
            let extras=crate::settings::CoreExtras::of(&self.game_settings());
            if let Some(session)=self.game.as_mut() { session.apply_core_extras(extras,platform); }
        }
        if matches!(key,26|27) {self.tell_hidden_bezel();}
        let view=self.game_settings();
        if Settings::lcd_effect_platform(key).is_some() || matches!(key,0|1|3|21|47|48|49|70) || matches!(key,
            crate::settings::SHADER_SMS_KEY|crate::settings::SHADER_GG_KEY
            |crate::settings::SHADER_NGP_KEY|crate::settings::SHADER_WS_KEY
            |crate::settings::SHADER_LYNX_KEY|crate::settings::SHADER_POKEMINI_KEY
            |crate::settings::SHADER_PICO8_KEY|SHADER_NEOGEO_KEY|SHADER_PCE_KEY|SHADER_PSX_KEY)
            || Settings::crt_platform(key).is_some() {
            self.apply_game_look();
        }
        // A shader change can switch to/from a preset with its own GBA Color.
        // Recompute core colour here as well as when the correction toggle moves.
        if matches!(key,0|1|21|2|22|23|24) {
            if let Some(session)=self.game.as_mut() {
                session.set_colour_correction(view.look_shader(platform)
                    .core_colour(view.colour_for(platform)));
            }
        }
        if key==3 {
            if let Some(session)=self.game.as_mut() {
                session.set_gb_palette_mode(view.gb_palettes,view.palette_name());
            }
        }
        if key==5 {
            FF_AUDIO_ENABLED.store(view.ff_sound,Ordering::Release);
            AUDIO.lock().unwrap_or_else(|e|e.into_inner()).clear();
        }
        // No stale FF, rewind or frame debt after an option changes.
        if (4..=9).contains(&key) { self.reset_time_controls(); }
    }

    pub(super) fn change_game_emulation(&mut self, key: usize, right: bool) {
        if key == 10 && self.game.as_ref().is_some_and(GameSession::linked) {
            // Show Stats only draws: it changes nothing of the linked game.
            let Some(uri) = self.selected_rom_uri() else { return; };
            let core = self.selected_emulation_core();
            let mut profile = self.game_emulation
                .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
            profile.show_fps = profile.show_fps_override.unwrap_or(self.settings.show_fps);
            if !profile.change(key, right) { return; }
            if !save_profile_later(profile, &uri, core) { return; }
            self.game_emulation = Some(profile);
            return;
        }
        if self.game.as_ref().is_some_and(|game|game.linked() || game.requires_relaunch()) {
            // In a linked session, do not alter the effective frame cadence
            // or speculative time travel. Keep the current session in sync.
            set_message("Not available during Multiplayer.".into());
            return;
        }
        if key == 12 && self.game.as_ref().is_some_and(|game|
            game.sma4_runahead_blocked()) {
            set_message("Run-Ahead off to protect saves.".into());
            return;
        }
        if key == 12 && self.game.as_ref().is_some_and(|game|
            game.mgba_flash_runahead_blocked()) {
            set_message("mGBA: Run-Ahead off to protect saves.".into());
            return;
        }
        if key == 12 && self.game.as_ref().is_some_and(|game|
            !game.runahead_supported()) {
            set_message("Run-Ahead isn't available for this game.".into());
            return;
        }
        let Some(uri) = self.selected_rom_uri() else { return; };
        let core = self.selected_emulation_core();
        // Edit the persisted intent, not the safety-clamped effective profile.
        // A core that temporarily disables speculative frames must not erase
        // saved Run-Ahead preference when we change Show Stats / pacing.
        let mut profile = self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        profile.show_fps = profile.show_fps_override.unwrap_or(self.settings.show_fps);
        if !profile.change(key, right) { return; }
        if !save_profile_later(profile, &uri, core) { return; }
        self.game_emulation = Some(profile);
        // Avoid reinterpreting a frame debt accumulated under the previous
        // timing policy, and discard any prior predictive video/audio frame.
        // The core stays alive; edits take effect on the first resumed frame.
        self.game_accum = 0.0;
        self.ra_clock.reset();
        self.ra_sync_steps.reset();
        self.frame_delay.reset();
        AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub(super) fn sun_top(&self) -> u8 {
        self.game.as_ref().map_or(10, |game| game.sun_top())
    }

    pub(super) fn change_game_sun(&mut self, right: bool) {
        if self.game.as_ref().is_some_and(|game|game.linked() || game.requires_relaunch()) {
            set_message("Not available during Multiplayer.".into());
            return;
        }
        let Some(uri) = self.selected_rom_uri() else { return; };
        let core = self.selected_emulation_core();
        let mut profile = self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        profile.change_sun(light_sensor(), self.sun_top(), right);
        self.save_game_sun(profile, &uri, core);
    }

    /// L3 / R3 (and SELECT + L2 / R2) in a solar game, as mGBA's own R3
    /// brighten / L3 darken: one step of the same round as the menu,
    /// 0 … top, SENSOR, AUTO, 0.
    pub(super) fn nudge_sun(&mut self, brighter: bool) {
        if self.game.as_ref().is_some_and(|game|game.linked() || game.requires_relaunch()) {
            return;
        }
        let Some(uri) = self.selected_rom_uri() else { return; };
        let core = self.selected_emulation_core();
        let mut profile = self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        let time = self.born.elapsed().as_millis() as u64;
        profile.change_sun(light_sensor(), self.sun_top(), brighter);
        // The same banner as State Saved or a shader change.
        self.hud.toast(match profile.sun(light_sensor(), self.sun_top()) {
            crate::emulation::SUN_SENSOR => Toast::SunSensor,
            crate::emulation::SUN_AUTO => Toast::SunAuto,
            sun => Toast::Sun(sun),
        }, time);
        self.save_game_sun(profile, &uri, core);
    }

    pub(super) fn change_game_motion(&mut self, up: bool) {
        let Some(uri) = self.selected_rom_uri() else { return; };
        let core = self.selected_emulation_core();
        let mut profile = self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        profile.change_motion(up);
        self.save_game_motion(profile, &uri, core);
    }

    /// L3 / R3 (and SELECT + L2 / R2) in a tilt or gyro game, as for
    /// Boktai's sun: one step of its sensitivity, with the banner.
    pub(super) fn nudge_motion(&mut self, up: bool) {
        let Some(uri) = self.selected_rom_uri() else { return; };
        let core = self.selected_emulation_core();
        let mut profile = self.game_emulation
            .unwrap_or_else(|| EmulationProfile::from_settings(&self.settings));
        let time = self.born.elapsed().as_millis() as u64;
        profile.change_motion(up);
        self.hud.toast(Toast::Motion(profile.motion()), time);
        self.save_game_motion(profile, &uri, core);
    }

    pub(super) fn save_game_motion(&mut self, profile: EmulationProfile, uri: &str, core: Core) {
        if !save_profile_later(profile, uri, core) { return; }
        self.game_emulation = Some(profile);
        apply_motion(self.game.as_ref(), profile.motion());
    }

    pub(super) fn save_game_sun(&mut self, profile: EmulationProfile, uri: &str, core: Core) {
        if !save_profile_later(profile, uri, core) { return; }
        self.game_emulation = Some(profile);
        if let Some(session) = self.game.as_mut() {
            session.set_sun(profile.sun(light_sensor(), session.sun_top()));
        }
    }

    pub(super) fn reset_game_emulation(&mut self) {
        if self.game.as_ref().is_some_and(|game|game.linked() || game.requires_relaunch()) {
            set_message("Not available during Multiplayer.".into());
            return;
        }
        let Some(uri) = self.selected_rom_uri() else { return; };
        let core = self.selected_emulation_core();
        if let Some((root, _)) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if let Err(error) = EmulationProfile::clear(root, &uri, core) {
                set_error_message("Couldn't reset this game's settings.", &error);
                return;
            }
        } else { return; }
        self.game_emulation = None;
        if let Some(session) = self.game.as_mut() {
            session.set_sun(crate::emulation::default_sun(light_sensor()));
        }
        apply_motion(self.game.as_ref(), crate::emulation::MOTION_DEFAULT);
        let globals=self.game_settings();
        let platform=self.current_cart_platform();
        self.apply_game_look();
        // The 3.0 picture options back to the system's.
        let extras=crate::settings::CoreExtras::of(&globals);
        if let Some(session)=self.game.as_mut() { session.apply_core_extras(extras,platform); }
        if let Some(session)=self.game.as_mut() {
            session.set_colour_correction(globals.look_shader(platform)
                .core_colour(globals.colour_for(platform)));
            session.set_gb_palette_mode(globals.gb_palettes,globals.palette_name());
        }
        FF_AUDIO_ENABLED.store(globals.ff_sound,Ordering::Release);
        self.reset_time_controls();
        AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}
