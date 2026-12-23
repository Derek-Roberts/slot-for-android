//! Run-Ahead, Preemptive Frames and rewind.
use super::*;

impl GameSession {
    pub fn mgba_flash_runahead_blocked(&self) -> bool { self.mgba_flash_runahead_guard }

    /// True once after Save & Eject kept the in-game save on disk.
    pub fn take_kept_flash_save(&mut self) -> bool { std::mem::take(&mut self.kept_flash_save) }

    pub fn sma4_runahead_blocked(&self) -> bool { self.sma4_runahead_guard }

    /// True only after prediction has mutated the core and full restoration
    /// failed. Treat all save paths as unsafe until a fresh session is loaded.
    pub fn runahead_rollback_failed(&self) -> bool { self.runahead_rollback_failed }

    /// Require two deliberate Exit actions before discarding a poisoned
    /// in-memory session. Do not touch existing on-disk checkpoints.
    pub fn confirm_rollback_discard(&mut self) -> bool {
        if !self.runahead_rollback_failed { return false; }
        if self.runahead_discard_confirm { true }
        else { self.runahead_discard_confirm = true; false }
    }

    /// bsnes: slot.'s Run-Ahead setting given to the core's own Run-Ahead,
    /// never while two play together. Called once a frame; the core reads
    /// it at its next frame.
    pub fn drive_core_runahead(&mut self, frames: u8) {
        if self.core_kind != Core::Bsnes { return; }
        let frames = if self.in_multiplayer() || self.link.is_some() { 0 } else { frames.min(4) };
        if frames == self.core_runahead { return; }
        self.core_runahead = frames;
        let value = if frames == 0 { "OFF".to_owned() } else { frames.to_string() };
        self.core.set_option("bsnes_run_ahead_frames", &value);
        log_launch_timing(&format!("bsnes Run-Ahead (in the core): {value}"));
    }

    pub fn runahead_supported(&self) -> bool {
        // PokeDaisy rebuilds its map past the screen's edges after every
        // state load: never a speculative frame (its redraw is held_redraw).
        // PS1 cores' multi-megabyte states (SwanStation ~11.5 MB, PCSX ReARMed ~4.25 MB)
        // are too heavy for Run-Ahead.
        !matches!(self.core_kind, Core::PokeDaisy | Core::SwanStation | Core::PcsxRearmed)
            && !self.mgba_flash_runahead_guard && !self.sma4_runahead_guard
            && !self.in_multiplayer()
            && self.link.is_none() && !self.runahead_unavailable
            && self.core.speculative_audio_supported()
    }

    /// Reset after each telemetry interval without touching persistent game state.
    pub(crate) fn take_runahead_probe(&mut self) -> RunaheadProbe {
        std::mem::take(&mut self.runahead_probe)
    }

    /// Roll back both standard libretro state and core-specific transient
    /// audio: gpSP's sound ring, or mGBA's converter/filter/queue sidecar.
    pub fn prepare_runahead(&mut self, buttons: u16, turbo: bool, frames: u8) {
        let started = Instant::now();
        self.runahead_video.clear();
        if frames == 0 || frames > 2
            || matches!(self.core_kind, Core::SwanStation | Core::PcsxRearmed)
            || self.runahead_rollback_failed || self.mgba_flash_runahead_guard ||
            self.sma4_runahead_guard ||
            self.runahead_unavailable || self.in_multiplayer() { return; }
        if self.prepare_runahead_second_instance(buttons, turbo, frames) { return; }
        if !self.core.speculative_audio_supported() {
            self.runahead_probe.failures += 1;
            self.runahead_unavailable = true;
            log_launch_timing("Run-Ahead disabled: core has no safe speculative audio support");
            return;
        }
        if let Err(error) = self.core.serialize_into(&mut self.runahead_state) {
            self.runahead_probe.failures += 1;
            self.runahead_unavailable = true;
            log_launch_timing(&format!("Run-Ahead disabled: serialize failed: {error}"));
            return;
        }
        if let Err(error) = self.core.capture_speculative_audio() {
            self.runahead_probe.failures += 1;
            self.runahead_unavailable = true;
            log_launch_timing(&format!("Run-Ahead disabled: audio snapshot failed: {error}"));
            return;
        }
        let snapshot_us = started.elapsed().as_micros() as u64;
        let predicted = Instant::now();
        let pressed = ButtonMask(buttons);
        // Turbo flips every three REAL frames. Each predicted frame must
        // sample its own future phase; reusing one mask for all offsets
        // predicts incorrect key presses across a three-frame boundary.
        for future in 0..frames {
            let frame = self.frame_count.wrapping_add(u32::from(future));
            let mapped = self.pad(0, pressed, turbo, frame);
            let port2 = self.port2_at(turbo, frame);
            self.core.set_port2(port2);
            self.core.run_speculative_frame(mapped);
            // Discard predicted audio without reallocating libretro's buffer.
            self.core.discard_audio();
        }
        self.runahead_video.extend_from_slice(self.core.video_xrgb8888());
        self.runahead_size = self.core.video_size();
        let speculative_us = predicted.elapsed().as_micros() as u64;
        let restore_started = Instant::now();
        let restored = self.core.restore_speculative_state(&self.runahead_state)
            .and_then(|_| self.core.restore_speculative_audio());
        let restore_us = restore_started.elapsed().as_micros() as u64;
        self.runahead_probe.calls = self.runahead_probe.calls.saturating_add(1);
        self.runahead_probe.snapshots_us += snapshot_us;
        self.runahead_probe.speculative_us += speculative_us;
        self.runahead_probe.restores_us += restore_us;
        self.runahead_probe.max_us = self.runahead_probe.max_us.max(
            started.elapsed().as_micros() as u64);
        if let Err(error) = restored {
            self.runahead_probe.failures += 1;
            // A speculative frame HAS mutated the core. Disabling Run-Ahead
            // alone would continue gameplay and silently overwrite a valid
            // save with the wrong timeline. Fail CLOSED: freeze the session,
            // reject every automatic/export/manual/periodic save and only
            // allow a separately confirmed discard without writing.
            self.runahead_video.clear();
            self.runahead_unavailable = true;
            self.runahead_rollback_failed = true;
            log_launch_timing(&format!(
                "Run-Ahead ROLLBACK FAILED: session quarantined, ALL saves disabled: {error}"));
        }

    }

