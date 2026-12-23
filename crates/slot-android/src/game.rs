//! Native libretro mGBA / gpSP game session. All core calls occur on GLSurfaceView's GL thread.
//! Android's SAF bridge materializes a **bounded private cache** copy of each selected ROM.
#[cfg(test)]
mod runahead_tests;
use crate::pokemon_flash::pokemon_flash_complete_bank_count;
use slot_retro::{ButtonMask, LibretroCore, RetroCore, LinkChannel};
use crate::link::kind::LinkKind;
use crate::link::play::{Frame as LinkFrame, LinkError, LinkPlay};
use crate::link::multiplayer::Role;
use slot_store::{atomic_write, Core, Platform, StateEntry, StateRing, stamp_now, format_stamp, RING_MAX};
use crate::thumb;
use crate::retroarch_state;
use crate::rewind::{RewindThread, REWIND_BYTES};
use crate::battery_writer::{BatterySnapshot, BatteryWriter};
use std::path::{Path, PathBuf};
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char,
        text: *const std::ffi::c_char) -> i32;
}

pub(crate) fn log_launch_timing(message: &str) {
    crate::journal('I', message);
    #[cfg(target_os = "android")]
    if let Ok(text) = std::ffi::CString::new(message) {
        unsafe {
            __android_log_write(4, c"Slot".as_ptr(), text.as_ptr());
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("Slot: {message}");
}


// A Link core must NEVER become a standalone emulator after End Link,
// peer loss or Android sleep. The private GBA state is a multiplayer-only
// timeline. Resume requires safe Eject followed by a new solo core launch.
fn emulation_may_advance(link_touched: bool, link_active: bool) -> bool {
    !link_touched || link_active
}

const SRAM_PERIOD: Duration = Duration::from_secs(30);
const REWIND_CAPTURE_FRAMES: u8 = 6; // 10 states/second at the original GBA FPS
const UNDO_WINDOW: Duration = Duration::from_secs(30);
/// Frames a paused redraw runs before showing its picture (see
/// `redraw_paused`): enough for every 3.0 core to show its new look.
const PAUSED_REDRAW_FRAMES: usize = 4;

/// Read/reset on the renderer's GL thread only; no extra ROM/core work.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct RunaheadProbe {
    pub calls: u32,
    pub snapshots_us: u64,
    pub speculative_us: u64,
    pub restores_us: u64,
    pub max_us: u64,
    pub failures: u32,
    /// Calls served by the second-instance prediction core.
    pub second_instance_calls: u32,
    /// Preemptive Frames rollbacks (one per button change).
    pub preemptive_rollbacks: u32,
}

/// F8: WALL time spent inside the core and synchronous rewind work or
/// optional battery capture on the GL owner, measured once per real step.
/// Never infer hardware GPU or EGL swap timing from these values.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameStepTimings {
    pub core_us: u64,
    pub rewind_work_us: u64,
    pub periodic_battery_us: u64,
}

/// Cartridge header code, not a localized filename: FireRed, LeafGreen,
/// Emerald, Ruby and Sapphire, across original game-code regions.
fn pokemon_gen3_flash_code(code: &[u8; 4]) -> bool {
    [b"BPR", b"BPG", b"BPE", b"AXV", b"AXP"]
        .iter().any(|prefix| code.starts_with(*prefix))
}
/// Drill Dozer has its own cartridge rumble motor. Forcing Game Boy Player
/// rumble for this ROM can interfere with mGBA's one-frame speculative path.
/// Limit the experimental bypass to physical cartridge header V49*, not titles
/// or filenames; gpSP and all other mGBA games retain their current options.
///
/// GBA Video carts (game code M...) show the Game Boy Player screen and wait
/// there forever when mGBA says it is one: they never get it (Siham
/// 2026-11-10, Pokémon Vol. 1), and they have no rumble to lose.
fn drill_dozer_mgba_gbp_bypass(rom: &Path, which: Core, platform: Platform) -> bool {
    if which != Core::Mgba || platform != Platform::Gba { return false; }
    let Ok(mut file) = std::fs::File::open(rom) else { return false; };
    if file.seek(SeekFrom::Start(0xAC)).is_err() { return false; }
    let mut code = [0u8; 4];
    file.read_exact(&mut code).is_ok() && no_game_boy_player(&code)
}
fn no_game_boy_player(code: &[u8; 4]) -> bool {
    let video = code[0] == b'M' && code[1..].iter().all(u8::is_ascii_alphanumeric);
    video || (code.starts_with(b"V49") && code[3].is_ascii_uppercase())
}

/// The core's own PCM rate, never altered except for absurd values. mGBA
/// emits Game Boy / Color audio at 131072Hz: the old 96kHz ceiling played it
/// 27% slow (and, once the queue filled, chopped) in every pacing mode, and
/// made RETROARCH resample it for the wrong rate. AudioTrack takes up to
/// 192kHz on every Android this app supports (minSdk 31).
pub(crate) fn core_sample_rate(reported: i32) -> i32 {
    reported.clamp(8_000, 192_000)
}

/// Gambatte refuses MBC7 cartridges (Kirby Tilt 'n' Tumble, Command
/// Master): their tilt sensor only runs on mGBA.
pub fn gambatte_cannot_run(rom: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(rom) else { return false; };
    if file.seek(SeekFrom::Start(0x147)).is_err() { return false; }
    let mut cart = [0u8; 1];
    file.read_exact(&mut cart).is_ok() && cart[0] == 0x22
}

