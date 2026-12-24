use std::fmt;
use std::path::Path;

use crate::link::Link;
use crate::rumble::Rumble;

pub const GBA_W: u32 = 240;
pub const GBA_H: u32 = 160;

#[derive(Copy, Clone, Default, PartialEq, Eq, Debug)]
pub struct ButtonMask(pub u16);

impl ButtonMask {
    pub const B: u16 = 1 << 0;
    pub const Y: u16 = 1 << 1;
    pub const SELECT: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const DOWN: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 6;
    pub const RIGHT: u16 = 1 << 7;
    pub const A: u16 = 1 << 8;
    pub const X: u16 = 1 << 9;
    pub const L: u16 = 1 << 10;
    pub const R: u16 = 1 << 11;
    pub const L2: u16 = 1 << 12;
    pub const R2: u16 = 1 << 13;
    /// The left stick click: PokeDaisy's quick menu.
    pub const L3: u16 = 1 << 14;
    pub const R3: u16 = 1 << 15;

    pub fn without_turbo(self) -> ButtonMask {
        ButtonMask(self.0 & !(Self::X | Self::Y))
    }

    pub fn turbo(self, frame: u32) -> ButtonMask {
        let mut mask = self.0 & !(Self::X | Self::Y);
        if (frame / 3).is_multiple_of(2) {
            if self.0 & Self::X != 0 {
                mask |= Self::A;
            }
            if self.0 & Self::Y != 0 {
                mask |= Self::B;
            }
        }
        ButtonMask(mask)
    }
}

/// One port's analog sticks as libretro reads them: left x, left y, right x,
/// right y, each `-0x8000..=0x7fff` with left and up negative.
pub type Sticks = [i16; 4];

#[derive(Copy, Clone, Debug)]
pub struct AvInfo {
    pub fps: f64,
    pub sample_rate: f64,
}

#[derive(Debug)]
pub enum CoreError {
    Io(std::io::Error),
    Load(String),
    Unsupported(String),
    State(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Io(e) => write!(f, "io: {e}"),
            CoreError::Load(m) => write!(f, "load: {m}"),
            CoreError::Unsupported(m) => write!(f, "unsupported: {m}"),
            CoreError::State(m) => write!(f, "state: {m}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e)
    }
}

/// PokeDaisy's field HUD as it last sent it (PD_ENV_SET_HUD): its own
/// picture (RGBA, straight alpha), its box in the core's canvas (x, y, w, h)
/// and how it fills it: 100 the whole box, 50 each quarter at its corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdHud {
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
    pub area: [i32; 4],
    pub pct: i32,
    pub active: bool,
}

/// How fast the frontend runs the game, for a core that asks (libretro's
/// throttle state): PokeDaisy draws less under fast-forward and keeps its
/// ZOOM while rewinding.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Throttle {
    #[default]
    Normal,
    FastForward,
    Rewinding,
}

