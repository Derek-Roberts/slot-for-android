//! Parts of Engine::draw, the work of every frame, taken out so draw reads
//! as the list of its steps.
use super::*;

impl Engine {
    /// RetroAchievements: the evaluator's status and notices, read without blocking GL.
    pub(super) fn poll_ra_service(&mut self) {
        // Poll the already-running achievement evaluator without blocking GL.
        // Only Android's foreground UI displays notices; the worker never
        // touches JNI, an Activity, the renderer or the filesystem here.
        if let Some(service) = self.ra_service.as_ref() {
            let status = service.sync_status();
            let detail = service.sync_detail();
            let progress = service.sync_progress();
            let pending = service.sync_pending();
            let unsaved = service.has_unsaved_awards();
            let key = u64::from(status as u8)
                | (u64::from(progress.map_or(256u16, u16::from)) << 8)
                | ((pending as u64) << 24)
                | ((unsaved as u64) << 25)
                | (u64::from(detail as u8) << 26);
            if RA_STATUS_KEY.swap(key, Ordering::AcqRel) != key {
                let snapshot = serde_json::json!({
                    "state": format!("{status:?}"),
                    "detail": format!("{detail:?}"),
                    "pending": pending,
                    "unsaved": unsaved,
                    "progress": progress,
                }).to_string();
                *RA_STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot);
            }
            if let Some(snapshot) = service.take_indicators() {
                // Drawn by slot. now (beta16), no longer by Android's views.
                self.ra_popup.indicators.set(&snapshot);
            }
            // Bound per-frame overhead and pending Android UI messages.
            for _ in 0..4 {
                let Some(notice) = service.take_notice() else { break };
                let payload = if let slot_achievements::NoticeKind::Synced { id, deferred } = notice.kind {
                    serde_json::json!({"ack": id, "deferred": deferred}).to_string()
                } else {
                    let mut value: serde_json::Value = serde_json::from_str(&ra_notice_payload(
                        &notice.title, &notice.detail,
                        notice.kind == slot_achievements::NoticeKind::Earned,
                        notice.badge.as_deref(),
                    )).unwrap_or_default();
                    if let Some(id) = notice.award_id { value["awardId"] = serde_json::json!(id); }
                    if notice.kind == slot_achievements::NoticeKind::Completed {
                        value["completed"] = serde_json::json!(true);
                    }
                    value.to_string()
                };
                let mut queue = RA_NOTICES.lock().unwrap_or_else(|e| e.into_inner());
                queue_ra_notice(&mut queue, payload);
            }
        }
    }

    /// Frames emulated and drawn per second, for the performance HUD and the
    /// exported logs.
    pub(super) fn count_game_fps(&mut self, now: Instant) {
        // Measure real libretro simulation FPS independently of the optional
        // performance HUD. No display toggles or simulation timing changes.
        // The 1Hz snapshot is read on Android's existing 100ms UI heartbeat.
        if self.game.is_some() {
            let show_fps = self.current_emulation().show_fps;
            if show_fps {
                PERF_ACTIVE.store(true, Ordering::Release);
            } else if PERF_ACTIVE.swap(false, Ordering::AcqRel) {
                *PERF_STATUS.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            self.perf_rendered += 1;
            let span = self.perf_last.elapsed().as_secs_f64();
            if span >= 1.0 {
                let emu = self.perf_emulated as f64 / span;
                let render = self.perf_rendered as f64 / span;
                let catchup = 100.0 * self.perf_catchup as f64 /
                    self.perf_rendered.max(1) as f64;
                let (target, core, linked) = self.game.as_ref().map_or(
                    (60.0, "none", false),
                    |g| (g.fps, g.core_kind().as_str(), g.linked()));
                let profile = self.current_emulation();
                let requested = profile.run_ahead_frames;
                let probe = self.game.as_mut()
                    .map(|g| g.take_runahead_probe()).unwrap_or_default();
                *EMULATION_DIAGNOSTICS.lock().unwrap_or_else(|e|e.into_inner()) =
                    Some(format!(
                        "core={core} emu_fps={emu:.3} target_fps={target:.3} display_callbacks_fps={render:.3} catchup_percent={catchup:.1} pacing_mode=retroarch frame_debt_ms={:.3} emu_step0_1s={} emu_step1_1s={} emu_step_multi_1s={} runahead_requested={} runahead_calls={} runahead_snapshot_us={} runahead_speculative_us={} runahead_restore_us={} runahead_max_us={} runahead_failures={} runahead_second_instance_calls={} runahead_preemptive_rollbacks={} ra_sync_rate_adjust={:.5} ra_display_hz={:.3} frame_delay_ms={:.1} ra_loop={} linked={linked}",
                        self.game_accum * 1000.0,
                        self.perf_step0, self.perf_step1, self.perf_step_multi,
                        requested, probe.calls, probe.snapshots_us,
                        probe.speculative_us, probe.restores_us, probe.max_us,
                        probe.failures, probe.second_instance_calls,
                        probe.preemptive_rollbacks, self.ra_adjust,
                        self.ra_sync_steps.display_hz(
                            f64::from(DISPLAY_REFRESH_MILLIHZ.load(Ordering::Acquire)) / 1000.0),
                        self.frame_delay.delay_ns() as f64 / 1e6,
                        if RA_SWAP_LOOP.load(Ordering::Acquire) { "swap" } else { "vsync" }));
                if show_fps {
                    // Multiplayer: the input delay and, online, the round
                    // trip join the stats bar (no message over the game).
                    let link = self.game.as_ref().and_then(|g| g.link_net_status()).map(|(delay, rtt)| {
                        let delay_ms = (1000.0 * delay as f64 / 60.0).round();
                        match rtt {
                            Some(rtt) => format!(" | PING {} ms | DELAY {delay} ({delay_ms} ms)", rtt.round()),
                            None => format!(" | DELAY {delay} ({delay_ms} ms)"),
                        }
                    }).unwrap_or_default();
                    *PERF_STATUS.lock().unwrap_or_else(|e|e.into_inner()) =
                        Some(format!("EMU {emu:.1}/{target:.1} | DISPLAY {render:.1} | CATCHUP {catchup:.0}%{link}"));
                }
                self.perf_last = now;
                self.perf_rendered = 0;
                self.perf_emulated = 0;
                self.perf_catchup = 0;
                self.perf_step0 = 0;
                self.perf_step1 = 0;
                self.perf_step_multi = 0;
            }
        } else {
            self.perf_last = now;
            self.perf_rendered = 0;
            self.perf_emulated = 0;
            self.perf_catchup = 0;
            self.perf_step0 = 0;
            self.perf_step1 = 0;
            self.perf_step_multi = 0;
            *EMULATION_DIAGNOSTICS.lock().unwrap_or_else(|e|e.into_inner()) = None;
            if PERF_ACTIVE.swap(false, Ordering::AcqRel) {
                *PERF_STATUS.lock().unwrap_or_else(|e|e.into_inner()) = None;
            }
        }

        // RetroArch Frame Delay: wait after VSync before reading the buttons,
        // so the core runs on fresher input for the same refresh.
    }

    /// The Android game's screen: black and the whole panel, as the screen
    /// Android's game will fill. No look of the last game's (its shader,
    /// LCD Effect, Vignette, Curvature): the game's last picture shows as
    /// Android showed it (3.5.0-beta6: an Agb001 picture, darker and duller).
    pub(super) fn android_black_screen(&mut self) {
        self.screen_power = 0.0;
        self.exiting_screen = false;
        self.gpu.set_game_bounds(None);
        self.gpu.set_game_source_rect(slot_gfx::WHOLE_TEXTURE);
        self.gpu.upload_game_sized(&[0; 16 * 16 * 4], (16, 16));
        self.gpu.set_game_fit(slot_gfx::Fit::Stretch);
        self.gpu.set_game_top(false);
        self.gpu.set_upscaler(slot_gfx::Upscaler::Off);
        self.gpu.set_screen_effect(slot_gfx::ScreenEffect::None);
        if self.custom_shader_on.take().is_some() {
            let _ = self.gpu.set_user_shader(None);
            self.finish_custom_shader_try();
        }
        self.gpu.set_lcd_effect(slot_gfx::LcdEffect::Off);
        self.gpu.set_crt(0.0, 0.0);
        self.gpu.set_screen_power(0.0);
        // The last game's picture, never this one's.
        *ANDROID_PICTURE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The Android game's screen, each frame: it comes on (as a game's,
    /// SCREEN_POWER_ON_S), then Android is asked to start the game; once
    /// the game is back and Android's transition over, it goes off as a
    /// game's and the cart comes out (Siham 2026-12-10).
    pub(super) fn step_android_screen(&mut self, dt: f32) {
        if self.android_powering {
            self.screen_power = (self.screen_power + dt / SCREEN_POWER_ON_S).min(1.0);
            self.gpu.set_screen_power(self.screen_power);
            if self.screen_power >= 1.0 {
                self.android_powering = false;
                if let Some(uri) = self.requested_uri.clone() {
                    self.android_handed = true;
                    self.android_lid = false;
                    self.android_since = Some(Instant::now());
                    self.play_time = 0.0;
                    crate::game::log_launch_timing(&format!("Android game handed over: {uri}{}",
                        if self.fresh_launch { ", afresh" } else { "" }));
                    ANDROID_FRESH.store(self.fresh_launch, Ordering::Release);
                    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(uri);
                }
            }
        }
        // The game's picture read after slot. came back (SlotModeService
        // brings slot. back as soon as it's taken): on the screen still on.
        if self.android_back_at.is_some() {
            let late = ANDROID_PICTURE.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some((pixels, width, height)) = late {
                self.gpu.upload_game_sized(&pixels, (width, height));
                crate::game::log_launch_timing(&format!("Android game's picture {width}x{height}, after its return"));
            }
        }
        if self.android_back_at.is_some_and(|at| at.elapsed().as_secs_f32() >= ANDROID_BACK_S) {
            self.android_back_at = None;
            crate::game::log_launch_timing("Android game left: screen off, eject");
            crate::frame_watch::cancel();
            self.screen_power = 1.0;
            self.gpu.set_screen_power(1.0);
            self.exiting_screen = true;
            self.eject_hold_remaining = EJECT_HOLD_S;
            self.last_cart_navigation = Instant::now();
            if self.inserted || self.progress > 0.0 { self.eject_sound_armed = true; }
            self.android_handed = false;
            self.android_lid = false;
            self.android_since = None;
            self.awaiting_game = false;
            self.inserted = false;
            self.a_down_at = None;
            self.fresh_launch = false;
            self.requested_uri = None;
            self.prepared_rom = None;
            *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// The RG Rotate shut over the Android game (on_lid_cover): its cover,
    /// as a game's, over the game's last picture; opened, once the cover
    /// is gone, Android has the game again, where it was. True: this
    /// frame is drawn.
    pub(super) fn step_android_lid(&mut self) -> bool {
        if !self.android_handed || !self.android_lid { return false; }
        if self.lid_covered || self.lid_t > 0.0 {
            let picture = ANDROID_PICTURE.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some((pixels, width, height)) = picture {
                self.gpu.upload_game_sized(&pixels, (width, height));
                crate::game::log_launch_timing(&format!("Android game's picture {width}x{height}, under the lid"));
            }
            self.draw_lid_game();
            return true;
        }
        self.android_lid = false;
        self.android_since = Some(Instant::now());
        self.screen_power = 1.0;
        self.gpu.set_screen_power(1.0);
        if let Some(uri) = self.requested_uri.clone() {
            crate::game::log_launch_timing(&format!("Rotate: lid opened: the Android game again: {uri}"));
            ANDROID_FRESH.store(false, Ordering::Release);
            *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(uri);
        }
        false
    }

    /// The cart going in: the core opens while it seats, so the game is ready
    /// when the cart is.
    pub(super) fn open_core_during_insert(&mut self) {
        // Mirror original Slot: the cartridge seats at 450ms and remains
        // seated until 730ms (or until the core is ready, if later).
        // Use the hold to initialize mGBA/gpSP and restore SRAM/auto-state
        // instead of running this work only AFTER the insertion has ended.
        if self.inserted && self.game.is_none() {
            // Read wall time, not accumulated clipped frame dt: a slow core
            // load must be hidden INSIDE the hold, not added after it.
            let inserted_for = self.insert_started.map_or(0.0, |t| t.elapsed().as_secs_f32());
            // An Android game: the cart seated, its screen comes on as a
            // game's (black), then Android starts it (step_android_screen).
            if inserted_for >= INSERT_S && self.awaiting_game && !self.android_handed
                && !self.android_powering
                && self.requested_uri.as_deref().and_then(crate::library::android_package).is_some() {
                self.android_powering = true;
                self.android_black_screen();
                self.record_recent();
                return;
            }
            let is_disc = self.current_cart_platform() == Platform::Psx;
            let open_at = if is_disc { DISC_LAUNCH_S } else { SEATED_AT };
            let start_at = if is_disc { DISC_LAUNCH_S } else { INSERT_S };
            let mut core_opened_now = false;
            if inserted_for >= open_at && self.a_down_at.is_none()
                && self.pending_game.is_none()
            {
                if let Some(local) = self.prepared_rom.take() {
                    core_opened_now = true;
                    crate::frame_watch::core_started();
                    let core_at = Instant::now();
                    self.prepare_game_core(&local);
                    crate::frame_watch::did(crate::frame_watch::WORK_CORE);
                    crate::frame_watch::core_prepared(core_at.elapsed());
                }
            }
            // Re-read wall time after core.load() and save-state import.
            let inserted_for = self.insert_started.map_or(0.0, |t| t.elapsed().as_secs_f32());
            if inserted_for < start_at && self.pending_game.is_some() && !core_opened_now {
                // The frame after the core opened, the cart still seated:
                // the coming screen is made ready (3.2 perf).
                self.ready_coming_screen();
            }
            if inserted_for >= start_at {
                if let Some(session) = self.pending_game.take() {
                    crate::game::log_launch_timing(&format!(
                        "Start CRT: {}ms since A (upstream target 730ms)",
                        self.insert_started.map_or(0, |at| at.elapsed().as_millis())
                    ));
                    crate::frame_watch::insert_done();
                    self.buttons = 0;
                    // RETROARCH resamples to 48kHz; open AudioTrack there once.
                    let ra_sync = !session.linked();
                    SAMPLE_RATE.store(if ra_sync { crate::ra_sync::OUTPUT_RATE }
                        else { session.sample_rate }, Ordering::Release);
                    self.ra_resampler.reset();
                    self.ra_sync_steps.reset();
                    let mut session = session;
                    // Said once the game is on screen, below.
                    let resume_refused = session.resume_refused();
                    let top = session.sun_top();
                    session.set_sun(self.current_emulation().sun(light_sensor(), top));
                    apply_motion(Some(&session), self.current_emulation().motion());
                    self.game = Some(session);
                    // A new game's first picture isn't mixed with the last one's.
                    self.frame_blend.reset();
                    self.play_time = 0.0;
                    // Focus and Recents were persisted during core
                    // preparation; avoid synchronous IO/rebuilding the
                    // carousel in the first game-frame callback.
                    self.game_accum = 0.0;
                    let look_at = Instant::now();
                    // The game's look is applied once, below, with its own
                    // screen size (apply_video_geometry): no look applied
                    // first with the last game's size (3.2 perf).
                    // The exact Slot upstream geometry: GB/GBC 160x144
                    // is centred within the 240x160 libretro canvas.
                    let platform = self.current_cart_platform();
                    // Read while the cart was seated, else now.
                    let ready = match self.screen_ready.take() {
                        Some(ready) => ready,
                        None => {
                            let session = self.game.as_ref().expect("game just set");
                            self.screen_settings(session)
                        }
                    };
                    let ScreenReady { mode, source, frame, square, view, intro } = ready;
                    self.video_mode = mode;
                    let reported = self.game.as_ref().map_or((0, 0), GameSession::frame_size);
                    crate::log_info(&format!("Screen size {:?} ({source}) for {platform:?}: core {}x{}, chosen for {}x{}, square {square}, panel {}x{}",
                        self.video_mode, reported.0, reported.1, frame.0, frame.1, panel_size().0, panel_size().1));
                    self.pokedaisy_view = view;
                    self.pokedaisy_intro = intro;
                    self.pokedaisy_menu = false;
                    self.pokedaisy_hud.clear();
                    let settings_ms = look_at.elapsed().as_millis();
                    self.refresh_custom_overlays();
                    self.tell_missing_custom_overlay();
                    let overlays_ms = look_at.elapsed().as_millis() - settings_ms;
                    // The player's shader looked at again for this game (its
                    // file may have changed): rebuilt only if it did.
                    if self.custom_shader_on.is_some() { self.custom_shader_on = Some(String::new()); }
                    self.apply_video_geometry();
                    // Each part apart (3.4.0-beta4: once 546 ms, unexplained).
                    crate::game::log_launch_timing(&format!(
                        "Screen on work: screen settings {settings_ms}ms, shader and look {}ms \
                        (player's overlays {overlays_ms}ms, screen and shader {}ms)",
                        look_at.elapsed().as_millis() - settings_ms,
                        look_at.elapsed().as_millis() - settings_ms - overlays_ms));
                    self.screen_power = 0.0;
                    self.exiting_screen = false;
                    self.gpu.set_screen_power(0.0);
                    PLAYING.store(true, Ordering::Release);
                    // Said once the game is on screen: said before, while the
                    // game wasn't playing yet, Android took the message for
                    // the shelf and it was lost (3.4.0-beta3: "1 cheat on"
                    // no longer showed). One message at a time: the state's
                    // first.
                    // A message Android asked for while the cart went in
                    // (RomM's save, an unreadable save folder) waited for the
                    // shelf the same way: it's said over the game instead.
                    let waiting = SHELF_TOAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
                        .filter(|(_, _, at)| at.elapsed() < Duration::from_secs(8))
                        .map(|(words, _, _)| words);
                    let cheats_on = self.game.as_ref().map_or(0, |game| game.cheats().len());
                    if resume_refused {
                        set_message("Incompatible save state — game started fresh.".into());
                    } else if crate::cheats::take_dropped() {
                        set_message("The game froze with its last cheats: they are off again.".into());
                    } else if let Some(words) = waiting {
                        set_message(words);
                    } else if cheats_on > 0 {
                        set_message(if cheats_on == 1 { "1 cheat on".into() }
                            else { format!("{cheats_on} cheats on") });
                    }
                }
            }
        }

    }

    /// What the shelf says when nothing is open: the scan's progress and the
    /// first-run and empty-library hints.
    pub(super) fn draw_shelf_hints(&mut self, commands: &mut Vec<Draw>) {
        // The onboarding keycap belongs to Slot's own rendering lifecycle,
        // never the Android overlay. No hint is drawn behind an open menu.
        if self.progress == 0.0 && matches!(self.overlay, ShelfOverlay::None) {
            let library_shown = self.shelves.iter().any(|s| !s.carts.is_empty());
            if status_has_bar(self.shelf_status) && library_shown {
                // Refresh Library: the scan shows top right, by the labels'
                // (Android's task rail), never over the carts.
            } else if status_has_bar(self.shelf_status) {
                self.draw_first_scan(commands);
            } else if self.shelf_status > 0 {
                let (tex, w, h) = self.shelf_status_faces[usize::from(self.shelf_status)];
                commands.push(Draw::Tex {
                    x: (out_w() as f32 - w as f32) / 2.0,
                    // Keep status text below the Android corner indicators.
                    y: 74.0,
                    w: w as f32, h: h as f32,
                    tex, alpha: 1.0,
                });
                {
                    // Exactly the upstream Slot START keycap; menus hide both
                    // messages and keycaps rather than leaving Android overlays.
                    let (tex,w)=if self.shelf_status==2 {
                        self.shelf_no_games_hint
                    } else {
                        self.shelf_status_start
                    };
                    commands.push(Draw::Tex {
                        x: (out_w() as f32 - w as f32) / 2.0,
                        y: 110.0,
                        w: w as f32, h: HINT_H as f32,
                        tex, alpha: 1.0,
                    });
                    if self.shelf_status==2 {
                        let (tex,w)=self.onboarding_note;
                        commands.push(Draw::Tex {
                            x: (out_w() as f32 - w as f32) / 2.0,
                            y: 140.0,
                            w: w as f32, h: HINT_H as f32,
                            tex, alpha: 0.76,
                        });
                    }
                }
            } else if self.shelves.iter().all(|s| s.carts.is_empty()) {
                if self.library_has_games &&
                    (!self.organization.hidden_games.is_empty() || !self.organization.hidden_systems.is_empty()) {
                    let (tex,w,h)=self.menu_textures[191];
                    commands.push(Draw::Tex {
                        x:(out_w() as f32 - w as f32 * 0.79)/2.0, y:74.0,
                        w:w as f32 * 0.79, h:h as f32 * 0.79, tex, alpha:1.0,
                    });
                    commands.push(Draw::Tex {
                        x:(out_w() as f32 - self.shelf_status_start.1 as f32)/2.0, y:110.0,
                        w:self.shelf_status_start.1 as f32, h:HINT_H as f32,
                        tex:self.shelf_status_start.0, alpha:1.0,
                    });
                } else {
                let (tex, w) = self.first_run_hint;
                // Shrunk just enough to fit a square screen (Siham 2026-11-09).
                let k = ((out_w() as f32 - 24.0) / w.max(1) as f32).min(1.0);
                let (w, h) = (w as f32 * k, HINT_H as f32 * k);
                commands.push(Draw::Tex {
                    x: (out_w() as f32 - w) / 2.0,
                    y: 34.0 + (HINT_H as f32 - h) / 2.0,
                    w,
                    h,
                    tex, alpha: 1.0,
                });
                let (tex,w)=self.onboarding_note;
                commands.push(Draw::Tex {
                    x: (out_w() as f32 - w as f32) / 2.0,
                    y: 64.0,
                    w: w as f32, h: HINT_H as f32,
                    tex, alpha: 0.76,
                });
                }
            }
        }
    }

    /// The clock, battery and task pill over the shelf. Returns the flags
    /// Android's own indicators read (SHELF_INDICATOR_FLAGS).
    pub(super) fn draw_shelf_chrome(&mut self, commands: &mut Vec<Draw>, chrome: bool, lid: bool) -> i32 {
        let mut indicator_flags = 0;
        if chrome {
            indicator_flags |= 1; // show upper indicators
            // Icons OFF (#154): Android draws none of them.
            let shown = !self.settings.icons_hidden;
            if shown && self.settings.show_wifi { indicator_flags |= 2; }
            if shown && self.settings.show_bluetooth { indicator_flags |= 4; }
            if shown && self.settings.show_integrations { indicator_flags |= 8; }
            let light=self.settings.appearance.def().light;
            if light { indicator_flags |= 16; } // theme ink for Android Wi-Fi/task glyphs
            // Settings > Status Bar: where the icons and the clock go. On
            // the same line they share it, the icons on the left.
            let near_square = near_square_panel();
            let clock_top = self.settings.clock_on_top || near_square;
            let icons_bottom = self.settings.icons_on_bottom && !near_square;
            let icons = !self.settings.icons_hidden && (self.settings.show_wifi
                || self.settings.show_bluetooth || self.settings.show_integrations);
            // Clock & Battery OFF (#154): the icons have their line alone.
            let clock_shown = !self.settings.clock_hidden;
            let grouped = icons && clock_shown && clock_top != icons_bottom;
            if icons_bottom { indicator_flags |= 32; }
            if grouped { indicator_flags |= 64; }
            if self.settings.apps_running_only { indicator_flags |= 128; }
            // Each line is inked for what is behind it, the icons as the
            // clock and battery: on the console bar, the bar's own ink; at
            // the top, black on a light wallpaper, white on a dark one.
            let top_dark = self.top_line_dark_ink();
            let line_dark = |bottom: bool| if bottom { self.footer_dark_ink() } else { top_dark };
            if line_dark(icons_bottom) { indicator_flags |= 256; }
            let dark_ink = line_dark(!clock_top);
            if dark_ink != self.footer_inked_dark { self.recolour_footer_text_to(dark_ink); }
            let (clock_w, battery_w) = if lid {
                // The closed Rotate grows them in their corners; the Black
                // cover hides them, the clocks show their own, and over a
                // cover the ink is white.
                if self.settings.rotate_shelf_cover < 3 {
                    let ink_dark = dark_ink && self.settings.rotate_shelf_cover == 0;
                    self.push_lid_status(ink_dark, 1.0, commands);
                }
                (0.0, 0.0)
            } else if !clock_shown {
                (0.0, 0.0)
            } else {
                slot_ui::draw_status_clock(clock_top,
                    self.battery, self.battery_face,
                    Some(if dark_ink {self.bolt_light_texture} else {self.bolt_texture}),
                    self.clock_face, slot_ui::footer_ink(dark_ink), commands)
            };
            // The task pill (beta39), by the battery: Android's icons go
            // before it.
            let battery_w = if lid { battery_w } else {
                let icons_top = icons && !icons_bottom;
                battery_w + self.draw_shelf_task_pill(clock_top, icons_top, battery_w, top_dark, commands)
            };
            // Sharing the line, the icons sit after the clock and before the
            // battery: Android places them from these widths (8 bits each).
            if grouped {
                indicator_flags |= (clock_w.round().clamp(0.0, 255.0) as i32) << 10;
                indicator_flags |= (battery_w.round().clamp(0.0, 255.0) as i32) << 18;
            }
        }
        indicator_flags
    }
}