/// gpSP emulates no cartridge sensor: Boktai's solar sensor, the tilt
/// of Yoshi Topsy-Turvy and Koro Koro Puzzle, WarioWare: Twisted!'s gyro.
/// These games only run on mGBA.
pub fn gpsp_cannot_run(rom: &Path) -> bool {
    const SENSOR_GAMES: [&[u8; 3]; 6] = [b"U3I", b"U32", b"U33", b"KYG", b"KHP", b"RZW"];
    let Ok(mut file) = std::fs::File::open(rom) else { return false; };
    if file.seek(SeekFrom::Start(0xAC)).is_err() { return false; }
    let mut code = [0u8; 3];
    file.read_exact(&mut code).is_ok() && SENSOR_GAMES.contains(&&code)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Solar { Boktai1, Later }

/// Boktai 1, 2 and 3: cartridges with a solar sensor, which only mGBA
/// emulates.
fn solar_cart(rom: &Path, which: Core, platform: Platform) -> Option<Solar> {
    if which != Core::Mgba || platform != Platform::Gba { return None; }
    let mut file = std::fs::File::open(rom).ok()?;
    file.seek(SeekFrom::Start(0xAC)).ok()?;
    let mut code = [0u8; 4];
    file.read_exact(&mut code).ok()?;
    if code.starts_with(b"U3I") { Some(Solar::Boktai1) }
    else if code.starts_with(b"U32") || code.starts_with(b"U33") { Some(Solar::Later) }
    else { None }
}

/// A Neo Geo Pocket Color game (byte 0x23 of its header is 0x10, 0x00 for
/// the black and white Neo Geo Pocket) or a WonderSwan Color one (the
/// footer's second byte, the console it needs, is 1). Read from the ROM,
/// whatever its file is called.
pub fn colour_cart(platform: Platform, rom: &Path) -> bool {
    let read = |from: SeekFrom| -> std::io::Result<u8> {
        let mut file = std::fs::File::open(rom)?;
        file.seek(from)?;
        let mut byte = [0u8; 1];
        file.read_exact(&mut byte)?;
        Ok(byte[0])
    };
    match platform {
        Platform::Ngp => read(SeekFrom::Start(0x23)).is_ok_and(|b| b == 0x10),
        Platform::Ws => read(SeekFrom::End(-9)).is_ok_and(|b| b & 1 != 0),
        _ => false,
    }
}

/// A WonderSwan game made to be held upright: bit 0 of the flags byte in
/// the footer, the ROM's last 10 bytes (Mednafen reads it there too).
pub fn ws_upright(rom: &Path) -> bool {
    let footer = || -> std::io::Result<[u8; 10]> {
        let mut file = std::fs::File::open(rom)?;
        file.seek(SeekFrom::End(-10))?;
        let mut footer = [0u8; 10];
        file.read_exact(&mut footer)?;
        Ok(footer)
    };
    footer().is_ok_and(|f| f[6] & 1 != 0)
}

/// Tilt and gyro cartridges, which only mGBA emulates: Yoshi Topsy-Turvy
/// and Koro Koro Puzzle (tilt), WarioWare: Twisted! (gyro), and the Game
/// Boy Color MBC7 carts, Kirby Tilt 'n' Tumble's.
fn motion_cart(rom: &Path, which: Core, platform: Platform) -> bool {
    if which != Core::Mgba { return false; }
    let Ok(mut file) = std::fs::File::open(rom) else { return false; };
    match platform {
        Platform::Gba => {
            let mut code = [0u8; 3];
            file.seek(SeekFrom::Start(0xAC)).is_ok() && file.read_exact(&mut code).is_ok()
                && [b"KYG", b"KHP", b"RZW"].contains(&&code)
        }
        Platform::Gb | Platform::Gbc => {
            let mut cart = [0u8; 1];
            file.seek(SeekFrom::Start(0x147)).is_ok() && file.read_exact(&mut cart).is_ok()
                && cart[0] == 0x22
        }
        _ => false,
    }
}

fn sma4_runahead_guard(rom: &Path, platform: Platform) -> bool {
    if platform != Platform::Gba { return false; }
    let Ok(mut file) = std::fs::File::open(rom) else { return false; };
    if file.seek(SeekFrom::Start(0xAC)).is_err() { return false; }
    let mut code = [0u8; 4];
    file.read_exact(&mut code).is_ok()
        && code.starts_with(b"AX4") && code[3].is_ascii_uppercase()
}

fn mgba_flash_runahead_guard(rom: &Path, which: Core, platform: Platform) -> bool {
    // PokeDaisy is mGBA too, and plays the same Flash (mGBA's own file).
    if !matches!(which, Core::Mgba | Core::PokeDaisy) || platform != Platform::Gba { return false; }
    let Ok(mut file) = std::fs::File::open(rom) else { return false; };
    if file.seek(SeekFrom::Start(0xAC)).is_err() { return false; }
    let mut code = [0u8; 4];
    file.read_exact(&mut code).is_ok() && pokemon_gen3_flash_code(&code)
}


/** The active protected state generation is part of the SOLO export path.
 * Link must snapshot and compare this very same path; using the legacy
 * {id}.{core}.retroarch-export path falsely detects concurrent writes and
 * ejects Pokémon on End Link after a legitimate cross-core save migration.
 */
fn active_state_generation(root: &Path, id: &str, which: Core) -> Result<Option<String>, String> {
    let record = root.join(format!("{id}.{}.state-generation.active", which.as_str()));
    let key = match std::fs::read_to_string(&record) {
        Ok(key) => key,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Cannot read protected state generation: {e}")),
    };
    let prefix = format!("{id}.{}.gen-", which.as_str());
    let valid_nonce = key.strip_prefix(&prefix).is_some_and(|nonce|
        !nonce.is_empty() && nonce.bytes().all(|b| b.is_ascii_digit()));
    if key.len() > 180 || !valid_nonce
        || !key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
        return Err("Protected state-generation journal is corrupt; refusing stale auto-state".into());
    }
    Ok(Some(key))
}

/// Preserve a rejected FBNeo state and start a new private generation.
/// Android's existing export guard also backs up the original RetroArch
/// auto-state before any new export can replace it.
fn protect_rejected_fbneo_state(root: &Path, id: &str, bytes: &[u8]) -> Result<String, String> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(|e| format!("Invalid state backup clock: {e}"))?.as_nanos();
    let key = format!("{id}.{}.gen-{nonce}", Core::FbNeo.as_str());
    let backups = root.join("RetroArchBackups");
    std::fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
    atomic_write(&backups.join(format!("{key}.rejected.state")), bytes)
        .map_err(|e| format!("Cannot preserve rejected FBNeo state: {e}"))?;
    atomic_write(&root.join(format!("{id}.{}.state-export-protected", Core::FbNeo.as_str())),
        b"preserve rejected FBNeo auto-state").map_err(|e| e.to_string())?;
    atomic_write(&root.join(format!("{id}.{}.state-generation.active", Core::FbNeo.as_str())),
        key.as_bytes()).map_err(|e| e.to_string())?;
    Ok(key)
}

/// FBNeo's unserialize writes memory progressively before reporting a
/// short scan. A size mismatch must never reach that callback.
fn fbneo_resume_size_matches(fresh: &[u8], incoming: &[u8]) -> bool {
    !fresh.is_empty() && fresh.len() == incoming.len()
}

/// The game being played's Polaroids and where Android stages RetroArch's
/// manual states for it.
static MANUAL_ADOPT: std::sync::Mutex<Option<(PathBuf, Platform, Core, String, PathBuf)>> = std::sync::Mutex::new(None);
static ADOPTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ADOPT_AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Staged RetroArch manual states become Polaroids on a thread of the
/// lowest priority, so neither the launch nor the game waits for them.
pub fn adopt_manual_states_later() {
    use std::sync::atomic::Ordering;
    let Some((root, platform, core, id, staged)) = MANUAL_ADOPT.lock().unwrap_or_else(|e| e.into_inner()).clone()
        else { return };
    let waiting = std::fs::read_dir(&staged).is_ok_and(|mut dir| dir.any(|e| e.is_ok_and(|e|
        e.file_name().to_str().is_some_and(|n| n.ends_with(".rastate")))));
    if !waiting { return; }
    if ADOPTING.swap(true, Ordering::AcqRel) {
        ADOPT_AGAIN.store(true, Ordering::Release);
        return;
    }
    let spawned = std::thread::Builder::new().name("slot-polaroids".into()).spawn(move || {
        // This thread only (Linux: 0 is the calling thread).
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19); }
        loop {
            let ring = StateRing::new(&root, platform, core, &id);
            adopt_retroarch_manual_states(&ring, &staged);
            if !ADOPT_AGAIN.swap(false, Ordering::AcqRel) { break; }
        }
        ADOPTING.store(false, Ordering::Release);
    });
    if spawned.is_err() { ADOPTING.store(false, Ordering::Release); }
}

/// RetroArch's own manual states, staged by Android as <stamp>.rastate and
/// <stamp>.png, become Polaroids. One that is already a Polaroid (a copy slot.
/// sent to RetroArch before the two were linked) takes the new stamp rather
/// than showing twice. A file that cannot be read stays for the next launch.
fn adopt_retroarch_manual_states(ring: &StateRing, staged: &Path) {
    let Ok(dir) = std::fs::read_dir(staged) else { return };
    let mut stamps: Vec<String> = dir.filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".rastate").map(str::to_owned))
        .collect();
    stamps.sort();
    for stamp in stamps {
        let state_path = staged.join(format!("{stamp}.rastate"));
        let thumb_path = staged.join(format!("{stamp}.png"));
        let adopted = std::fs::read(&state_path).map_err(|e| e.to_string())
            .and_then(|bytes| retroarch_state::decode(&bytes))
            .and_then(|state| {
                if state.is_empty() { return Err("empty state".into()); }
                let mut thumb = std::fs::read(&thumb_path).unwrap_or_default();
                for twin in ring.list().map_err(|e| e.to_string())? {
                    // Only a state of the same size can be its twin: no
                    // 33 MB read for every other one.
                    let same_size = std::fs::metadata(&twin.state).is_ok_and(|m| m.len() == state.len() as u64);
                    if same_size && std::fs::read(&twin.state).is_ok_and(|b| b == state) {
                        if thumb.is_empty() {
                            thumb = std::fs::read(&twin.thumb).unwrap_or_default();
                        }
                        ring.remove(&twin.stamp).map_err(|e| e.to_string())?;
                    }
                }
                ring.push(&state, &thumb, &stamp).map_err(|e| e.to_string())
            });
        match adopted {
            Ok(()) => {
                let _ = std::fs::remove_file(&state_path);
                let _ = std::fs::remove_file(&thumb_path);
                log_launch_timing(&format!("RetroArch manual state {stamp} is now a Polaroid"));
            }
            Err(error) => log_launch_timing(&format!(
                "RetroArch manual state {stamp} not adopted: {error}")),
        }
    }
}