pub trait RetroCore: Send {
    /// Copies the physical GBA IWRAM (0x8000), EWRAM (0x40000), and
    /// cartridge SRAM (0x10000) into a bounded 0x58000-byte snapshot.
    /// Returns the valid byte counts; never treat missing RAM as a zero.
    /// GBA only: GB/GBC need distinct RA console memory maps.
    /// Called exclusively on the libretro/GL thread between frames.
    fn achievement_memory(&self, _ram: &mut [u8]) -> [usize; 3] {
        [0; 3]
    }
    /// Game Boy consoles use their own memory-space, not the GBA layout.
    /// The coverage mask prevents unwritten or unmapped addresses from being
    /// incorrectly evaluated as zero-valued achievement conditions.
    fn achievement_memory_for_console(
        &self, ram: &mut [u8], _coverage: &mut [u8], _console: u32
    ) -> [usize; 3] {
        self.achievement_memory(ram)
    }
    fn load(&mut self, rom: &Path) -> Result<(), CoreError>;
    fn run_frame(&mut self, input: ButtonMask);
    /// A speculative video-only frame. Wrappers must not dispatch gameplay events,
    /// achievements or save notifications from this provisional timeline.
    fn run_speculative_frame(&mut self, input: ButtonMask) {
        self.run_frame(input);
    }
    fn run_frame_linked(&mut self, p1: ButtonMask, _p2: ButtonMask) {
        self.run_frame(p1);
    }
    /// A second local player's buttons, used by every following solo frame
    /// (real or speculative) until changed. Cores with one player ignore it.
    fn set_port2(&mut self, _input: ButtonMask) {}
    /// Analog stick positions for `port` (left x/y, right x/y).
    fn set_sticks(&mut self, _port: usize, _sticks: Sticks) {}
    /// The finger on the picture for a core that reads a touchscreen
    /// (libretro's pointer): -0x7fff to 0x7fff across, and down or not.
    fn set_pointer(&mut self, _x: i16, _y: i16, _pressed: bool) {}
    /// How fast the game runs, for a core that asks (PokeDaisy).
    fn set_throttle(&mut self, _throttle: Throttle) {}
    /// PokeDaisy: the next frame draws the game again as it is, without
    /// running it (slot.'s menu shows a change on the paused game).
    fn set_hold(&mut self, _hold: bool) {}
    /// PokeDaisy: the view its companion picked since the last call
    /// ("original", "expand", "zoomN").
    fn take_pd_view(&mut self) -> Option<String> { None }
    /// PokeDaisy: its companion or quick menu is over the game.
    fn pd_menu(&self) -> bool { false }
    /// PokeDaisy: its HUD, when it changed since the last call.
    fn take_pd_hud(&mut self) -> Option<PdHud> { None }
    /// Reject incomplete native GB/GBC lockstep frames before advancing netplay.
    fn link_step_fault(&self) -> bool { false }
    /// The game ended itself (libretro's SHUTDOWN).
    fn shut_down(&self) -> bool { false }
    fn set_option(&mut self, _key: &str, _value: &str) {}
    /// The cheats to play with, replacing any before: each a code as the
    /// cheat files give it ("+" between the lines of a multi-line code).
    /// An empty list turns every cheat off.
    fn set_cheats(&mut self, _codes: &[String]) {}
    /// Cheats a core offers as its own options (FinalBurn Neo): key, name
    /// and values, the first value being off. `set_cheats` takes one on as
    /// `option:<key>=<value>`.
    fn option_cheats(&self) -> Vec<(String, String, Vec<String>)> { Vec::new() }
    /// A solar cartridge's light, 0..=255 (mGBA's own levels stop at 205).
    fn set_sun(&mut self, _luminance: u8) {}
    fn set_frame_skip(&mut self, _skip: bool) {}
    fn video_xrgb8888(&self) -> &[u8];
    /// Width and height of `video_xrgb8888`: the 240x160 canvas, or a home
    /// console frame at the size its core produced.
    fn video_size(&self) -> (u32, u32) { (GBA_W, GBA_H) }
    /// The picture's display aspect the core reports (0: none).
    fn display_aspect(&self) -> f32 { 0.0 }
    fn take_audio(&mut self) -> Vec<i16>;
    /// Drop speculative audio without moving the core's output buffer.
    fn discard_audio(&mut self) { let _ = self.take_audio(); }
    /// Optional reusable audio storage for worker-wrapped libretro cores.
    fn recycle_audio(&mut self, _audio: Vec<i16>) {}
    fn serialize(&mut self) -> Result<Vec<u8>, CoreError>;
    /// Reuse a caller-owned buffer for per-frame speculative snapshots.
    /// The fallback preserves compatibility with existing RetroCore mocks.
    fn serialize_into(&mut self, output: &mut Vec<u8>) -> Result<(), CoreError> {
        *output = self.serialize()?;
        Ok(())
    }
    fn unserialize(&mut self, data: &[u8]) -> Result<(), CoreError>;
    /// Revert speculative execution without announcing a user timeline jump.
    fn restore_speculative_state(&mut self, data: &[u8]) -> Result<(), CoreError> {
        self.unserialize(data)
    }
    /// Sidecars capture mutable state deliberately omitted from ordinary
    /// save states (notably gpSP's internal audio mixer ring). They are
    /// never written into a RetroArch-compatible state file.
    fn speculative_audio_supported(&self) -> bool { true }
    fn capture_speculative_audio(&mut self) -> Result<(), CoreError> { Ok(()) }
    fn restore_speculative_audio(&mut self) -> Result<(), CoreError> { Ok(()) }
    /// Preemptive Frames: the audio sidecar kept with each state of the
    /// window, put back right after that state is loaded, before the replay
    /// (gpSP zeroes its mixer ring on every load: the sound already mixed
    /// for the next frames was lost, a cut at each button change). False
    /// when the core needs none; `out` is then left empty.
    fn capture_audio_sidecar(&mut self, out: &mut Vec<u8>) -> Result<bool, CoreError> {
        out.clear();
        Ok(false)
    }
    fn restore_audio_sidecar(&mut self, _from: &[u8]) -> Result<(), CoreError> { Ok(()) }
    fn save_ram(&self) -> Option<Vec<u8>>;
    /// Strict, current-timeline battery snapshot. mGBA's usual libretro
    /// memory pointer may remain stale after savestate masking; the official
    /// KPA core exposes its actual active savedata via a read-only clone.
    /// Unknown cores retain the existing behavior without changing formats.
    fn save_ram_verified(&self) -> Result<Option<Vec<u8>>, CoreError> {
        Ok(self.save_ram())
    }
    fn load_save_ram(&mut self, data: &[u8]) -> Result<(), CoreError>;
    /// Optional libretro RETRO_MEMORY_RTC (Game Boy / Color battery clock).
    fn save_rtc(&self) -> Option<Vec<u8>> { None }
    fn load_rtc(&mut self, _data: &[u8]) -> Result<(), CoreError> {
        Err(CoreError::Unsupported("core exposes no RTC".into()))
    }
    fn av_info(&self) -> AvInfo;
    fn rumble(&self) -> Rumble {
        Rumble::default()
    }
    fn net(&self) -> Link {
        Link::default()
    }
    /// Core must have registered libretro netpacket callbacks; the default
    /// mock/foreign core cannot silently pretend to support wireless linking.
    fn supports_netpacket(&self) -> bool { false }
    fn start_link(&mut self, _client_id: u16) {}
    /// Reject sessions when the core refuses a peer (e.g. serial mode
    /// disabled), rather than displaying a false "Connected" message.
    fn try_start_link(&mut self, client_id: u16) -> bool {
        self.start_link(client_id);
        self.net().is_active()
    }
    fn pump_link(&mut self) {}
    fn stop_link(&mut self) {}
    /// Number of discs in the core's tray (0 when the core has no disc control).
    fn disc_count(&self) -> usize { 0 }
    /// Zero-based index of the currently inserted disc.
    fn disc_index(&self) -> usize { 0 }
    /// Human-readable label for a disc slot, when the core exposes one.
    fn disc_label(&self, _index: usize) -> Option<String> { None }
    /// Eject the current disc, select `index`, and close the tray.
    fn swap_disc(&mut self, _index: usize) -> Result<(), CoreError> {
        Err(CoreError::Unsupported("core has no disc tray".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder(Vec<ButtonMask>);

    impl RetroCore for Recorder {
        fn load(&mut self, _rom: &Path) -> Result<(), CoreError> {
            Ok(())
        }
        fn run_frame(&mut self, input: ButtonMask) {
            self.0.push(input);
        }
        fn video_xrgb8888(&self) -> &[u8] {
            &[]
        }
        fn take_audio(&mut self) -> Vec<i16> {
            Vec::new()
        }
        fn serialize(&mut self) -> Result<Vec<u8>, CoreError> {
            Ok(Vec::new())
        }
        fn unserialize(&mut self, _data: &[u8]) -> Result<(), CoreError> {
            Ok(())
        }
        fn save_ram(&self) -> Option<Vec<u8>> {
            None
        }
        fn load_save_ram(&mut self, _data: &[u8]) -> Result<(), CoreError> {
            Ok(())
        }
        fn av_info(&self) -> AvInfo {
            AvInfo {
                fps: 60.0,
                sample_rate: 48_000.0,
            }
        }
    }

    #[test]
    fn a_core_without_link_mode_runs_player_1_alone() {
        let mut core = Recorder::default();
        core.run_frame_linked(ButtonMask(ButtonMask::A), ButtonMask(ButtonMask::B));
        assert_eq!(core.0, vec![ButtonMask(ButtonMask::A)]);
    }

    #[test]
    fn button_mask_l2_r2_r3_match_libretro_joypad_bits_and_survive_turbo() {
        assert_eq!(ButtonMask::L2, 1 << 12);
        assert_eq!(ButtonMask::R2, 1 << 13);
        assert_eq!(ButtonMask::L3, 1 << 14);
        assert_eq!(ButtonMask::R3, 1 << 15);
        let held = ButtonMask(ButtonMask::L2 | ButtonMask::R2 | ButtonMask::R3 | ButtonMask::X);
        assert_eq!(
            held.without_turbo(),
            ButtonMask(ButtonMask::L2 | ButtonMask::R2 | ButtonMask::R3)
        );
        assert_eq!(
            held.turbo(0),
            ButtonMask(ButtonMask::L2 | ButtonMask::R2 | ButtonMask::R3 | ButtonMask::A)
        );
    }

    #[test]
    fn cartridge_core_defaults_report_no_disc_tray() {
        let mut core = Recorder::default();
        assert_eq!(core.disc_count(), 0);
        assert_eq!(core.disc_index(), 0);
        assert_eq!(core.disc_label(0), None);
        assert!(matches!(core.swap_disc(0), Err(CoreError::Unsupported(_))));
    }
}