    /// RetroArch "second instance" Run-Ahead. Returns false when the copy is
    /// unavailable, so the caller uses the single-instance path instead.
    /// The real core is only serialized, never rewound: a failure here can
    /// never corrupt the real timeline.
    pub(super) fn prepare_runahead_second_instance(&mut self, buttons: u16, turbo: bool, frames: u8) -> bool {
        if self.runahead_secondary_unavailable { return false; }
        let started = Instant::now();
        if self.runahead_secondary.is_none() {
            let Some(spec) = self.runahead_secondary_spec.as_ref() else {
                self.runahead_secondary_unavailable = true;
                return false;
            };
            let battery = self.core.save_ram_verified().ok().flatten();
            match crate::runahead_secondary::open(spec, battery.as_deref()) {
                Ok(copy) => {
                    log_launch_timing(&format!(
                        "Run-Ahead second instance ready in {}ms", started.elapsed().as_millis()));
                    self.runahead_secondary = Some(copy);
                    if !self.cheats.is_empty() { self.apply_cheats(); }
                    if self.solar.is_some() {
                        let luminance = self.sun_luminance.unwrap_or_else(||
                            crate::emulation::lux_luminance(slot_retro::sensors::illuminance()));
                        if let Some(copy) = self.runahead_secondary.as_mut() { copy.set_sun(luminance); }
                    }
                }
                Err(error) => {
                    self.runahead_secondary_unavailable = true;
                    log_launch_timing(&format!(
                        "Run-Ahead second instance unavailable, using single instance: {error}"));
                    return false;
                }
            }
        }
        if let Err(error) = self.core.serialize_into(&mut self.runahead_state) {
            self.runahead_probe.failures += 1;
            self.runahead_unavailable = true;
            log_launch_timing(&format!("Run-Ahead disabled: serialize failed: {error}"));
            return true;
        }
        let snapshot_us = started.elapsed().as_micros() as u64;
        let predicted = Instant::now();
        let pressed = ButtonMask(buttons);
        // Turbo flips every three REAL frames; each predicted frame samples
        // its own future phase, exactly like the single-instance path.
        let mut inputs = [(ButtonMask::default(), ButtonMask::default()); 2];
        for future in 0..usize::from(frames) {
            let frame = self.frame_count.wrapping_add(future as u32);
            inputs[future] = (self.pad(0, pressed, turbo, frame),
                self.port2_at(turbo, frame));
        }
        let copy = self.runahead_secondary.as_deref_mut().expect("booted above");
        match crate::runahead_secondary::predict(copy, &self.runahead_state,
            &inputs[..usize::from(frames)]) {
            Ok((video, size)) => {
                self.runahead_video.extend_from_slice(video);
                self.runahead_size = size;
            }
            Err(error) => {
                // Only the copy is affected: drop it and keep playing.
                self.runahead_probe.failures += 1;
                self.runahead_secondary = None;
                self.runahead_secondary_unavailable = true;
                log_launch_timing(&format!(
                    "Run-Ahead second instance stopped, using single instance: {error}"));
                return false;
            }
        }
        let speculative_us = predicted.elapsed().as_micros() as u64;
        self.runahead_probe.calls = self.runahead_probe.calls.saturating_add(1);
        self.runahead_probe.second_instance_calls =
            self.runahead_probe.second_instance_calls.saturating_add(1);
        self.runahead_probe.snapshots_us += snapshot_us;
        self.runahead_probe.speculative_us += speculative_us;
        self.runahead_probe.max_us = self.runahead_probe.max_us.max(
            started.elapsed().as_micros() as u64);
        true
    }