fn active_export_filename(root: &Path, id: &str, which: Core) -> Result<String, String> {
    Ok(match active_state_generation(root, id, which)? {
        Some(key) => format!("{key}.retroarch-export.state.auto"),
        None => format!("{id}.{}.retroarch-export.state.auto", which.as_str()),
    })
}

fn export_path_matches_snapshot(path: &Path, expected: &str) -> bool {
    path.file_name().and_then(|name| name.to_str()) == Some(expected)
}

enum PendingUndo {
    Saved { stamp: String, evicted: Option<(String, Vec<u8>, Vec<u8>)> },
    Loaded { prior: Vec<u8> },
}


/// Validated local single-GBA checkpoint recovered from a private Link
/// session. The other player's SRAM and emulator state are NEVER included.
pub struct SoloRejoin {
    pub snapshot: Vec<u8>,
    pub ram: Option<Vec<u8>>,
    pub rtc: Option<Vec<u8>>,
    expected_ram: Option<Vec<u8>>,
    expected_rtc: Option<Vec<u8>>,
    expected_state: Vec<u8>,
    expected_ra_export: Option<Vec<u8>>,
    expected_ra_export_name: String,
}

fn battery_hash(ram: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ram.hash(&mut hasher);
    hasher.finish()
}

mod open;
mod linked;
mod ahead;
mod options;
mod saves;

pub struct GameSession {
    /// An incompatible FBNeo auto-state was kept aside; notify on CRT-on.
    resume_refused: bool,
    // Wrapped with the native softcore evaluator for opted-in GBA sessions.
    core: Box<dyn RetroCore>,
    // Optional: only used after the real network handshake, never in solo play.
    link: Option<LinkPlay>,
    // Gambatte's Game Link: the core's own serial socket, no private session.
    game_link: Option<crate::link::gb_netlink::GameLink>,
    // A linked mGBA state may contain TWO cores, incompatible with solo
    // RetroArch .state files. Never overwrite solo timeline after link use.
    link_touched: bool,
    // NES/SNES/Mega Drive netplay: one console, the other player on port 2.
    // Join keeps its own game here and gets it back when the session ends.
    home_netplay: Option<HomeNetplay>,
    // mGBA Cable with two different BIOS: each GBA's state carries its own
    // player's BIOS checksum, so the two never compare equal.
    link_peer_bios: bool,
    // Isolated mGBA OR gpSP Link core boot. Apart from app-controlled SRAM,
    // libretro's GET_SAVE_DIRECTORY must itself point into this private root.
    // No running solo gpSP may have its save paths redirected in-place.
    linked_boot: Option<Role>,
    // Upstream gpSP serial hardware mode selected before retro_load_game.
    // Changing auto/rfu/mul_poke requires reloading the core, never a
    // cosmetic LinkKind flip after the existing serial port was initialized.
    gpsp_serial: &'static str,
    rom_path: PathBuf,
    rom_stem: String,
    save: PathBuf,
    rtc: PathBuf,
    manual_export_prefix: PathBuf,
    state: PathBuf,
    retroarch_export: PathBuf,
    // Solo only: written when the game was saved in-game during a session
    // ejected without a save state, so an older auto-state never resumes
    // over that newer battery (Auto Save on Eject turned off, then on).
    stale_state: Option<PathBuf>,
    // The battery as of the last auto-state (the session's start, after any
    // resume, or its last Save & Eject / suspend), to tell.
    opening_battery: Option<u64>,
    /// RetroArch's Gambatte predates the Sachen items: export its layout.
    gambatte_legacy_export: bool,
    ring: StateRing,
    rewind: RewindThread,
    rewind_frames: u8,
    frame_count: u32,
    // Presentation-only pixels from speculative frames; save/RA keep the real state.
    runahead_video: Vec<u8>,
    /// Width and height of `runahead_video`.
    runahead_size: (u32, u32),
    // Preserve the libretro state allocation across speculative frames.
    runahead_state: Vec<u8>,
    runahead_unavailable: bool,
    // A failed rollback after speculative frames poisons the current core.
    // Never advance/save it; require explicit unsaved exit or full reinit.
    runahead_rollback_failed: bool,
    runahead_discard_confirm: bool,
    runahead_probe: RunaheadProbe,
    // Second instance: a private prediction copy of the core, booted on
    // first use. The real core is then never rewound for Run-Ahead.
    runahead_secondary_spec: Option<crate::runahead_secondary::Spec>,
    runahead_secondary: Option<Box<dyn RetroCore>>,
    runahead_secondary_unavailable: bool,
    // Preemptive Frames: states at the start of the last real frames.
    preempt: crate::preemptive::Preempt,
    last_step_timings: FrameStepTimings,
    // Keep mGBA speculative frames away from Pokémon Gen III FLASH1M.
    mgba_flash_runahead_guard: bool,
    /// Save & Eject kept the Pokémon save on disk over an empty Flash.
    kept_flash_save: bool,
    sma4_runahead_guard: bool,
    solar: Option<Solar>,
    motion: bool,
    // The light handed to a solar cart; None while the light sensor decides.
    sun_luminance: Option<u8>,
    // AUTO: the minute of day the sun was last set for.
    sun_auto_minutes: Option<u32>,
    palette_live: bool,
    core_kind: Core,
    /// bsnes's own Run-Ahead frames (its `bsnes_run_ahead_frames`), the one
    /// it runs inside the core: slot.'s Run-Ahead cannot rewind bsnes.
    core_runahead: u8,
    /// SNES / Mega Drive: every face button goes to the core as is.
    full_pad: bool,
    /// A WonderSwan game held upright: its Controls are "wsv"'s.
    upright: bool,
    /// A Master System or Mega Drive game played 256 pixels wide
    /// (square_games): 8:7 on narrow screens.
    square_listed: bool,
    /// A Neo Geo Pocket Color or WonderSwan Color game (its overlay's logo).
    colour: bool,
    /// NES, SNES and Mega Drive take a second local player on port 2.
    second_player: bool,
    /// Port 2's buttons as slot. read them (Settings > Controls).
    port2: u16,
    /// Each port's Controls (system, then game): which slot. button plays
    /// which console button. None: the X/Y Buttons setting alone, as before.
    layouts: [Option<crate::controls::Resolved>; 2],
    /// Frame Blending as last given to the core (None: not yet), and the
    /// mixing slot. does itself for cores without an option for it.
    blending: Option<crate::settings::Blending>,
    slot_blending: crate::frame_blend::Mode,
    pending_undo: Option<(Instant, PendingUndo)>,
    /// Solo only: where this game's cheats turned on are kept.
    cheat_file: Option<PathBuf>,
    /// The cheats turned on (kept off during Multiplayer).
    cheats: Vec<crate::cheats::Cheat>,
    last_sram: Instant,
    // F7: owns at most one immutable periodic SRAM/RTC write per solo session.
    battery_writer: Option<BatteryWriter>,
    pub sample_rate: i32,
    pub fps: f64,
    /// Last, so it drops after the core: the player's own PICO-8's save
    /// goes back to the game's (see pico8::SaveBridge).
    _pico8_saves: Option<crate::pico8::SaveBridge>,
    /// What the last checkpoint took, part by part, for the eject's line.
    save_parts: String,
}

struct HomeNetplay {
    // Join's own game, restored when the session ends; None on Host.
    own: Option<Vec<u8>>,
    /// The player's own core options, and the ones both consoles play with
    /// meanwhile (CoreExtras::for_netplay): the player's come back after.
    own_options: Vec<(&'static str, &'static str)>,
    shared_options: Vec<(&'static str, &'static str)>,
}

/// Testable strict recovery used by both mGBA and gpSP after a Link
/// boot failure. Opening the core does not prove its solo save-state loaded.
fn restore_solo_checkpoint_to_core(core: &mut dyn RetroCore,
                                    saved: &[u8]) -> Result<(), String> {
    crate::link::storage::validate_solo_snapshot(saved)?;
    core.unserialize(saved).map_err(|e|
        format!("Refusing unsafe solo recovery: saved state rejected by core: {e}"))?;
    let verified = core.serialize().map_err(|e|
        format!("Cannot verify restored solo state: {e}"))?;
    crate::link::storage::validate_solo_snapshot(&verified)
}

/// Preserve original Slot turbo in TURBO mode; in A/B mode Y acts as A
/// and X as B, *in addition to* both original buttons. Applied equally to
/// real and speculative Run-Ahead frames so input prediction never diverges.
fn xy_buttons(buttons: ButtonMask, turbo: bool, frame: u32) -> ButtonMask {
    if turbo { return buttons.turbo(frame); }
    let mut mapped = buttons.without_turbo().0;
    if buttons.0 & ButtonMask::Y != 0 { mapped |= ButtonMask::A; }
    if buttons.0 & ButtonMask::X != 0 { mapped |= ButtonMask::B; }
    ButtonMask(mapped)
}

/// A Save & Eject's state from this size up (the player's own PICO-8's
/// 33 MB) is written off the screen's thread: the eject plays at once, and
/// the next launch and the save's copy (SAVE_SYNC) wait for it.
const BIG_STATE: usize = 4 << 20;
/// How long Save & Eject waits for a smaller state before it lets it be
/// written in the background too: they take 10 to 40 ms, 140 ms for a big
/// Super Nintendo one.
const EJECT_STATE_WAIT: Duration = Duration::from_millis(150);
static STATE_WRITER: std::sync::Mutex<Option<std::thread::JoinHandle<Result<(), String>>>> =
    std::sync::Mutex::new(None);
static STATE_WRITES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The game whose state is being written in the background: its ROM id,
/// the start of its state's file name.
static STATE_WRITE_ID: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A Save & Eject's state is still being written.
pub fn state_writes_pending() -> bool { STATE_WRITES.load(std::sync::atomic::Ordering::Acquire) }

/// The state at [state] goes on being written in the background.
pub(super) fn note_background_state(state: &Path) {
    let id = state.file_name().and_then(|n| n.to_str())
        .and_then(|n| n.split('.').next()).map(str::to_owned);
    *STATE_WRITE_ID.lock().unwrap_or_else(|e| e.into_inner()) = id;
}

/// Whether a launch of the game [id] must wait for the last eject's state:
/// only when it is that game's (or unknown). Another game reads none of it
/// (3.4.0-beta7: a game after PICO-8 waited 1 s for its 33 MB state).
fn state_write_concerns(pending: bool, writing: Option<&str>, id: &str) -> bool {
    pending && writing.is_none_or(|w| w == id)
}

/// Runs `then` once the eject's state is on disk, with how it went: at
/// once when it was written in place.
pub fn after_state_writes(then: impl FnOnce(Result<(), String>) + Send + 'static) {
    let writer = STATE_WRITER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(writer) = writer else { then(Ok(())); return };
    std::thread::spawn(move || {
        let done = writer.join().unwrap_or_else(|_| Err("the state writer stopped".into()));
        then(done);
        STATE_WRITES.store(false, std::sync::atomic::Ordering::Release);
    });
}

/// A launch reads the states the last eject wrote: never before they're whole.
/// Another game's state goes on being written meanwhile.
fn await_state_writes(id: &str) {
    let writing = STATE_WRITE_ID.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !state_write_concerns(state_writes_pending(), writing.as_deref(), id) {
        if state_writes_pending() { log_launch_timing("Launch didn't wait for another game's state being written"); }
        return;
    }
    // A writer nobody waits on yet: joined here.
    let left = STATE_WRITER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(writer) = left {
        if let Ok(Err(error)) = writer.join() {
            log_launch_timing(&format!("Save & Eject's state not written: {error}"));
        }
        STATE_WRITES.store(false, std::sync::atomic::Ordering::Release);
    }
    let started = Instant::now();
    while state_writes_pending() && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The cached cart under its game name, for a core that names its own
/// battery file after the ROM (bsnes). A hard link, or a copy.
/// Geolith's geolith_system_type for Settings > Systems > Neo Geo > BIOS
/// (0 Auto, 1 AES, 2 MVS, 3 Universe BIOS): the AES only with aes.zip.
pub(crate) fn neogeo_system(choice: u8, aes_zip: bool) -> &'static str {
    match choice {
        0 | 1 if aes_zip => "aes",
        3 => "uni",
        _ => "mvs",
    }
}

/// Geolith's colours (geolith_palette, its declared default). Geolith only
/// builds its colour tables when this option is answered: unanswered, every
/// colour stays 0 and the picture is black (RetroArch always answers it).
pub(crate) const GEOLITH_PALETTE: &str = "resnet";

/// Geolith's region (geolith_region) for Settings > Systems > Neo Geo >
/// Region (0 Europe, 1 USA, 2 Japan).
pub(crate) fn geolith_region(region: u8) -> &'static str {
    match region { 1 => "us", 2 => "jp", _ => "eu" }
}

/// Whether a BIOS archive holds the AES's own BIOS for a region (neo-po.bin
/// in Japan, neo-epo.bin elsewhere) and the 000-lo.lo every BIOS needs, as
/// FinalBurn Neo's neogeo.zip does. A ZIP keeps its file names in plain
/// text in its directory.
pub(crate) fn holds_aes_bios(zip: &[u8], japan: bool) -> bool {
    let has = |name: &[u8]| zip.windows(name.len()).any(|w| w.eq_ignore_ascii_case(name));
    has(b"000-lo.lo") && has(if japan { b"neo-po.bin" } else { b"neo-epo.bin" })
}

/// The system folder handed to Geolith: links to the BIOS folder's
/// neogeo.zip and aes.zip, aes.zip being neogeo.zip itself when only that
/// one is there and it holds the AES BIOS (Siham's: Geolith starts on the
/// AES and found no aes.zip, 2026-11-28). Returns it and whether it has an
/// AES BIOS.
fn geolith_system_dir(storage: &Path, bios: &Path, japan: bool) -> std::io::Result<(PathBuf, bool)> {
    let dir = storage.join("CoreLinks").join("geolith-system");
    std::fs::create_dir_all(&dir)?;
    let neogeo = bios.join("neogeo.zip");
    let own_aes = bios.join("aes.zip");
    let aes_from = if own_aes.is_file() { Some(own_aes) }
        else if std::fs::read(&neogeo).is_ok_and(|zip| holds_aes_bios(&zip, japan)) { Some(neogeo.clone()) }
        else { None };
    for (name, target) in [("neogeo.zip", neogeo.is_file().then_some(neogeo.clone())), ("aes.zip", aes_from.clone())] {
        let link = dir.join(name);
        let _ = std::fs::remove_file(&link);
        if let Some(target) = target {
            std::os::unix::fs::symlink(std::fs::canonicalize(&target)?, &link)?;
        }
    }
    Ok((dir, aes_from.is_some()))
}