    /// RetroArch "Preemptive Frames" instead of Run-Ahead: `frames` real
    /// frames are kept and replayed when the buttons change. 0 turns it off.
    /// The Run-Ahead guards apply: Pokémon FLASH1M, SMA4, Link, and cores
    /// whose audio cannot be rolled back.
    pub fn set_preemptive_frames(&mut self, frames: u8) {
        let allowed = !self.runahead_rollback_failed && !self.runahead_unavailable
            && self.core_kind != Core::PokeDaisy
            && !self.mgba_flash_runahead_guard && !self.sma4_runahead_guard
            && !self.in_multiplayer()
            && self.core.speculative_audio_supported();
        self.preempt.set_frames(if allowed { usize::from(frames) } else { 0 });
    }

    /// Before each real solo frame: replay the window with the new buttons
    /// if they changed, then keep the state this frame starts from. False
    /// only when a rollback failed and the session was quarantined.
    pub(super) fn preempt_before_frame(&mut self, buttons: u16, turbo: bool) -> bool {
        let n = self.preempt.frames();
        if n == 0 || self.in_multiplayer() { return true; }
        let input = (self.both_ports(buttons), turbo);
        if self.preempt.needs_rollback(input) {
            let started = Instant::now();
            // The replayed frames rewrite the last n frames with the new
            // buttons; their audio was already played and is dropped. The
            // Run-Ahead audio sidecar is NOT restored afterwards: it holds
            // the old timeline's sound channels, and restoring it would
            // silence a sound the new buttons just started (a GB jump sound
            // heard frames late). After the replay the core's audio already
            // belongs to the new timeline, as in RetroArch.
            // gpSP zeroes its mixer ring on every load: the sound already
            // mixed for the coming frames was lost at each button change (a
            // cut while playing). The ring kept with the window's first
            // state goes back right after that state, before the replay.
            let pressed = ButtonMask(buttons);
            let first = self.frame_count.wrapping_sub(n as u32);
            let mut replayed = self.core.restore_speculative_state(self.preempt.state(0))
                .and_then(|_| self.core.restore_audio_sidecar(self.preempt.audio(0)));
            for k in 0..n {
                if replayed.is_err() { break; }
                if k > 0 {
                    replayed = self.core.serialize_into(self.preempt.state_mut(k))
                        .and_then(|_| self.core.capture_audio_sidecar(self.preempt.audio_mut(k)).map(|_| ()));
                }
                if replayed.is_err() { break; }
                let frame = first.wrapping_add(k as u32);
                let port2 = self.port2_at(turbo, frame);
                self.core.set_port2(port2);
                let mapped = self.pad(0, pressed, turbo, frame);
                self.core.run_speculative_frame(mapped);
                self.core.discard_audio();
            }
            let elapsed_us = started.elapsed().as_micros() as u64;
            self.runahead_probe.preemptive_rollbacks =
                self.runahead_probe.preemptive_rollbacks.saturating_add(1);
            self.runahead_probe.restores_us += elapsed_us;
            self.runahead_probe.max_us = self.runahead_probe.max_us.max(elapsed_us);
            if let Err(error) = replayed {
                // The core is somewhere inside the window: fail closed
                // exactly like a failed Run-Ahead rollback.
                self.runahead_probe.failures += 1;
                self.runahead_unavailable = true;
                self.runahead_rollback_failed = true;
                self.preempt.set_frames(0);
                log_launch_timing(&format!(
                    "Preemptive Frames ROLLBACK FAILED: session quarantined, ALL saves disabled: {error}"));
                return false;
            }
        }
        let started = Instant::now();
        let kept = self.core.serialize_into(self.preempt.push(input))
            .and_then(|_| self.core.capture_audio_sidecar(self.preempt.last_audio_mut()).map(|_| ()));
        if let Err(error) = kept {
            self.runahead_probe.failures += 1;
            self.runahead_unavailable = true;
            self.preempt.set_frames(0);
            log_launch_timing(&format!("Preemptive Frames disabled: serialize failed: {error}"));
            return true;
        }
        self.runahead_probe.calls = self.runahead_probe.calls.saturating_add(1);
        self.runahead_probe.snapshots_us += started.elapsed().as_micros() as u64;
        true
    }

    pub fn rewind_step(&mut self) -> bool {
        if self.runahead_rollback_failed || self.in_multiplayer() { return false; }
        self.runahead_video.clear();
        self.preempt.clear();
        // Rewind is a real state restoration: finish any older disk snapshot
        // once before moving the core backward in time.
        self.flush_periodic_battery();
        let Some(previous) = self.rewind.pop() else { return false; };
        if let Err(error) = self.core.unserialize(&previous) {
            // A failed state restore must never silently eject the cartridge.
            // Leave the game alive and surface a diagnostic for real-device QA.
            log_launch_timing(&format!(
                "Rewind state restore was refused; staying in game: {error}"));
            return false;
        }
        // Match original Slot's rewind: force frame rendering (never inherit
        // an FF/speculative frame-skip state) before refreshing the picture.
        self.core.set_frame_skip(false);
        self.core.set_port2(ButtonMask::default());
        self.core.run_frame(ButtonMask(0));
        let _ = self.core.take_audio();
        self.rewind_frames = 0;
        true
    }

    pub fn rewind_fill(&self) -> u8 {
        self.rewind.fill()
    }
}