/// The save directory handed to FinalBurn Neo: a folder whose "fbneo" is
/// a link to the core's own Saves folder (outside Saves, so nothing that
/// copies saves walks it twice).
fn fbneo_save_dir(storage: &Path, core_root: &Path) -> std::io::Result<PathBuf> {
    let dir = storage.join("CoreLinks").join("fbneo-saves");
    std::fs::create_dir_all(&dir)?;
    let link = dir.join("fbneo");
    let target = std::fs::canonicalize(core_root)?;
    if std::fs::read_link(&link).ok().as_deref() != Some(target.as_path()) {
        match std::fs::symlink_metadata(&link) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&link)?,
            Ok(_) => std::fs::remove_file(&link)?,
            Err(_) => {}
        }
        std::os::unix::fs::symlink(&target, &link)?;
    }
    Ok(dir)
}

fn named_rom_alias(storage: &Path, rom: &Path, rom_stem: &str, fbneo: bool) -> Result<PathBuf, String> {
    let dir = storage.join("RomNames");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot prepare ROM name: {e}"))?;
    let ext = rom.extension().and_then(|e| e.to_str()).unwrap_or("sfc");
    let alias = dir.join(format!("{rom_stem}.{ext}"));
    match std::fs::remove_file(&alias) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(format!("Cannot replace ROM alias: {e}")),
    }
    // FBNeo identifies the set by the supplied filename and opens the ZIP
    // itself. Android can deny hard links (SELinux); a private symlink
    // preserves that filename without copying a second large archive.
    if fbneo {
        if let Ok(target) = std::fs::canonicalize(rom) {
            if std::os::unix::fs::symlink(&target, &alias).is_ok() {
                if std::fs::File::open(&alias).is_ok() { return Ok(alias); }
                std::fs::remove_file(&alias).map_err(|e| format!("Cannot remove unreadable ROM alias: {e}"))?;
            }
        }
    }
    std::fs::hard_link(rom, &alias)
        .or_else(|_| std::fs::copy(rom, &alias).map(|_| ()))
        .map_err(|e| format!("Cannot prepare ROM name: {e}"))?;
    Ok(alias)
}

/// SNES and Mega Drive pads use X and Y (and L/R) as real buttons; the
/// X/Y Buttons setting (turbo or a second A/B) is for the two-button ones.
fn pad_buttons(full_pad: bool, buttons: ButtonMask, turbo: bool, frame: u32) -> ButtonMask {
    if full_pad { buttons } else { xy_buttons(buttons, turbo, frame) }
}

/// Rewind serializes states every 6 frames on the GL thread: PICO-8 (33 MB),
/// SwanStation (~11.5 MB), and PCSX ReARMed (`0x440000` / ~4.25 MB) would
/// stall 60 fps play, so they skip rewind.
pub(crate) fn core_supports_rewind(core: Core) -> bool {
    !matches!(core, Core::Pico8 | Core::SwanStation | Core::PcsxRearmed)
}

impl GameSession {

    /// False while cable lockstep is awaiting the other player. The caller
    /// must not subtract an emulated-frame budget until this returns true.
    pub fn advance(&mut self, buttons: u16, turbo: bool, record_rewind: bool) -> bool {
        self.last_step_timings = FrameStepTimings::default();
        if crate::cheats::in_trial() { crate::cheats::end_trial(false); }
        if self.runahead_rollback_failed { return false; }
        // A suspended or ended Multiplayer session must not fall through
        // to core.run_frame() merely because self.link became None. This
        // also handles Android onPause outside the Multiplayer overlay.
        if !emulation_may_advance(self.link_touched, self.link.is_some()) {
            return false;
        }
        if self.game_link.as_ref().is_some_and(|link| !link.may_run()) { return false; }
        self.runahead_video.clear();
        self.follow_light_sensor();
        if self.link.is_none() && !self.preempt_before_frame(buttons, turbo) { return false; }
        let pressed = ButtonMask(buttons);
        let mapped = self.pad(0, pressed, turbo, self.frame_count);
        let port2 = self.port2_at(turbo, self.frame_count);
        self.core.set_port2(port2);
        let core_started = Instant::now();
        let advanced = if let Some(link) = self.link.as_mut() {
            matches!(link.frame(self.core.as_mut(), mapped), LinkFrame::Advanced)
        } else {
            self.core.run_frame(mapped);
            true
        };
        self.last_step_timings.core_us = core_started.elapsed().as_micros() as u64;
        if !advanced { return false; }
        self.frame_count = self.frame_count.wrapping_add(1);
        // Skip rewind recording for multi-megabyte cores (PICO-8, SwanStation, PCSX ReARMed).
        if record_rewind && !self.in_multiplayer() && core_supports_rewind(self.core_kind) {
            self.rewind_frames += 1;
            if self.rewind_frames >= REWIND_CAPTURE_FRAMES {
                self.rewind_frames = 0;
                // Original XOR/LZ4 history; never export it to RetroArch.
                let capture_started = Instant::now();
                if let Ok(snapshot) = self.core.serialize() {
                    self.rewind.push(snapshot);
                }
                self.last_step_timings.rewind_work_us =
                    capture_started.elapsed().as_micros() as u64;
            }
        } else { self.rewind_frames = 0; }
        if self.last_sram.elapsed() >= SRAM_PERIOD && !self.netplay_guest() {
            let battery_started = Instant::now();
            self.save_sram();
            self.last_step_timings.periodic_battery_us =
                battery_started.elapsed().as_micros() as u64;
        }
        true
    }

    pub(crate) fn last_step_timings(&self) -> FrameStepTimings {
        self.last_step_timings
    }

    /// A second local player plays now: a home console game outside
    /// Multiplayer (Settings > Controls, Port 2).
    pub fn takes_port2(&self) -> bool { self.second_player && !self.in_multiplayer() }

    /// A WonderSwan game held upright (turned on screen).
    pub fn upright(&self) -> bool { self.upright }

    /// A Neo Geo Pocket Color or WonderSwan Color game.
    pub fn colour(&self) -> bool { self.colour }
    /// One of the games played 256 pixels wide (square_games).
    pub fn square_listed(&self) -> bool { self.square_listed }

    pub fn core_kind(&self) -> Core { self.core_kind }
    pub fn resume_refused(&self) -> bool { self.resume_refused }
    pub fn loaded_serial(&self) -> &'static str { self.gpsp_serial }
    pub fn rom_path(&self) -> &Path { &self.rom_path }
    pub fn rom_stem(&self) -> &str { &self.rom_stem }

    /// The game ended itself (libretro's SHUTDOWN): it is ejected.
    pub fn shut_down(&self) -> bool { self.core.shut_down() }

    /// The paused picture with a look option the core draws itself (colour
    /// correction, frame blending, GB palette) just changed: a few frames
    /// run as Run-Ahead runs its frames (no achievements, no sound) from a
    /// snapshot that is then put back, so the game doesn't move a frame.
    /// A few, as one isn't always enough: a core can take an option a frame
    /// late, or draw its screen only every few frames (PokeMini's LCD Mode),
    /// and slot.'s Frame Blending mixes a picture with the one before. Every
    /// frame but the last goes to `before_last`; the last stays in view
    /// until play resumes. False when the core can't roll back safely: the
    /// change shows on resume.
    pub fn redraw_paused(&mut self, mut before_last: impl FnMut(&[u8], (u32, u32))) -> bool {
        // PokeDaisy never runs ahead, but a paused Game Boy game may run a
        // few frames and come back for a palette: no Flash to keep there.
        let pokedaisy_once = self.core_kind == Core::PokeDaisy && !self.mgba_flash_runahead_guard
            && !self.sma4_runahead_guard && !self.in_multiplayer() && self.link.is_none()
            && !self.runahead_unavailable && self.core.speculative_audio_supported();
        if !(self.runahead_supported() || pokedaisy_once) || self.runahead_rollback_failed { return false; }
        if self.core.serialize_into(&mut self.runahead_state).is_err()
            || self.core.capture_speculative_audio().is_err() { return false; }
        self.core.set_frame_skip(false);
        self.core.set_port2(ButtonMask::default());
        for frame in 0..PAUSED_REDRAW_FRAMES {
            self.core.run_speculative_frame(ButtonMask(0));
            if frame + 1 < PAUSED_REDRAW_FRAMES {
                before_last(self.core.video_xrgb8888(), self.core.video_size());
            }
        }
        self.core.discard_audio();
        self.runahead_video.clear();
        self.runahead_video.extend_from_slice(self.core.video_xrgb8888());
        self.runahead_size = self.core.video_size();
        let restored = self.core.restore_speculative_state(&self.runahead_state)
            .and_then(|_| self.core.restore_speculative_audio());
        if let Err(error) = restored {
            // As a failed Run-Ahead rollback: the core has moved on, so no
            // save may be written from this timeline.
            self.runahead_video.clear();
            self.runahead_unavailable = true;
            self.runahead_rollback_failed = true;
            log_launch_timing(&format!(
                "Paused redraw ROLLBACK FAILED: session quarantined, ALL saves disabled: {error}"));
            return false;
        }
        true
    }

    /// Fast-forward or rewind, for PokeDaisy (its map past the edges).
    pub fn set_throttle(&mut self, throttle: slot_retro::Throttle) {
        if self.core_kind == Core::PokeDaisy { self.core.set_throttle(throttle); }
    }

    /// PokeDaisy's paused game drawn again as it is, without running it: a
    /// view, a colour or a shader changed in slot.'s menu shows at once.
    /// The game doesn't move, so its save can't change. False for any
    /// other core.
    pub fn redraw_held(&mut self) -> bool {
        if self.core_kind != Core::PokeDaisy || self.runahead_rollback_failed { return false; }
        self.core.set_hold(true);
        self.core.set_frame_skip(false);
        self.core.run_speculative_frame(ButtonMask(0));
        self.core.set_hold(false);
        self.core.discard_audio();
        self.runahead_video.clear();
        true
    }

    pub fn frame(&self) -> &[u8] {
        if !self.runahead_video.is_empty() { &self.runahead_video }
        else { self.core.video_xrgb8888() }
    }

    /// Width and height of [`Self::frame`].
    pub fn frame_size(&self) -> (u32, u32) {
        if !self.runahead_video.is_empty() { self.runahead_size }
        else { self.core.video_size() }
    }

    /// The core's display aspect (0 when it reports none).
    pub fn display_aspect(&self) -> f32 {
        self.core.display_aspect()
    }

    pub fn take_audio(&mut self) -> Vec<i16> {
        self.core.take_audio()
    }

    /// Caller consumed the REAL frame's PCM (or muted fast-forward PCM).
    /// Return its allocation to the libretro host before the next frame.
    /// Audio stays owned by the core during speculative Run-Ahead.
    pub fn recycle_audio(&mut self, audio: Vec<i16>) {
        self.core.recycle_audio(audio);
    }

}

impl Drop for GameSession {
    fn drop(&mut self) {
        // Closed as it should: cheats being tried worked.
        crate::cheats::end_trial(true);
        // Ejection, Android lifecycle teardown and failed launches must tell
        // the remote console the link ended, not leave an orphaned TCP session.
        self.end_multiplayer();
    }
}

#[cfg(test)]
mod pokemon_flash_guard_tests {
    use super::*;
    #[test]
    fn game_boy_audio_keeps_its_131072hz_rate() {
        assert_eq!(core_sample_rate(131_072), 131_072, "mGBA GB/GBC");
        assert_eq!(core_sample_rate(65_536), 65_536, "mGBA GBA, gpSP");
        assert_eq!(core_sample_rate(1_000_000), 192_000);
        assert_eq!(core_sample_rate(0), 8_000);
    }
    #[test]
    fn flash_guard_accepts_complete_checksum_banks_and_rejects_partial_erase() {
        fn write_sector(image: &mut [u8], physical: usize, section: usize, counter: u32) {
            let at = physical * 4096;
            let s = &mut image[at..at + 4096];
            s.fill(0);
            s[0] = section as u8;
            s[0xFF4..0xFF6].copy_from_slice(&(section as u16).to_le_bytes());
            s[0xFF8..0xFFC].copy_from_slice(&0x0801_2025u32.to_le_bytes());
            s[0xFFC..0x1000].copy_from_slice(&counter.to_le_bytes());
            let checksum = section as u16;
            s[0xFF6..0xFF8].copy_from_slice(&checksum.to_le_bytes());
        }
        let mut image = vec![0xFF; 128 * 1024];
        assert_eq!(pokemon_flash_complete_bank_count(&image), 0);
        for i in 0..14 {
            write_sector(&mut image, i, i, 22);
            write_sector(&mut image, 14+i, i, 21);
        }
        assert_eq!(pokemon_flash_complete_bank_count(&image), 2);
        image[0] ^= 0x01;
        assert_eq!(pokemon_flash_complete_bank_count(&image), 1);
        image[14 * 4096 + 0xFF8] = 0xff;
        assert_eq!(pokemon_flash_complete_bank_count(&image), 0);
        image.truncate(65536);
        assert_eq!(pokemon_flash_complete_bank_count(&image), 0);
    }

    #[test]
    fn drill_dozer_disables_only_forced_mgba_gbp_rumble() {
        let dir = std::env::temp_dir().join(format!("slot-drill-dozer-gbp-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("game-renamed-unrelated.gba");
        for code in [*b"V49E", *b"V49J", *b"V49P"] {
            let mut rom = vec![0u8; 192];
            rom[0xAC..0xB0].copy_from_slice(&code);
            std::fs::write(&path, rom).unwrap();
            assert!(drill_dozer_mgba_gbp_bypass(&path, Core::Mgba, Platform::Gba));
            assert!(!drill_dozer_mgba_gbp_bypass(&path, Core::Gpsp, Platform::Gba));
            assert!(!drill_dozer_mgba_gbp_bypass(&path, Core::Mgba, Platform::Gb));
        }
        for code in [*b"AX4E", *b"BPGE", *b"V48E", *b"V49-"] {
            let mut rom = vec![0u8; 192];
            rom[0xAC..0xB0].copy_from_slice(&code);
            std::fs::write(&path, rom).unwrap();
            assert!(!drill_dozer_mgba_gbp_bypass(&path, Core::Mgba, Platform::Gba));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mario_advance_four_blocks_speculative_frames_for_both_gba_cores() {
        let dir = std::env::temp_dir().join(format!("slot-sma4-guard-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("patched-e-reader-rom.gba");
        for code in [*b"AX4E",*b"AX4P",*b"AX4J"] {
            let mut rom = vec![0u8; 192];
            rom[0xAC..0xB0].copy_from_slice(&code);
            std::fs::write(&path, &rom).unwrap();
            assert!(sma4_runahead_guard(&path, Platform::Gba));
            assert!(!sma4_runahead_guard(&path, Platform::Gb));
        }
        for code in [*b"AMAE",*b"AXVE",*b"AXPE",*b"    "] {
            let mut rom = vec![0u8; 192];
            rom[0xAC..0xB0].copy_from_slice(&code);
            std::fs::write(&path, &rom).unwrap();
            assert!(!sma4_runahead_guard(&path, Platform::Gba));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn per_rom_guard_is_mgba_pokemon_gen3_only() {
        for code in [*b"BPRE",*b"BPGE",*b"BPGJ",*b"BPEE",*b"AXVE",*b"AXPJ"] {
            assert!(pokemon_gen3_flash_code(&code), "{code:?}");
        }
        for code in [*b"AFZE",*b"AWRE",*b"BRBE",*b"    "] {
            assert!(!pokemon_gen3_flash_code(&code), "{code:?}");
        }
        let dir = std::env::temp_dir().join(format!("slot-flash-guard-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("renamed-localized-game.gba");
        let mut rom = vec![0u8; 192];
        rom[0xAC..0xB0].copy_from_slice(b"BPGE");
        std::fs::write(&path, &rom).unwrap();
        assert!(mgba_flash_runahead_guard(&path, Core::Mgba, Platform::Gba));
        assert!(!mgba_flash_runahead_guard(&path, Core::Gpsp, Platform::Gba));
        assert!(!mgba_flash_runahead_guard(&path, Core::Mgba, Platform::Gb));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod a13r3_generation_rejoin_tests {
    use super::*;
    use std::fs;

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("slot-a13r3-rejoin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn retroarch_manual_states_become_polaroids_without_twins() {
        let root = fixture();
        let ring = StateRing::new(&root, Platform::Gba, Core::Mgba, "game");
        ring.push(b"slot-made", b"slot-png", "2026-10-30_10-00-00").unwrap();
        let staged = root.join("ManualImports/game.mgba");
        fs::create_dir_all(&staged).unwrap();
        // A copy slot. sent before links existed, and RetroArch's own state.
        fs::write(staged.join("2026-10-30_10-00-03.rastate"),
            retroarch_state::encode(b"slot-made").unwrap()).unwrap();
        fs::write(staged.join("2026-10-31_09-00-00.rastate"),
            retroarch_state::encode(b"retroarch-made").unwrap()).unwrap();
        fs::write(staged.join("2026-10-31_09-00-00.png"), b"ra-png").unwrap();
        fs::write(staged.join("2026-10-31_09-30-00.rastate"), b"#RZIPv2#unreadable").unwrap();
        adopt_retroarch_manual_states(&ring, &staged);
        let stamps: Vec<_> = ring.list().unwrap().into_iter().map(|e| e.stamp).collect();
        assert_eq!(stamps, ["2026-10-31_09-00-00", "2026-10-30_10-00-03"]);
        assert_eq!(ring.read("2026-10-31_09-00-00").unwrap(),
            (b"retroarch-made".to_vec(), b"ra-png".to_vec()));
        assert_eq!(ring.read("2026-10-30_10-00-03").unwrap(),
            (b"slot-made".to_vec(), b"slot-png".to_vec()));
        assert!(staged.join("2026-10-31_09-30-00.rastate").is_file(), "kept for a later try");
        assert!(!staged.join("2026-10-31_09-00-00.rastate").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn protected_generations_round_trip_for_every_core() {
        let root = fixture();
        let id = "a371cbb437f277426a3303a7e7cd83e6f38f0f426ff3b1f827ecc11fa3e25742";
        for core in Core::ALL {
            let record = root.join(format!("{id}.{}.state-generation.active", core.as_str()));
            let key = format!("{id}.{}.gen-1792007598729624196", core.as_str());
            fs::write(&record, &key).unwrap();
            assert_eq!(active_state_generation(&root, id, core).unwrap(), Some(key));
            for invalid in [
                format!("{id}.{}.gen-", core.as_str()),
                format!("{id}.{}.gen-a1", core.as_str()),
                format!("{id}.{}.gen-../1", core.as_str()),
                format!("{id}.{}.gen-1\n", core.as_str()),
                "another-game.mgba.gen-1".to_owned(),
            ] {
                fs::write(&record, invalid).unwrap();
                assert!(active_state_generation(&root, id, core).is_err());
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn protected_retroarch_export_checkpoint_uses_active_generation() {
        let root = fixture();
        let id = "a371cbb437f277426a3303a7e7cd83e6f38f0f426ff3b1f827ecc11fa3e25742";
        let plain = format!("{id}.mgba.retroarch-export.state.auto");
        assert_eq!(active_export_filename(&root, id, Core::Mgba).unwrap(), plain);
        let key = format!("{id}.mgba.gen-1792007598729624196");
        fs::write(root.join(format!("{id}.mgba.state-generation.active")), &key).unwrap();
        let name = active_export_filename(&root, id, Core::Mgba).unwrap();
        assert_eq!(name, format!("{key}.retroarch-export.state.auto"));
        assert!(export_path_matches_snapshot(&root.join(&name), &name));
        assert!(!export_path_matches_snapshot(&root.join(&plain), &name));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn generation_switch_during_link_remains_fail_closed() {
        let root = fixture();
        let id = "abe34";
        let record = root.join(format!("{id}.mgba.state-generation.active"));
        let first = format!("{id}.mgba.gen-11111");
        fs::write(&record, &first).unwrap();
        let expected = active_export_filename(&root, id, Core::Mgba).unwrap();
        fs::write(&record, format!("{id}.mgba.gen-22222")).unwrap();
        let actual = active_export_filename(&root, id, Core::Mgba).unwrap();
        assert!(!export_path_matches_snapshot(&root.join(&actual), &expected));
        fs::write(&record, "../other").unwrap();
        assert!(active_export_filename(&root, id, Core::Mgba).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod solo_recovery_tests {
    use super::*;
    use slot_retro::{AvInfo, CoreError};

    struct CheckpointCore {
        state: Vec<u8>,
        reject_restore: bool,
        corrupt_verification: bool,
    }
    impl RetroCore for CheckpointCore {
        fn load(&mut self, _: &Path) -> Result<(), CoreError> { Ok(()) }
        fn run_frame(&mut self, _: ButtonMask) {}
        fn video_xrgb8888(&self) -> &[u8] { &[] }
        fn take_audio(&mut self) -> Vec<i16> { vec![] }
        fn serialize(&mut self) -> Result<Vec<u8>, CoreError> {
            if self.corrupt_verification { Ok(vec![0; 8]) }
            else { Ok(self.state.clone()) }
        }
        fn unserialize(&mut self, data: &[u8]) -> Result<(), CoreError> {
            if self.reject_restore {
                return Err(CoreError::State("wrong core state".into()));
            }
            self.state = data.to_vec();
            Ok(())
        }
        fn save_ram(&self) -> Option<Vec<u8>> { None }
        fn load_save_ram(&mut self, _: &[u8]) -> Result<(), CoreError> { Ok(()) }
        fn av_info(&self) -> AvInfo {
            AvInfo { fps: 59.7275, sample_rate: 32768.0 }
        }
    }

    #[test]
    fn fbneo_old_state_size_is_refused_before_deserialize() {
        let fresh = vec![0; 415_819];
        assert!(!fbneo_resume_size_matches(&fresh, &vec![0; 414_123]));
        assert!(!fbneo_resume_size_matches(&fresh, &vec![0; 350_215]));
        assert!(fbneo_resume_size_matches(&fresh, &vec![0; 415_819]));
        assert!(!fbneo_resume_size_matches(&[], &[]));
    }

    #[test]
    fn rejected_fbneo_state_gets_a_new_generation_without_overwriting_old_state() {
        let root = std::env::temp_dir().join(format!("slot-fbneo-rejected-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let id = "test";
        let old = root.join(format!("{id}.{}.state", Core::FbNeo.as_str()));
        std::fs::write(&old, b"old").unwrap();
        let key = protect_rejected_fbneo_state(&root, id, b"rejected").unwrap();
        assert_eq!(std::fs::read(old).unwrap(), b"old");
        assert_eq!(active_state_generation(&root, id, Core::FbNeo).unwrap(), Some(key.clone()));
        assert_eq!(std::fs::read(root.join("RetroArchBackups").join(format!("{key}.rejected.state"))).unwrap(), b"rejected");
        assert!(root.join(format!("{id}.{}.state-export-protected", Core::FbNeo.as_str())).is_file());
        assert!(!root.join(format!("{key}.state")).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_link_reopens_exact_solo_checkpoint_never_empty_title_state() {
        let mut core = CheckpointCore {
            state: vec![0xA1; 0x800], reject_restore: false,
            corrupt_verification: false,
        };
        let original = vec![0xB2; 0x800];
        restore_solo_checkpoint_to_core(&mut core, &original).unwrap();
        assert_eq!(core.state, original);
        let mut paired = original.clone();
        paired[..4].copy_from_slice(b"SLK1");
        assert!(restore_solo_checkpoint_to_core(&mut core, &paired).is_err());
        assert_eq!(core.state, original);
    }

    #[test]
    fn rejected_or_invalidly_serialized_checkpoint_must_report_failure() {
        let saved = vec![0xBA; 0x800];
        let mut core = CheckpointCore {
            state: vec![0x11; 0x800], reject_restore: true,
            corrupt_verification: false,
        };
        assert!(restore_solo_checkpoint_to_core(&mut core, &saved).is_err());
        assert_eq!(core.state, vec![0x11; 0x800]);
        core.reject_restore = false;
        core.corrupt_verification = true;
        assert!(restore_solo_checkpoint_to_core(&mut core, &saved).is_err(),
            "successful unserialize without valid serialization is not recovery");
    }
}

#[cfg(test)]
mod xy_mapping_tests {
    use super::*;
    #[test]
    fn ended_link_never_falls_through_to_solo_frames_after_android_sleep() {
        assert!(emulation_may_advance(false, false), "normal solo works");
        assert!(emulation_may_advance(true, true), "active Cable/RFU link works");
        assert!(!emulation_may_advance(true, false),
            "End Link, Wi-Fi loss or onPause must freeze the linked core");
    }

    #[test]
    fn classic_turbo_keeps_the_original_slot_x_y_behavior() {
        for frame in 0..12 {
            let buttons = ButtonMask(ButtonMask::X | ButtonMask::Y);
            assert_eq!(xy_buttons(buttons, true, frame), buttons.turbo(frame));
        }
    }
    #[test]
    fn ab_mode_maps_y_to_a_and_x_to_b_without_losing_original_buttons() {
        let y = xy_buttons(ButtonMask(ButtonMask::Y), false, 0);
        let x = xy_buttons(ButtonMask(ButtonMask::X), false, 3);
        assert_eq!(y.0, ButtonMask::A);
        assert_eq!(x.0, ButtonMask::B);
        let both = xy_buttons(ButtonMask(ButtonMask::A | ButtonMask::B |
            ButtonMask::X | ButtonMask::Y | ButtonMask::RIGHT), false, 5);
        assert_eq!(both.0, ButtonMask::A | ButtonMask::B | ButtonMask::RIGHT);
    }

    #[test]
    fn gba_video_and_drill_dozer_are_not_told_of_a_game_boy_player() {
        assert!(super::no_game_boy_player(b"MPAE"));
        assert!(super::no_game_boy_player(b"MCNF"));
        assert!(super::no_game_boy_player(b"V49E"));
        assert!(!super::no_game_boy_player(b"AXVE"));
        assert!(!super::no_game_boy_player(b"M\0\0\0"));
    }
}

#[cfg(test)]
mod neogeo_bios_tests {
    #[test]
    fn fbneo_named_alias_keeps_set_name_and_tracks_the_current_cache() {
        let root = std::env::temp_dir().join(format!("slot-fbneo-alias-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let first = root.join("first-hash.zip");
        let second = root.join("second-hash.zip");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        let alias = super::named_rom_alias(&root, &first, "mslug", true).unwrap();
        assert_eq!(alias.file_name().unwrap().to_str(), Some("mslug.zip"));
        assert_eq!(std::fs::read(&alias).unwrap(), b"first");
        assert_eq!(super::named_rom_alias(&root, &second, "mslug", true).unwrap(), alias);
        assert_eq!(std::fs::read(&alias).unwrap(), b"second");
        assert_eq!(std::fs::read(&first).unwrap(), b"first");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fbneo_saves_land_in_its_own_saves_folder() {
        let storage = std::env::temp_dir().join(format!("slot-fbneo-saves-{}", std::process::id()));
        let core_root = storage.join("Saves").join("FinalBurn Neo");
        std::fs::create_dir_all(&core_root).unwrap();
        let dir = super::fbneo_save_dir(&storage, &core_root).unwrap();
        std::fs::create_dir_all(dir.join("fbneo")).unwrap();
        std::fs::write(dir.join("fbneo").join("mslug.fs"), b"nvram").unwrap();
        assert_eq!(std::fs::read(core_root.join("mslug.fs")).unwrap(), b"nvram");
        // Again: the link stays.
        assert_eq!(super::fbneo_save_dir(&storage, &core_root).unwrap(), dir);
        assert!(core_root.join("mslug.fs").is_file());
        let _ = std::fs::remove_dir_all(&storage);
    }

    #[test]
    fn geolith_takes_the_aes_bios_from_neogeo_zip() {
        let storage = std::env::temp_dir().join(format!("slot-geolith-sys-{}", std::process::id()));
        let bios = storage.join("BIOS");
        std::fs::create_dir_all(&bios).unwrap();
        std::fs::write(bios.join("neogeo.zip"), b"PK..neo-epo.bin..000-lo.lo..").unwrap();
        let (dir, aes) = super::geolith_system_dir(&storage, &bios, false).unwrap();
        assert!(aes);
        assert_eq!(std::fs::read(dir.join("aes.zip")).unwrap(), b"PK..neo-epo.bin..000-lo.lo..");
        assert!(dir.join("neogeo.zip").is_file());
        // The player's own aes.zip wins.
        std::fs::write(bios.join("aes.zip"), b"own").unwrap();
        let (dir, aes) = super::geolith_system_dir(&storage, &bios, true).unwrap();
        assert!(aes);
        assert_eq!(std::fs::read(dir.join("aes.zip")).unwrap(), b"own");
        // An MVS-only neogeo.zip gives no AES.
        std::fs::remove_file(bios.join("aes.zip")).unwrap();
        std::fs::write(bios.join("neogeo.zip"), b"PK..sp-s2.sp1..000-lo.lo..").unwrap();
        let (dir, aes) = super::geolith_system_dir(&storage, &bios, false).unwrap();
        assert!(!aes);
        assert!(!dir.join("aes.zip").exists());
        let _ = std::fs::remove_dir_all(&storage);
    }

    use super::neogeo_system;

    #[test]
    fn finalburn_neo_s_neogeo_zip_holds_the_aes_bios() {
        // Names as a ZIP's directory keeps them.
        let fbneo = b"PK\x01\x02....sp-s2.sp1....neo-epo.bin....neo-po.bin....000-lo.lo....sfix.sfix";
        assert!(super::holds_aes_bios(fbneo, false));
        assert!(super::holds_aes_bios(fbneo, true));
        let mvs_only = b"PK\x01\x02....sp-s2.sp1....000-lo.lo....sfix.sfix";
        assert!(!super::holds_aes_bios(mvs_only, false));
        assert!(!super::holds_aes_bios(b"PK....NEO-EPO.BIN", false));
        assert_eq!(super::geolith_region(2), "jp");
        assert!(super::state_write_concerns(true, Some("ab12"), "ab12"));
        assert!(!super::state_write_concerns(true, Some("ab12"), "cd34"), "another game's state doesn't hold this one");
        assert!(super::state_write_concerns(true, None, "cd34"));
        assert!(!super::state_write_concerns(false, Some("cd34"), "cd34"));
        assert_eq!(super::geolith_region(0), "eu");
    }

    #[test]
    fn geolith_starts_the_aes_only_with_aes_zip() {
        // Auto and AES: the AES with aes.zip, else the MVS.
        assert_eq!(neogeo_system(0, true), "aes");
        assert_eq!(neogeo_system(0, false), "mvs");
        assert_eq!(neogeo_system(1, true), "aes");
        assert_eq!(neogeo_system(1, false), "mvs");
        assert_eq!(neogeo_system(2, true), "mvs");
        assert_eq!(neogeo_system(3, false), "uni");
    }
}
