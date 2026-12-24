use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, AtomicU64, Ordering};
use crate::game::GameSession;
use crate::settings::Settings;
use crate::emulation::EmulationProfile;
use std::time::Duration;
use crate::video_mode::{self, VideoMode};
use crate::core_selection;
use crate::cart_render::CartRender;
use crate::core_picker::{CorePicker, Press};
use slot_retro::ButtonMask;
use jni::{JNIEnv, objects::{JObject, JString, JShortArray}, sys::{jint, jboolean, jlongArray, jstring}};
use std::sync::Mutex;
use std::time::Instant;
use std::net::Ipv4Addr;
use crate::link::multiplayer::{LinkStarter, Progress as LinkProgress, Role as LinkRole};
use crate::link::kind::{self as link_kind, LinkKind};
use crate::link::menu::{GameMenu as LinkMenu, LinkRow, LinkFail, LinkStep, ReleaseFrom};
use crate::link::screen::{self as link_screen, LinkSprites, Marks, Sprite};
use slot_ui::link_hardware::{self, Hardware};

use slot_gfx::{Compositor, GfxError, Surface, OUT_H, out_w};
use slot_store::{Platform, Core, stamp_now};
use slot_power::{Battery, Charge};
use crate::library::{carts_by_platform, RomEntry, LIBRARY};
use slot_ui::{
    board_face, chip_face, pak_chip_face, chip_shadow_face, socket_face, quick_value_face, cart_face_with_material,
    cart_shadow, gb_cart_shadow, lift_of,
    lid_toward, board_toward,
    grown, Draw, GbShell, Shelf, SlotChrome, SOCKET_W, SOCKET_H,
    TURN_PAD,
    hint_face, arrows_hint_face, title_face, photo_face, Polaroids, Printed, HINT_H, HINT_EDGE, draw_slot_name, draw_platform_name, platform_name_face,
    icon_face, badge_face, menu_face, Icon, LinkBadge, BOLT_PX, HUD_INK,
    Hud, HudKind, FfState, Toast, toast_face, QUICK_PITCH, centred_hints, LEGEND_GAP, MOUTH_H,
    sticker_face_konkr, StickerFields, STICKER_W, STICKER_H, quick_caret_face,
    onboarding_instruction_face, onboarding_note_face,
};
use slot_ui::menu_style::{self, menu_ground, PILL_H, PILL_LEFT, PILL_RIGHT};

/// Upload a Slot face at whatever density it was rendered at. Draws keep
/// using the face's logical `w`/`h`; only the texel count differs.
trait FaceTextures {
    fn create_face(&mut self, face: &impl slot_ui::Face) -> slot_gfx::TexId;
    fn update_face(&mut self, tex: slot_gfx::TexId, face: &impl slot_ui::Face);
}

impl FaceTextures for Compositor {
    fn create_face(&mut self, face: &impl slot_ui::Face) -> slot_gfx::TexId {
        let (w, h) = face.texels();
        self.create_texture(w, h, face.rgba())
    }

    fn update_face(&mut self, tex: slot_gfx::TexId, face: &impl slot_ui::Face) {
        let (w, h) = face.texels();
        self.update_texture(tex, w, h, face.rgba());
    }
}

// Android GLSurfaceView owns EGL context creation, current context and buffer swaps.
#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
}

struct AndroidSurface {
    size: (u32, u32),
}

impl Surface for AndroidSurface {
    fn make_current(&mut self) -> Result<(), GfxError> {
        Ok(())
    }

    fn window_size(&self) -> (u32, u32) {
        self.size
    }

    fn swap(&mut self) -> Result<(), GfxError> {
        Ok(())
    }

    fn proc_address(&self, name: &str) -> *const c_void {
        CString::new(name)
            .map(|c| unsafe { eglGetProcAddress(c.as_ptr()) })
            .unwrap_or(std::ptr::null())
    }
}

#[derive(Clone)]
enum Input {
    Key(i32, bool),
    /// A finger on the screen (runtime/touch.rs): action, x and y from 0
    /// to 1 across the screen, Android's event time in ms.
    Touch(u8, f32, f32, i64),
    /// A key of one of Android's input devices (Settings > Controls).
    PadKey { device: i32, code: i32, pressed: bool, stick: bool },
    /// Normalized analog thumbstick axes from an Android input device.
    PadSticks { device: i32, lx: f32, ly: f32, rx: f32, ry: f32 },
    /// Every controller connected now.
    Controllers(Vec<crate::controls::Device>),
    // Predefined shelf UI states from Android: no untrusted or long text on GL.
    ShelfStatus(u8),
    /// A scan's progress: carts read and how many, 0 while listing folders.
    ScanProgress(u32, u32),
    UpdateStatus(u8, String, String, bool),
    /// The update's download, 0 to 100 %.
    UpdateProgress(u8),
    Reset,
    /// A Retroid's centre key pressed twice: its firmware sends Android's
    /// Home, which comes back to slot. (the home app) as this.
    RetroidHome,
    GameReady { uri: String, path: String },
    GameError { uri: String, message: String },
    Exit,
    Suspend,
    ReloadVisuals,
    ReloadCartLabel { uri: String },
    /// Cart Studio's pictures for a cart: the real label and the logo.
    StudioArt { uri: String, real: Option<Vec<u8>>, logo: Option<Vec<u8>>, kind: i32, name: String },
    // Android announces network return; only wake the HTTP retry timer.
    // Never infer RA API authentication/reachability from Wi-Fi alone.
    RaNetworkAvailable,
    RaAccountConfigured,
    // Kotlin acquires the multicast lock before returning a Wi-Fi IPv4.
    LinkNetworkReady(String),
    LinkNetworkError(String),
    LinkPeerRomConsent(i32),
    RaPrefetchHash(String, u32),
    ExternalReturn,
    /// The Android game handed over came back (Home, Back, or it closed).
    AndroidReturn,
    /// A folder was chosen from Library: back to the shelf, to see it fill.
    ExternalClose,
    /// Library > RomM (runtime/romm.rs): the server's games, a status (0
    /// loading, 1 a message, 3 close), a label fetched, a download's
    /// progress and each download's end; a Game Boy family game's header,
    /// read from the server, for its shell.
    RommCatalog(Vec<romm::RommEntry>),
    RommStatus(i32, String),
    RommLabel(i64),
    RommHeader(romm::RommEntry),
    RommProgress(i32, i32, i32),
    RommDownloaded(i64, bool),
    /// Library > RomM: SELECT's filters.
    RommFilter(romm::RommFilter),
    /// Android deleted (or couldn't delete) a game's ROM file.
    GameDeleted(String, bool),
    /// A slot. button released by the system rather than by the player
    /// (RG Rotate): `held` is a long press Android took over (eject), else
    /// the press is just forgotten, with no tap.
    SlotButtonReleased { held: bool },
    /// RG Rotate lid: closed (true) or opened (false).
    /// Shut, and whether at once (no cover animation).
    LidCover(bool, bool),
    /// While closed with no game: the shelf moves on by one cart.
    LidStep,
    /// Cart share (runtime/cart_share.rs): the Wi-Fi's address and this
    /// handheld's name, or why not; a cart's file copied for a send; a game
    /// received, put in the ROM folder; the save's choice at its first launch.
    ShareNetwork(String, String),
    ShareNetworkError(String),
    ShareRomReady(String),
    ShareImported(String),
    ShareSaveChoice(i32),
}

static INPUT: Mutex<VecDeque<Input>> = Mutex::new(VecDeque::new());
static REQUEST: Mutex<Option<String>> = Mutex::new(None);
/// Settings > Systems > Android's options as MainAndroidGames reads them
/// (settings::android_options).
pub(crate) static ANDROID_OPTIONS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);
/// The Android game handed over starts afresh: A or the slot. button held
/// as its cart went in (fresh_launch). MainAndroidGames takes it.
pub(crate) static ANDROID_FRESH: AtomicBool = AtomicBool::new(false);
/// The Android game's last picture (B,G,R,X rows, width, height), taken by
/// slot.'s service as it brought slot. back: the cart's screen shows it as
/// it goes off, as a game's (3.5.0, Siham 2026-12-11).
pub(crate) static ANDROID_PICTURE: Mutex<Option<(Vec<u8>, u32, u32)>> = Mutex::new(None);
/// What Android says of slot.'s Android system: bit 0 the slot. button's
/// service is on, bit 1 slot. is the Home app.
/// UI_ACTION: the Android games listed again, Android's accessibility
/// settings (the MODE button's service), Android's Home app setting.
const ANDROID_GAMES_ACTION: i32 = 100;
const ANDROID_MODE_ACTION: i32 = 101;
const ANDROID_HOME_ACTION: i32 = 102;
/// The Home app's name when it isn't slot. ("" unknown or none chosen).
pub(crate) static ANDROID_HOME_NAME: Mutex<String> = Mutex::new(String::new());
/// UI_ACTION: the MODE button's service turned off from slot. (it may
/// turn itself off; turning it on is the player's, in Android's settings).
const ANDROID_MODE_OFF_ACTION: i32 = 103;
pub(crate) static ANDROID_STATUS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Android's version (Build.VERSION.SDK_INT), 0 until the app says. From
/// Android 14 (34) no app can stop another: Settings > Systems > Android
/// shows On Eject and In Recent Apps only below it (3.5.0-beta22).
pub(crate) static ANDROID_SDK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Whether slot. can stop the Android games it leaves (Android 13 and older).
pub(crate) fn android_games_closable() -> bool { ANDROID_SDK.load(Ordering::Acquire) < 34 }
// The core the requested cart boots on, as its platform resolves it: Android
// names the save folder from it before the ROM is opened.
static LAUNCH_CORE: Mutex<Option<(String, Core)>> = Mutex::new(None);
static LABEL_PICK_REQUEST: Mutex<Option<String>> = Mutex::new(None);
/// File name in Wallpapers/ that Import / Delete Wallpaper acts on: user.png,
/// or the current shelf's <shelf>.png while the Shelf wallpaper is picked.
pub(crate) static WALLPAPER_TARGET: Mutex<Option<String>> = Mutex::new(None);
static UI_ACTION: Mutex<VecDeque<i32>> = Mutex::new(VecDeque::new());
static SAVE_SYNC: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// The cart whose eject's state is still being written in the background:
/// only its own next launch waits for it.
static STATE_WRITTEN_FOR: Mutex<Option<String>> = Mutex::new(None);
static SHARE_SAVES_ENABLED: AtomicBool = AtomicBool::new(false);
/// The display's landscape size in pixels, set by Android before the first
/// surface. 0 keeps the KONKR's 960x640.
static PANEL_SIZE: AtomicU64 = AtomicU64::new(0);

/// Paused Screen row choosing the game's size: GBA off the 3:2 KONKR, and
/// the home consoles everywhere (Integer / Original Ratio / Stretch).
const SCREEN_SIZE_KEY: usize = 40;
use crate::settings::{CORE_SMS_KEY, CORE_GG_KEY, CORE_NGP_KEY, CORE_LYNX_KEY, CORE_PICO8_KEY,
    SHADER_SMS_KEY, SHADER_GG_KEY, SHADER_NGP_KEY, SHADER_WS_KEY, SHADER_LYNX_KEY,
    BEZEL_SMS_KEY, BEZEL_GG_KEY, BEZEL_NGP_KEY, BEZEL_WS_KEY,
    BEZEL_LYNX_KEY, BEZEL_POKEMINI_KEY, POKEMINI_FILTER_KEY, SHADER_PICO8_KEY,
    CORE_PCE_KEY, SHADER_NEOGEO_KEY, SHADER_PCE_KEY, BEZEL_NEOGEO_KEY, BEZEL_PCE_KEY,
    BEZEL_PICO8_KEY, CORE_PSX_KEY, SHADER_PSX_KEY, BEZEL_PSX_KEY};
/// "INTEGER", "ORIGINAL RATIO", "STRETCH" in the setting value faces.
const SCREEN_SIZE_VALUE: usize = 67;

/// A canvas fitted to a panel that isn't 3:2: the game uses the real panel.
fn fitted_canvas() -> bool {
    slot_gfx::out_w() != slot_gfx::BASE_W
}

/// Whether the 3:2 game frame is a whole multiple of 240x160 on `panel`.
fn whole_game_scale(panel: (u32, u32)) -> bool {
    if fitted_canvas() { return true; }
    let h = slot_gfx::default_area()[3] * panel.1 as f32 / OUT_H as f32;
    let k = h / slot_gfx::SRC_H as f32;
    k >= 1.0 && (k - k.round()).abs() < 0.01
}

/// A KONKR Pocket Advance: its 960x640 panel, or its Android model GT78-VN
/// (maker ARBOR; getprop on Siham's KPA, 2026-11-05).
fn is_konkr() -> bool {
    panel_size() == (960, 640) ||
        DEVICE_NAME.lock().unwrap_or_else(|e| e.into_inner()).1.eq_ignore_ascii_case("GT78-VN")
}

pub(crate) fn panel_size() -> (u32, u32) {
    let packed = PANEL_SIZE.load(Ordering::Acquire);
    let (w, h) = ((packed >> 32) as u32, packed as u32);
    if w == 0 || h == 0 { (960, 640) } else { (w.max(h), w.min(h)) }
}
// -1 = preserve ordinary Slot rule, 0 = start from SRAM, 1 = user chose
// existing destination-core state in the explicit Share Saves dialogue.
static NEXT_RESUME_MODE: AtomicI32 = AtomicI32::new(-1);
static CART_SFX: Mutex<VecDeque<i32>> = Mutex::new(VecDeque::new());
const CART_INSERT_SFX: i32 = 1;
const CART_EJECT_SFX: i32 = 2;
// Exact upstream Slot timeline: 450ms mechanical seating + 280ms hold.
const INSERT_S: f32 = 0.73;
const SEATED_AT: f32 = 0.45;
// Seated PSX disc spin-up and fade to black before core init (matching
// cloudwithax/unslot's launch feel so heavy disc cores never hitch the spin).
const DISC_SPIN_S: f32 = 0.9;
const DISC_SPIN_UP_S: f32 = 0.5;
const DISC_SPIN_RAD_S: f32 = 4.0 * std::f32::consts::PI;
const DISC_DARK_S: f32 = 0.35;
const DISC_LAUNCH_S: f32 = INSERT_S + DISC_SPIN_S + DISC_DARK_S;

fn disc_turn(inserted_for: f32) -> f32 {
    if inserted_for <= SEATED_AT {
        return 0.0;
    }
    let s = inserted_for - SEATED_AT;
    if s < DISC_SPIN_UP_S {
        DISC_SPIN_RAD_S * s * s / (2.0 * DISC_SPIN_UP_S)
    } else {
        DISC_SPIN_RAD_S * (s - DISC_SPIN_UP_S / 2.0)
    }
}

fn disc_dim(inserted_for: f32) -> f32 {
    let start = INSERT_S + DISC_SPIN_S;
    if inserted_for <= start {
        0.0
    } else {
        ((inserted_for - start) / DISC_DARK_S).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod disc_launch_tests {
    use super::*;

    #[test]
    fn psx_disc_spins_up_after_seating_and_fades_to_black_before_launch() {
        assert_eq!(disc_turn(0.0), 0.0);
        assert_eq!(disc_turn(SEATED_AT), 0.0);
        let mid = disc_turn(SEATED_AT + DISC_SPIN_UP_S * 0.5);
        let full = disc_turn(SEATED_AT + DISC_SPIN_UP_S);
        let later = disc_turn(INSERT_S + DISC_SPIN_S);
        assert!(mid > 0.0 && full > mid && later > full);
        // Constant angular velocity after spin-up.
        let dt = 0.25;
        let dtheta = disc_turn(SEATED_AT + DISC_SPIN_UP_S + dt) - full;
        assert!((dtheta - DISC_SPIN_RAD_S * dt).abs() < 1e-4);

        assert_eq!(disc_dim(0.0), 0.0);
        assert_eq!(disc_dim(INSERT_S + DISC_SPIN_S), 0.0);
        let half = disc_dim(INSERT_S + DISC_SPIN_S + DISC_DARK_S * 0.5);
        assert!((half - 0.5).abs() < 1e-4);
        assert_eq!(disc_dim(DISC_LAUNCH_S), 1.0);
        assert_eq!(disc_dim(DISC_LAUNCH_S + 1.0), 1.0);
    }
}
// Original Slot starts the 48-kHz insert clip 97ms before the cart seats,
// so the recorded contact lands at 450ms, not 143ms early.
const INSERT_SOUND_LEAD_S: f32 = 0.097;
const INSERT_SOUND_PROGRESS: f32 = (SEATED_AT - INSERT_SOUND_LEAD_S) / SEATED_AT;
// Upstream Slot screen power transition times (app.rs).
const SCREEN_POWER_ON_S: f32 = 0.22;
const SCREEN_POWER_OFF_S: f32 = 0.16;
const EJECT_S: f32 = 0.45;
const EJECT_HOLD_S: f32 = 0.35; // Original Slot hold after CRT-off.
/// Android's transition back to slot. (3.5.0-beta1 video, KPA: about
/// 0.25 s): the Android game's screen goes off once it is over.
const ANDROID_BACK_S: f32 = 0.40;
// Slightly later than upstream's first-motion eject click, by request:
// retain the original 160ms CRT + 350ms hold + 450ms travel unchanged.
const EJECT_SOUND_DELAY_S: f32 = 0.040;
const EJECT_SOUND_PROGRESS: f32 = 1.0 - EJECT_SOUND_DELAY_S / EJECT_S;
const SELECT_CHORD_MS: u128 = 600;
const SELECT_TAP_FRAMES: u8 = 3;
/// slot. original's in-game menu: the paused game under this much black.
const GAME_MENU_SCRIM: f32 = 0.65;
/// The game menu waits this long for a second slot. tap (Save States).
const MENU_REVEAL_MS: u64 = 120;
/// A second slot. press this soon after a tap opens Save States.
const DOUBLE_TAP_MS: u128 = 360;
const SHELF_STATUS_TEXT: [&str; 10] = [
    "", "SCANNING CARTRIDGES...", "NO GAMES FOUND",
    "LIBRARY IMPORT FAILED", "FOLDER ACCESS EXPIRED",
    "CANNOT READ ROM FOLDER", "FOLDER PICKER UNAVAILABLE",
    "FOLDER PERMISSION FAILED",
    // 8: RomM's games downloading onto an empty shelf, drawn as the first
    // scan, never "NO GAMES FOUND" (Siham 2026-11-16).
    "DOWNLOADING GAMES...",
    // 9: the ROM folder was deleted (its storage is here).
    "ROM FOLDER NOT FOUND",
];
/// The statuses drawn as the first scan (a bar and a count).
fn status_has_bar(status: u8) -> bool { matches!(status, 1 | 8) }
// Original Slot records ~30 rewind states/sec and replays ~60/sec (~2x).
// Android v1.2.2 recorded/replayed ~10/sec (~1x). Playback rate is computed
// by settings::rewind_step_seconds, never confused with capture frequency.

const FF_DOUBLE_TAP_MS: u128 = 320;
static MESSAGE: Mutex<Option<String>> = Mutex::new(None);
// Android may offer a toast to the native carousel only when its title
// region is free. The GL thread owns the texture and animation.
static SHELF_TOAST_ALLOWED: AtomicBool = AtomicBool::new(false);
static SHELF_TOAST_REQUEST: Mutex<Option<(String, bool, Instant)>> = Mutex::new(None);
/// The edit mode is on (beta17): hidden games stay on the shelves, as
/// ghosts, so Y can show them again.
static SHOW_HIDDEN: AtomicBool = AtomicBool::new(false);
/// The shelves to be built again in place from the library they have (the
/// edit mode on or off, with hidden games).
static RESHELVE: AtomicBool = AtomicBool::new(false);
/// Shelves' edit mode: hidden systems keep their carts, their tiles shown
/// as ghosts with them (beta20).
static SHOW_HIDDEN_SYSTEMS: AtomicBool = AtomicBool::new(false);
/// A two-finger gesture from Android: 1 held, 2 down, 3 up (beta17); 4 two
/// fingers down, 5 they moved or left before the hold (beta17.1).
static TWO_FINGERS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
// RA worker runs off the GL thread. The engine samples its nonblocking status
// and forwards bounded, sanitized user-facing notices to Android's main thread.
static RA_NOTICES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static RA_STATUS: Mutex<Option<String>> = Mutex::new(None);
static RA_INDICATORS: Mutex<Option<String>> = Mutex::new(None);
static RA_SURFACE_VISIBLE: AtomicBool = AtomicBool::new(false);
// F10: do not allocate, stringify and lock a new RA JSON status on every
// 60/120Hz GL draw. Only publish on actual status/progress changes.
static RA_STATUS_KEY: AtomicU64 = AtomicU64::new(u64::MAX);
const RA_NOTICE_LIMIT: usize = 8;
// Up to 96 prepared cartridge faces (~70 MiB worst-case native RGBA artwork).
// KONKR has 4 GiB shared RAM; the LRU still reuses existing GLES textures.
const CART_TEXTURE_CACHE_CAPACITY: usize = 160;

/// Steps between two carts on a shelf that wraps around.
fn cyclic_distance(a: usize, b: usize, len: usize) -> usize {
    if len == 0 { return 0; }
    let d = a.abs_diff(b) % len;
    d.min(len - d)
}
// Leave headroom for in-flight uploads and newly created collection racks.
const CART_IDLE_PREFETCH_CAP: usize = 120;
/// Carts asked for ahead of the screen while the shelf moves.
const CART_LOOK_AHEAD: i32 = 6;
/// The shelf at rest this long: its carts go into the disk cache.
const DISK_FILL_AFTER: Duration = Duration::from_secs(3);
/// Carts a disk fill covers (the disk cache keeps 3000 faces).
const DISK_FILL_CAP: usize = 2500;
const CART_IDLE_GRACE: Duration = Duration::from_millis(400);
const CART_GPU_UPLOAD_BUDGET: Duration = Duration::from_millis(2);

fn ra_notice_payload(title: &str, detail: &str, earned: bool, badge: Option<&Path>) -> String {
    let clean = |value: &str, limit: usize| -> String {
        value.chars().filter(|ch| !ch.is_control()).take(limit).collect()
    };
    // BadgeName is validated by slot_achievements::badges::path before being
    // attached to Notice. Android must still verify canonical app-private path
    // before reading the image. Empty means fall back to a Slot glyph.
    serde_json::json!({
        "title": clean(title, 100),
        "detail": clean(detail, 160),
        "earned": earned,
        "badge": badge.and_then(|path| path.to_str()).unwrap_or(""),
    }).to_string()
}

fn queue_ra_notice(queue: &mut VecDeque<String>, payload: String) {
    if queue.len() >= RA_NOTICE_LIMIT { queue.pop_front(); }
    queue.push_back(payload);
}

static PATHS: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);
// F9: loss diagnostics only; never used to pace or drop native PCM.
// Cumulative atomics, sampled as deltas by the Android audio worker
// every ~5 seconds.
static AUDIO_FIFO_OVERFLOW_EVENTS: AtomicU64 = AtomicU64::new(0);
static AUDIO_FIFO_DROPPED_SHORTS: AtomicU64 = AtomicU64::new(0);

static AUDIO: Mutex<VecDeque<i16>> = Mutex::new(VecDeque::new());
static PLAYING: AtomicBool = AtomicBool::new(false);
static SAMPLE_RATE: AtomicI32 = AtomicI32::new(0);
// RETROARCH pacing inputs from Kotlin: the panel refresh rate (mHz) and the
// AudioTrack queue depth/capacity in frames, sampled by the audio worker.
static DISPLAY_REFRESH_MILLIHZ: AtomicI32 = AtomicI32::new(0);

/// Match a core's native refresh if the panel can show every frame at an
/// integer refresh multiple; otherwise use its own 60Hz pulldown mode.
/// PokeMini and Beetle WonderSwan preserve game/audio speed by emulating
/// their missing intermediate frames inside a 60Hz libretro callback.
/// Unknown Android display rate falls back to 60Hz (KPA's normal display).
pub(crate) fn handheld_core_60hz(native_hz: f64) -> bool {
    let display_hz = f64::from(DISPLAY_REFRESH_MILLIHZ.load(Ordering::Acquire)) / 1000.0;
    handheld_core_60hz_for_display(native_hz, display_hz)
}

pub(crate) fn handheld_core_60hz_for_display(native_hz: f64, display_hz: f64) -> bool {
    if !(native_hz > 0.0) || !(display_hz > 0.0) { return true; }
    let multiple = (display_hz / native_hz).round().max(1.0);
    ((display_hz / native_hz) - multiple).abs() > 0.02
}
static AUDIO_OUT_QUEUED_FRAMES: AtomicI32 = AtomicI32::new(0);
static AUDIO_OUT_CAPACITY_FRAMES: AtomicI32 = AtomicI32::new(0);
static DISPLAY_SYNC: AtomicBool = AtomicBool::new(false);
// Frame Pacing NATIVE for the running solo game: Kotlin renders
// continuously and the blocking buffer swap paces the core (RetroArch's own
// loop). False (RESPONSIVE, menus, Link) renders on Choreographer VSyncs.
static RA_SWAP_LOOP: AtomicBool = AtomicBool::new(false);
// Updated by the GL owner after an entirely settled, fully preloaded shelf frame.
// Kotlin may switch the idle carousel to requestRender without affecting games.
static CAROUSEL_QUIET: AtomicBool = AtomicBool::new(false);
// Android reports the exact device model before the first EGL surface is made.
// Used only to choose initial settings when no stored settings file exists.
static RPC_DEFAULT_RESPONSIVE: AtomicBool = AtomicBool::new(false);
// How the handheld names itself (Kotlin: model, with its maker before a short
// code such as RG405M) and its Android model, for the About sticker.
pub(crate) static DEVICE_NAME: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
// The GLES owner reports a stable selection, never dereferencing SAF URIs itself.
static WARM_ROM_URI: Mutex<Option<String>> = Mutex::new(None);
// Read-only GL-owned library swap gate for Kotlin's background scanner.
static LIBRARY_UPDATE_SAFE: AtomicBool = AtomicBool::new(false);
// A12 diagnostic A/B. Default keeps A11 recovery; flag file selects legacy.
static MGBA_CABLE_RECOVERY: AtomicBool = AtomicBool::new(true);
// Android AudioTrack time-stretches 2x game audio while preserving pitch.
// Expose the current transport speed separately from libretro's sample rate.
static AUDIO_SPEED_PERMILLE: AtomicI32 = AtomicI32::new(1000);
/// slot.'s own volume (#157), 0..=100 %: Kotlin's game track and cart sounds.
pub(super) static VOLUME_PERCENT: AtomicI32 = AtomicI32::new(100);
/// Fast Forward MAX: at most this many frames, for at most this long, in
/// one refresh (about two thirds of a 60 Hz one).
const FF_MAX_FRAMES: usize = 120;
const FF_MAX_BUDGET_US: u64 = 11_000;
static FF_AUDIO_SUPPORTED: AtomicBool = AtomicBool::new(true);
static FF_AUDIO_ENABLED: AtomicBool = AtomicBool::new(true);
static RUMBLE_STRENGTH: AtomicI32 = AtomicI32::new(0);
static RUMBLE_PEAK: AtomicI32 = AtomicI32::new(0);

fn clear_rumble() {
    RUMBLE_STRENGTH.store(0, Ordering::Release);
    RUMBLE_PEAK.store(0, Ordering::Release);
}
fn scale_rumble(strength: u16, level: u8) -> i32 {
    // Preserve nonzero signals, even at Low. Four levels are 25/50/75/100%.
    if strength == 0 || level == 0 { return 0; }
    (i32::from(strength) * i32::from(level.min(4)) / 4).max(1)
}
// Updated once per second by the GL thread; read-only and optional on Android.
static PERF_STATUS: Mutex<Option<String>> = Mutex::new(None);
static PERF_ACTIVE: AtomicBool = AtomicBool::new(false);
// Read-only 1 Hz emulator telemetry, independent of Show Stats UI.
static EMULATION_DIAGNOSTICS: Mutex<Option<String>> = Mutex::new(None);
// Read-only status bar snapshot for Android's upper shelf overlays.
// Updated on the GL thread alongside the *existing* Slot footer gate.
static SHELF_INDICATOR_FLAGS: AtomicI32 = AtomicI32::new(0);
// Read-only lifecycle bit polled by Kotlin; never touch WifiManager on GL.
static LINK_NEEDS_MULTICAST: AtomicBool = AtomicBool::new(false);
// Set while a Link session plays, so Kotlin holds Wi-Fi out of power save.
static LINK_ACTIVE: AtomicBool = AtomicBool::new(false);
static HOME_NETPLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
// Authenticated peer key fingerprint, never a user-supplied device name.
static LINK_PEER_LABEL: Mutex<Option<String>> = Mutex::new(None);
// Internet Multiplayer: the message Kotlin's share sheet sends (UI action 23).
static LINK_SHARE_TEXT: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone)]
struct SystemStatus {
    clock: String,
    battery: Option<Battery>,
    /// Today in Android's language ("Sat 14 Nov"), for the Rotate's clocks.
    date: String,
}
static SYSTEM_STATUS: Mutex<SystemStatus> = Mutex::new(SystemStatus {
    clock: String::new(), battery: None, date: String::new(),
});
// Android's existing status push owns the generation. The GL loop should not
// clone a String, acquire SYSTEM_STATUS, or reformat the clock every frame.
static SYSTEM_STATUS_REV: AtomicU64 = AtomicU64::new(1);

fn controls(code: i32) -> u16 {
    match code {
        97 => ButtonMask::B, 100 => ButtonMask::Y, 109 => ButtonMask::SELECT,
        108 => ButtonMask::START, 19 => ButtonMask::UP, 20 => ButtonMask::DOWN,
        21 => ButtonMask::LEFT, 22 => ButtonMask::RIGHT,
        96 => ButtonMask::A, 99 => ButtonMask::X,
        102 => ButtonMask::L, 103 => ButtonMask::R,
        // Six-button pads: slot.'s own C and Z, which Controls can map.
        98 => crate::controls::bit::C, 101 => crate::controls::bit::Z,
        _ => 0,
    }
}

/// Platform-aware joypad bit for a slot key code: PlayStation 1 maps L2/R2
/// (104/105) to dedicated SLOT_L2/SLOT_R2 bits that never collide with C/Z.
fn controls_for(platform: Platform, code: i32) -> u16 {
    if platform == Platform::Psx {
        match code {
            104 => return crate::controls::bit::SLOT_L2,
            105 => return crate::controls::bit::SLOT_R2,
            _ => {}
        }
    }
    controls(code)
}

// A consumed SELECT chord must also consume that key's release.
fn select_chord_bit(code: i32) -> u16 {
    match code {
        96 => 1, 97 => 2, 100 => 4, 102 => 8,
        103 => 16, 104 => 32, 105 => 64,
        19 => 128, 20 => 256, 21 => 512, 22 => 1024,
        _ => 0,
    }
}

/// Upstream slot-input: SELECT held, then HOME/MODE opens the Link menu.
/// Consume both the press and its release, otherwise HOME also opens the
/// regular game menu (or cancels the Link picker on release).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum SelectHomeAction { Pass, OpenLink, Swallow }

fn select_home_action(
    pressed: bool,
    select_held: bool,
    in_game: bool,
    may_open: bool,
    home_consumed: &mut bool,
) -> SelectHomeAction {
    if *home_consumed {
        if !pressed { *home_consumed = false; }
        return SelectHomeAction::Swallow;
    }
    if pressed && select_held && in_game && may_open {
        *home_consumed = true;
        return SelectHomeAction::OpenLink;
    }
    SelectHomeAction::Pass
}

fn set_message(message: String) {
    *MESSAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(message);
}

/// What the player reads when Android couldn't prepare a game: Kotlin
/// puts the step that failed before the reason (Siham 2026-11-16).
fn game_error_text(message: &str) -> &'static str {
    if message.starts_with("rom:") {
        "Can't read this game. Refresh Library."
    } else if message.starts_with("saves:") {
        "Save folder unreadable. Choose it again."
    } else {
        "Couldn't open this game. Check the ROM."
    }
}

/// Short user-facing sentence on screen; the technical cause goes to logcat.
/// Writes a game's settings off the GL thread (beta42); false without a
/// folder to write them in.
fn save_profile_later(profile: EmulationProfile, uri: &str, core: Core) -> bool {
    let Some(root) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(root, _)| root.clone())
    else { return false };
    let uri = uri.to_owned();
    crate::later_write::write(root.join(format!("game settings\u{1f}{uri}\u{1f}{core:?}")), move || {
        if let Err(error) = profile.save(&root, &uri, core) {
            set_error_message("Couldn't save this game's settings.", &error);
        }
    });
    true
}

/// Android's SystemClock.uptimeMillis(), to set native moments against the
/// Kotlin side's in the journal.
pub(crate) fn uptime_ms() -> i64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a valid out pointer for clock_gettime.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    now.tv_sec as i64 * 1000 + now.tv_nsec as i64 / 1_000_000
}

fn set_error_message(message: &str, detail: &dyn std::fmt::Display) {
    crate::game::log_launch_timing(&format!("{message} ({detail})"));
    set_message(message.into());
}


// A12 GL-thread-only diagnostic; no extra simulation step or GPU readback.
// Native draw duration is measured BEFORE GLSurfaceView's EGL buffer swap.
struct A12DrawProbe {
    started: Instant,
    callbacks: u64,
    steps0: u64,
    steps1: u64,
    steps2: u64,
    native_us_max: u64,
    over_16ms: u64,
    over_33ms: u64,
}
impl A12DrawProbe {
    fn new() -> Self {
        Self { started: Instant::now(), callbacks: 0, steps0: 0,
            steps1: 0, steps2: 0, native_us_max: 0,
            over_16ms: 0, over_33ms: 0 }
    }
    fn record(&mut self, steps: usize, us: u64, recovery: bool) {
        self.callbacks += 1;
        match steps {
            0 => self.steps0 += 1,
            1 => self.steps1 += 1,
            _ => self.steps2 += 1,
        }
        self.native_us_max = self.native_us_max.max(us);
        if us > 16_667 { self.over_16ms += 1; }
        if us > 33_333 { self.over_33ms += 1; }
        let span = self.started.elapsed();
        if span >= Duration::from_secs(5) {
            crate::game::log_launch_timing(&format!(
                "Link display pacing: recovery={} callbacks={} emu_fps={:.1} steps0={} steps1={} steps2={} native_us_max={} native_over_16ms={} native_over_33ms={}",
                if recovery { "a11" } else { "legacy" }, self.callbacks,
                (self.steps1 + 2 * self.steps2) as f64 / span.as_secs_f64(),
                self.steps0, self.steps1, self.steps2, self.native_us_max,
                self.over_16ms, self.over_33ms));
            *self = Self::new();
        }
    }
}
thread_local! {
    static A12_DRAW_PROBE: RefCell<Option<A12DrawProbe>> = const { RefCell::new(None) };
    // GL-owner only, no atomics, Java JNI roundtrip or per-frame logging.
    static FRAME_PHASE_PROBE: RefCell<Option<crate::frame_phases::PhaseWindow>> =
        const { RefCell::new(None) };
}
fn a12_draw_sample(linked: bool, steps: usize, native_us: u64, recovery: bool) {
    A12_DRAW_PROBE.with(|probe| {
        let mut probe = probe.borrow_mut();
        if linked {
            probe.get_or_insert_with(A12DrawProbe::new).record(steps, native_us, recovery);
        } else {
            *probe = None;
        }
    });
}

// All engine / OpenGL work occurs on GLSurfaceView's dedicated GL thread.
thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LinkEntry { Shortcut, GameMenu, Stopped }

impl LinkEntry {
    fn back(self, linked: bool, requires_relaunch: bool) -> ShelfOverlay {
        match self {
            Self::Shortcut => ShelfOverlay::None,
            Self::Stopped => ShelfOverlay::GameMenu { row: 0 },
            Self::GameMenu => ShelfOverlay::GameMenu {
                row: pause_rows(linked, requires_relaunch, true).iter()
                    .position(|item| *item == PauseRow::Multiplayer).unwrap_or(0),
            },
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ShelfOverlay {
    None,
    Shelves { rack: usize },
    Menu { row: usize },
    Library { row: usize },
    /// Library > Saves & States.
    SavesStates { row: usize },
    Settings { row: usize },
    ScreenSettings { row: usize },
    ScreenSystemSettings { platform: Platform, row: usize },
    GameplaySettings { row: usize },
    EmulationSettings { row: usize },
    /// Settings > Interface > Status Bar.
    InterfaceSettings { row: usize },
    /// Settings > Handheld: the RG Rotate's own page.
    RotateSettings { row: usize },
    /// Settings > Interface.
    GeneralSettings { row: usize },
    /// Settings > Interface > Wallpaper: General's, or a shelf's own.
    WallpaperSettings { row: usize },
    /// Settings > Controls, and its Port 1 / Port 2 pages.
    ControlsSettings { row: usize },
    ControlsPort { port: usize, row: usize },
    /// Systems > [system] > Controls (game: false), or the in-game
    /// Settings > Controls of the game being played (game: true).
    LayoutPorts { platform: Platform, game: bool, row: usize },
    /// Settings > Controls > Hotkeys.
    Hotkeys { row: usize },
    LayoutPort { platform: Platform, game: bool, port: usize, row: usize },
    // Pause submenus never mutate the global Settings object.
    PauseSettings { row: usize },
    PauseScreenSettings { row: usize },
    PauseGameplaySettings { row: usize },
    PauseEmulationSettings { row: usize },
    About { row: usize },
    Core,
    GameMenu { row: usize },
    Multiplayer,
    States,
    /// Game menu > Cheats: the game's cheat files, each cheat on or off.
    Cheats { row: usize },
    /// X on a cart: its label and shell (runtime/cart_studio.rs).
    CartStudio,
    CartLibrary,
    /// Library > RomM: the server's games to download (runtime/romm.rs).
    Romm,
    /// Collections & Visibility, slot.'s own pages (runtime/organizer_ui.rs).
    Organizer { row: usize },
    /// Menu > Apps: Android's apps (runtime/apps_page.rs).
    Apps,
}

const MENU_TEXT: [&str; 205] = [
    "MENU",                             // 0
    "Library",                          // 1
    "Cart Studio",                      // 2
    "RetroAchievements",               // 3
    "A Select     B Back",              // 4
    "LIBRARY",                          // 5
    "Choose ROM Folder",               // 6
    "Choose Save Folder",              // 7
    "Choose Save State Folder",        // 8
    "Refresh Library",                 // 9
    "RetroArch core folders",           // 10
    "CART STUDIO",                      // 11
    "A: Open Cart Studio",             // 12
    "RETROACHIEVEMENTS",               // 13
    "A: RA account / sign in",         // 14
    "SELECT CORE",                      // 15
    "mGBA",                             // 16
    "gpSP",                            // 17
    "A Confirm     B Back",             // 18
    "GAME MENU",                        // 19
    "Resume",                           // 20
    "Save and Eject",                   // 21
    "Save States",                      // 22
    "A Select     B Back",              // 23
    "Choose BIOS Folder",               // 24
    "Settings",                         // 25
    "SETTINGS",                         // 26
    "Fast Forward",                     // 27
    "Fast Forward Sound",               // 28
    "Color Correction",                 // 29
    "Rumble",                           // 30
    "About",                            // 31
    "SCREEN",                           // 32
    "GAMEPLAY",                         // 33
    "GBA Shader",                       // 34
    "GB / GBC Shader",                  // 35
    "GB Palette",                       // 36
    "Rewind",                           // 37
    "X/Y Buttons",                       // 38
    "Auto Save on Eject",               // 39
    "",                                 // 40 retired
    "",                                 // 41 retired
    "",                                 // 42 retired
    "Import Wallpaper",                 // 43
    "",                                 // 44 retired
    "Delete Wallpaper",                 // 45
    "",                                 // 46 retired
    "",                                 // 47 retired
    "Apps",                             // 48
    "Emulation",                        // 49
    "EMULATION",                        // 50
    "Show Stats",                       // 51
    "Frame pacing",                     // 52
    "STANDARD",                         // 53
    "RESPONSIVE",                       // 54
    "Run-Ahead",                        // 55
    "GAME EMULATION",                   // 56
    "Reset to global",                  // 57
    "Status Bar",                       // 58
    "STATUS BAR",                       // 59
    "Wi-Fi",                            // 60
    "Bluetooth",                        // 61
    "App Integrations",                 // 62 legacy
    "Wi-Fi Icon",                       // 63
    "Bluetooth Icon",                   // 64
    "App Icons",                        // 65
    "Multiplayer",                      // 66
    "End Link",                         // 67
    "",                                 // 68 retired: old non-Slot Multiplayer title
    "",                                 // 69 retired: LinkRow::text() is upstream
    "",                                 // 70 retired: LinkRow::text() is upstream
    "",                                 // 71 retired: no extraneous mode heading
    "",                                 // 72 retired: no extraneous mode heading
    "",                                 // 73 retired: LinkStep::line() is upstream
    "",                                 // 74 retired: upstream says Linked
    "",                                 // 75 retired: LinkFail::line() is upstream
    "",                                 // 76 retired: no middle-page helper text
    "",                                 // 77 retired: upstream shows A OK
    "Eject to play solo",               // 78
    "Share Core Saves",                 // 79
    "",                                  // 80 retired: value rendered at right
    "Interface",                          // 81, Slot v1.7's General (Siham 2026-11-09)
    "INTERFACE",                          // 82
    "Wallpaper",                          // 83
    "Wallpaper Tint",                     // 84
    "Theme",                              // 85
    "Recents",                            // 86
    "Game Titles",                        // 87
    "GBC Shader",                         // 88
    "GB Shader",                          // 89
    "Bezel",                              // 90
    "Game Boy Advance",                   // 91
    "Game Boy Color",                     // 92
    "Game Boy",                           // 93
    "SOFTWARE UPDATE",                  // 94
    "Check for Updates",                // 95
    "Release Notes",                    // 96
    "Download & Install",              // 97
    "Automatic Checks",                 // 98
    "Up to date",                       // 99
    "New update available",             // 100
    "Checking for updates",             // 101
    "Downloading update",               // 102
    "Unable to check",                  // 103
    "OFF",                              // 104
    "ON",                               // 105
    "Update available",                 // 106
    "SOFTWARE UPDATE  >",              // 107, actionable About row
    "INSTALLED VERSION",                // 108
    "AVAILABLE VERSION",                // 109
    "Install Update",                    // 110
    "UP TO DATE",                        // 111
    "CHECKING...",                       // 112
    "CHECK FAILED",                      // 113
    "DOWNLOADING...",                    // 114
    "AVAILABLE",                         // 115
    "Time Format",                       // 116, Its-TroyM PR #2
    "SYSTEMS",                           // 117
    "Default Core",                      // 118
    "Sun",                               // 119, Boktai's solar sensor
    "Screen Ratio",                       // 120
    "NES",                               // 121
    "Super Nintendo",                    // 122
    "Mega Drive",                        // 123
    "Shader",                            // 124, NES / SNES / Mega Drive
    "Controls",                          // 125, Settings > Controls
    "Frame Blending",                    // 126, Systems / in-game Screen
    "Clock & Battery",                   // 127, Status Bar
    "Icons",                             // 128
    "Wi-Fi & Bluetooth",                 // 129
    "Apps",                              // 130
    "LCD Effect",                        // 131, Game Boys (Siham 2026-11-09)
    "Dither Blending",                    // 132, Mega Drive GDAPT
    "Shelf",                              // 133, Interface: whose wallpaper
    "Cheats",                             // 134, game menu (Siham 2026-11-09)
    "RomM Server",                        // 135, Library, after Choose ROM Folder
    "Upscaler",                           // 136, GBA Video Screen (Siham 2026-11-10)
    "Sensitivity",                        // 137, tilt and gyro games (Siham 2026-11-12)
    "RG Rotate",                          // 138, Interface, on that console only (Siham 2026-11-14)
    "RG ROTATE",                          // 139
    // 140-141: what the closed Rotate shows in a game and with none
    // (renamed Siham 2026-11-15).
    "Playing",                            // 140
    "Standby",                            // 141
    "Dim After",                          // 142
    "Sleep After",                        // 143
    "Sleep When Closed",                  // 144, the "Lock the screen" right
    "Game Info",                          // 145, Playing's title / time (Siham 2026-11-15)
    "Handheld",                           // 146, Settings: this console's own page (Siham 2026-11-14)
    "HANDHELD \u{b7} RG ROTATE",            // 147
    "WALLPAPER",                          // 148, Interface > Wallpaper
    // 149-152: Library in 2.5 (Siham 2026-11-16)
    "slot. Folder",                       // 149, its place at right (Siham 2026-11-19)
    "Saves & States",                     // 150, Library's page
    "SAVES & STATES",                     // 151
    "Sync Saves with RomM",               // 152
    // 153-155: Interface > Wallpaper's looks (Siham 2026-11-19).
    "Blur",                               // 153
    "Halo",                               // 154
    "Tint",                               // 155, Darken in 2.5's first betas
    "3.0 Test Shelf",                     // 156, Interface (3.0.0-cartes1)
    "Master System",                      // 157, Systems (3.0)
    "Game Gear",                          // 158
    "Neo Geo Pocket",                     // 159
    "WonderSwan",                         // 160
    "Lynx",                               // 161
    "Pokemon mini",                       // 162
    "LCD Filter",                         // 163, Pokemon mini (Siham 2026-11-21)
    // 164-166: the 3.0 systems' own options (3.0.0-materials3).
    "Sprite Limit",                       // 164, Master System, Game Gear
    "Language",                           // 165, Neo Geo Pocket
    "LCD Mode",                           // 166, Pokemon mini
    "Palette",                            // 167, WonderSwan, Pokemon mini
    "Hide Left Bar",                      // 168, Master System
    "FM Sound",                           // 169, Master System
    "Screen Shake",                       // 170, Pokemon mini
    "WS Palette",                         // 171, WonderSwan (Siham 2026-11-22)
    "PK Palette",                         // 172, Pokemon mini
    "Bezel",                              // 173, no longer shown (plain Bezel)
    "Sync States with RomM",              // 174, Library > Saves & States (3.0, beta)
    "Hide Side Bars",                     // 175, NES: left and right (Siham 2026-11-23)
    "Audio Filter",                       // 176, NES + WonderSwan optional analogue audio
    "Shelves",                            // 177, Interface: Scroll or Grid (3.0.1-beta12)
    "Companion",                          // 178, Game Menu: PokeDaisy's companion (X)
    "Quick Menu",                         // 179, Game Menu: PokeDaisy's quick menu (L3)
    "PICO-8",                             // 180, Systems
    "Intro",                              // 181, Screen: PokeDaisy's start-up screens
    "Neo Geo",                            // 182, Systems (3.2)
    "PC Engine",                          // 183
    "BIOS",                               // 184, Neo Geo: AES, MVS or Universe BIOS
    "Region",                             // 185, Neo Geo: Europe, USA or Japan
    "Pad",                                // 186, PC Engine: 2 or 6 buttons
    "Vignette",                           // 187, home consoles: darker edges
    "Curvature",                          // 188, home consoles: a curved tube
    "Cart Shadow",                        // 189, Interface: a soft shadow under the carts
    "Collections & Visibility",          // 190, Library organization
    "ALL GAMES HIDDEN",                    // 191, reversible library filter
    "Collections",                        // 192, unused since 3.5.0 (Wallpapers > Shelf lists them)
    "Multiplayer Rollback",               // 193, unused since 3.3.0 (always on)
    "Android",                            // 194, Settings > Systems > Android
    "Auto Detection",                     // 195, Android: the apps Android files as games
    "Show All Apps",                      // 196, Android: every app on its shelf
    "On Eject",                           // 197, Android: the game left open or closed
    "Back to slot.",                      // 198, Android: the slot. button's service
    "Home Screen",                        // 199, Android: Android's Home app
    "In Recent Apps",                     // 200, Android: games in Android's recent apps
    "Slot Cap Press",                     // 201, Android: the slot cap pressed over a game
    "Slot Cap Hold",                      // 202, Android: the slot cap held, and SELECT+START
    "PlayStation",                        // 203, Settings > Systems > PlayStation
    "Disc Swap",                          // 204, Game Menu: multi-disc PS1 tray swap
];

/// Settings > Systems, top to bottom: the shelves' own order.
const SYSTEM_ORDER: [Platform; 17] = crate::organizer::DEFAULT_SYSTEMS;
/// Each system's page title, in SYSTEM_ORDER.
const SYSTEM_TITLES: [usize; 17] = {
    let mut titles = [0; 17];
    let mut i = 0;
    while i < 17 {
        titles[i] = match SYSTEM_ORDER[i] {
            Platform::Gba => 91, Platform::Gbc => 92, Platform::Gb => 93,
            Platform::Nes => 121, Platform::Snes => 122, Platform::Md => 123,
            Platform::Sms => 157, Platform::Gg => 158, Platform::Ngp => 159, Platform::Ws => 160,
            Platform::Lynx => 161, Platform::Pokemini => 162, Platform::Pico8 => 180,
            Platform::NeoGeo => 182, Platform::Pce => 183, Platform::Psx => 203,
            Platform::Android => 194,
        };
        i += 1;
    }
    titles
};

fn populated_systems(nonempty:impl Fn(usize)->bool)->Vec<Platform> {
    SYSTEM_ORDER.into_iter().filter(|p|nonempty(*p as usize)
        || (*p==Platform::Gba&&nonempty(VIDEO_RACK))).collect()
}

#[cfg(test)]
#[test]
fn populated_systems_ignore_special_racks_and_include_gba_video() {
    assert_eq!(populated_systems(|_|false),Vec::<Platform>::new());
    assert_eq!(populated_systems(|r|r==VIDEO_RACK||r==Platform::NeoGeo as usize||r==FAVORITES_RACK),
        vec![Platform::Gba,Platform::NeoGeo]);
}
// Special racks follow the supported platforms, not hard-coded GB-era indices.
const RECENTS_RACK: usize = Platform::ALL.len();
const FAVORITES_RACK: usize = RECENTS_RACK + 1;
/// The 3.0 test shelf (3.0.0-cartes1), after Library > RomM's rack.
const TEST_RACK: usize = Platform::ALL.len() + 4;
const COLLECTION_BASE: usize = TEST_RACK + 1;
const COLLECTION_COUNT: usize = crate::organizer::MAX_COLLECTIONS;
/// Shelves' last collection tile (beta17): "+", a new collection. Never a
/// rack: nothing indexes the shelves with it.
const NEW_TILE: usize = usize::MAX / 2;
static ORGANIZER_TARGET: Mutex<Option<String>> = Mutex::new(None);

/// The 3.0 test shelf's carts (3.0.0-cartes1). Every 3.0 system has real
/// carts since 3.0.0-lynxmini1, so the shelf is empty and Interface no
/// longer offers it.
fn test_carts() -> Vec<slot_store::Cart> {
    Vec::new()
}

/// SETTING_VALUE_NAMES' "OFF".
const OFF_VALUE: usize = 5;
/// Every Settings value face, by index: setting_face gives these indices.
const SETTING_VALUE_NAMES: [&str; 249] = ["2×", "3×", "4×", "6×", "ON", "OFF",
                              "LCD3x", "Grid", "Dot", "Simpletex",
                              "STANDARD", "RESPONSIVE", "1 FRAME", "2 FRAMES",
                              "DISPLAY SYNC", "TURBO A/B", "A/B",
                              "None", "Random", "Default", "Default Blur",
                              "Dark", "Light", "Low", "Medium", "High", "Custom",
                               "LCD Grid V2", "Grid V2 + GBA", "zfast LCD",
                               "LCD1x", "Simpletex", "AGB-001",
                               "AGS-001", "Sharp Bilinear", "12 HR", "24 HR",
                               "SYNC LAB", "1×", "2×", "3×", "5×", "BUILT-IN",
                               "RA CLOCK LAB", "RETROARCH", "NATIVE",
                               "SLOT.", "GAME BOY", "POCKET", "COLOR",
                               "mGBA", "gpSP", "Gambatte", "SENSOR",
                               "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10",
                               "Shelf", "AUTO",
                               "INTEGER", "ORIGINAL RATIO", "STRETCH",
                               "FCEUmm", "Nestopia", "Snes9x", "bsnes",
                               "Genesis Plus GX", "PicoDrive", "Original",
                               "GBA CLASSIC", "GBA", "GBA SP", "GBA ALT",
                               "NES", "NES SILVER",
                               "SNES", "SNES ALT", "SNES SILVER", "SNES SILVER ALT",
                               "GENESIS CLASSIC", "GENESIS", "MEGA DRIVE",
                               "zfast-crt", "GDV Trinitron", "CRT Geom Deluxe", "crt-pi",
                               "fakelottes", "crt-aperture", "MIX", "GHOSTING",
                               "BOTTOM", "TOP", "BOTH", "WI-FI", "BLUETOOTH", "ALL", "RUNNING",
                               "Dot Matrix", "crt-easymode", "crt-hyllian", "SABR",
                               "Super Eagle", "xBR-lv2",
                               "Pixel Transparency", "Sunlight Shimmer",
                               "Dot Matrix Color",
                               "Bilinear", "FSR", "Anime4K Fast", "Anime4K",
                               "MAX", "crt-royale", "OLED",
                               // 121: a shelf showing General's wallpaper.
                               "GENERAL",
                               // 122-123: the wood that was Default until 2.5.
                               "slot.", "slot. Blur",
                               // 124: the mosaic in a soft glow.
                               "Default Halo",
                               // 125-134 (PERCENT_VALUES): Wallpaper's Blur,
                               // Halo and Tint; 0 % shows OFF (5).
                               "10%", "20%", "30%", "40%", "50%",
                               "60%", "70%", "80%", "90%", "100%",
                               // 135: the Master System and Game Gear's second core.
                               "Gearsystem",
                               // 136, 137: the Neo Geo Pocket's two cores.
                               "Beetle NeoPop", "RACE",
                               // 138, 139: the Lynx's two cores.
                               "Handy", "Beetle Lynx",
                               // 140-148 (OWN_BEZEL_VALUES): slot.'s own 3.0 overlays.
                               "MASTER SYSTEM", "GAME GEAR", "NEO GEO POCKET", "NGP COLOR",
                               "WONDERSWAN", "WONDERSWAN COLOR", "LYNX", "LYNX GOLD",
                               "POKEMON MINI",
                               // 149: Pokemon mini's LCD Filter (Dot Matrix 105, None 17).
                               "Scanlines",
                               // 150-163 (EXTRA_VALUES): the 3.0 systems' own
                               // options; Default (19) leads both palettes.
                               "English", "Japanese",
                               "WonderSwan", "WonderSwan Color", "SwanCrystal",
                               "Old", "Monochrome", "Green", "Red", "Blue", "Sepia",
                               "Analog", "3 Shades", "2 Shades",
                               // 164-168: optional audio coloration; these must stay
                               // before Rotate's 21 terminal values.
                               "RF", "Soft", "MAME", "Nuked", "Analog",
                               // 169-170 (SHELVES_LAYOUT_VALUES): Interface > Shelves.
                               "SCROLL", "GRID",
                               // 171-177 (POKEDAISY_VIEW_VALUES): PokeDaisy's Screen Size,
                               // ZOOM's first step, EXPAND, ORIGINAL, then ZOOM's steps 2 to 5.
                               "ZOOM 1", "EXPAND", "ORIGINAL", "ZOOM 2", "ZOOM 3", "ZOOM 4", "ZOOM 5",
                               // 178-179 (PICO8_CORE_VALUES): PICO-8's two cores.
                               "fake-08", "PICO-8",
                               // 180-183 (NEOGEO_PCE_CORE_VALUES): the Neo Geo's and PC
                               // Engine's cores; 184-187 (NEOGEO_BIOS_VALUES): the Neo
                               // Geo's BIOS (AUTO is 66), a choice whose file is missing.
                               "FinalBurn Neo", "Geolith", "Beetle PCE Fast", "Beetle PCE",
                               "AES", "MVS", "UNIVERSE BIOS", "NO aes.zip",
                               // WATOMSK_3_2_VALUES: Watomsk's Neo Geo,
                               // PC Engine and TurboGrafx-16 overlays.
                               "NEO GEO", "PC ENGINE", "TURBOGRAFX-16",
                               // SPECIFIC_3_2_VALUES: the Neo Geo's Region, the PC
                               // Engine's Pad.
                               "EUROPE", "USA", "JAPAN", "2 BUTTONS", "6 BUTTONS",
                               // CRT_LINE_VALUES: Vignette and Curvature's line,
                               // GDV's -10 .. -1, crt-royale's +1 .. +10 (OFF is 5).
                               "-10", "-9", "-8", "-7", "-6", "-5", "-4", "-3", "-2", "-1",
                               "+1", "+2", "+3", "+4", "+5", "+6", "+7", "+8", "+9", "+10",
                               // PICO8_BEZEL_VALUES: PICO-8's Palette overlay
                               // (Pocket and Color are the Game Boy's names).
                               "PALETTE",
                               // ANDROID_VALUES: On Eject's two, then Home
                               // Screen's other app (slot. is "SLOT."), then
                               // In Recent Apps' two (Siham 2026-12-11), then
                               // Slot Cap Press's NONE (3.5.0-rc1).
                               "KEEP OPEN", "CLOSE GAME", "OTHER APP", "SHOW", "HIDE", "NONE",
                               // PSX_CORE_VALUES: PlayStation 1 core names.
                               "SwanStation", "PCSX ReARMed",
                               // CART_SHADOW_VALUES: Interface > Cart Shadow's levels after OFF.
                               "SOFT", "MEDIUM", "STRONG",
                               // RG Rotate (ROTATE_VALUES on): keep these 21 last.
                               "INSERTED CART", "FULL CART", "LAST FRAME",
                               "DRIFTING SHELF", "LAST PLAYED", "RANDOM CART", "BLACK",
                               "5 S", "10 S", "15 S", "30 S", "1 MIN", "2 MIN", "5 MIN", "NEVER",
                               "NEEDS SWIPE LOCK", "DIGITAL CLOCK", "ANALOG CLOCK",
                               // 18-20: Game Info.
                               "TITLE", "TIME", "ALL"];
/// The first of slot.'s own 3.0 overlays in SETTING_VALUE_NAMES.
const OWN_BEZEL_VALUES: usize = 140;
/// The first of the 3.0 systems' own option values in SETTING_VALUE_NAMES.
const EXTRA_VALUES: usize = 150;
/// NES/WonderSwan filter and Mega Drive FM values (before Rotate values).
const AUDIO_OPTION_VALUES: usize = EXTRA_VALUES + 14;
/// Interface > Shelves' Scroll and Grid in SETTING_VALUE_NAMES.
const SHELVES_LAYOUT_VALUES: usize = AUDIO_OPTION_VALUES + 5;
/// PokeDaisy's views (ZOOM 1, EXPAND, ORIGINAL, ZOOM 2 to 5) in SETTING_VALUE_NAMES.
const POKEDAISY_VIEW_VALUES: usize = SHELVES_LAYOUT_VALUES + 2;
/// PICO-8's cores' names, after PokeDaisy's seven views.
const PICO8_CORE_VALUES: usize = POKEDAISY_VIEW_VALUES + 7;
/// The Neo Geo's and PC Engine's cores, after PICO-8's two.
const NEOGEO_PCE_CORE_VALUES: usize = PICO8_CORE_VALUES + 2;
/// The Neo Geo's BIOS: AES, MVS, Universe BIOS, then "NO aes.zip".
const NEOGEO_BIOS_VALUES: usize = NEOGEO_PCE_CORE_VALUES + 4;
/// Watomsk's Neo Geo, PC Engine and TurboGrafx-16 overlays' names.
const WATOMSK_3_2_VALUES: usize = NEOGEO_BIOS_VALUES + 4;
/// The Neo Geo's Region and the PC Engine's Pad in SETTING_VALUE_NAMES.
const SPECIFIC_3_2_VALUES: usize = WATOMSK_3_2_VALUES + 3;
/// Vignette and Curvature's -10 .. -1, +1 .. +10.
const CRT_LINE_VALUES: usize = SPECIFIC_3_2_VALUES + 5;
/// PICO-8's Palette overlay, after the CRT line's twenty.
const PICO8_BEZEL_VALUES: usize = CRT_LINE_VALUES + 20;
/// Settings > Systems > Android's values, after PICO-8's Palette.
const ANDROID_VALUES: usize = PICO8_BEZEL_VALUES + 1;
/// PlayStation 1's core name, after Android's six values.
const PSX_CORE_VALUES: usize = ANDROID_VALUES + 6;
/// SETTING_VALUE_NAMES' "SLOT.".
const SLOT_VALUE: usize = 46;

fn crt_line_value(code: u8) -> usize {
    match crate::settings::crt_level(code) {
        0 => 5,
        l if l < 0 => CRT_LINE_VALUES + (l + 10) as usize,
        l => CRT_LINE_VALUES + 9 + l as usize,
    }
}

/// A PokeDaisy view's value face.
/// A game's screen settings, read before its screen goes on.
struct ScreenReady {
    mode: VideoMode,
    source: &'static str,
    frame: (u32, u32),
    square: bool,
    view: crate::pokedaisy_view::View,
    intro: bool,
}

fn pokedaisy_view_value(view: crate::pokedaisy_view::View) -> usize {
    use crate::pokedaisy_view::View;
    POKEDAISY_VIEW_VALUES + match view {
        View::Zoom(step) if step >= 2 => 3 + usize::from(step.min(5)) - 2,
        View::Zoom(_) => 0,
        View::Expand => 1,
        View::Original => 2,
    }
}
/// How much further, as a share of its height, a lifted lid's shadow falls.
const LID_DROP: f32 = 0.10;
/// How strong a lifted lid's shadow is next to the cart's own on the shelf.
const LID_SHADOW: f32 = 0.5;
/// Interface > Cart Shadow's SOFT, MEDIUM and STRONG in SETTING_VALUE_NAMES, just
/// before the RG Rotate values.
const CART_SHADOW_VALUES: usize = SETTING_VALUE_NAMES.len() - 21 - 3;
/// The first RG Rotate value in SETTING_VALUE_NAMES.
const ROTATE_VALUES: usize = SETTING_VALUE_NAMES.len() - 21;
/// The themes' names come after SETTING_VALUE_NAMES among the value faces,
/// in slot_ui::themes::all()'s order.
const THEME_VALUES: usize = SETTING_VALUE_NAMES.len();
/// Library's values (2.5): where the slot. folder is, and RomM's sync
/// before RomM is connected.
const LIBRARY_VALUE_NAMES: [&str; 3] = ["INTERNAL STORAGE", "SD CARD", "NEEDS ROMM"];
/// Values' short forms, shown only where the whole one has no room even
/// 10 % smaller (the RG Rotate, Siham 2026-11-19); others scroll.
const SHORT_VALUES: [(&str, &str); 3] = [
    ("ORIGINAL RATIO", "ORIG. RATIO"),
    ("INTERNAL STORAGE", "INTERNAL"),
    ("Genesis Plus GX", "GPGX"),
];
/// Labels too long for their value on a narrow screen (the RG Rotate's
/// square one, Siham 2026-11-19).
fn narrow_label(label: &str) -> &str {
    if out_w() >= 600 { return label; }
    match label {
        "Fast Forward Sound" => "FF Sound",
        "Sync Saves with RomM" => "Sync with RomM",
        "Sync States with RomM" => "Sync States",
        "Wi-Fi & Bluetooth" => "Wi-Fi & BT",
        _ => label,
    }
}
/// The slot. folder's place: 0 none, 1 internal storage, 2 SD card.
static SLOT_FOLDER: AtomicU8 = AtomicU8::new(0);
/// The slot. folder's first copy under way: its percent, -1 none.
static SLOT_FOLDER_COPY: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
/// The slot. folder's copy brought Overlays/ and Shaders/ in: the menus look
/// at the player's own again on the next frame.
static LOOKS_ARRIVED: AtomicBool = AtomicBool::new(false);
/// The task pill (beta39): Android's long tasks, most important first, a
/// line each, "kind<TAB>progress<TAB>words" (progress -1 for none); its
/// revision changes with it.
static TASK_PILL: Mutex<String> = Mutex::new(String::new());
static TASK_PILL_REV: AtomicU64 = AtomicU64::new(0);
/// Android saw a touchscreen among the input devices (beta41): Controls
/// shows Touchscreen only then. True until known.
static HAS_TOUCHSCREEN: AtomicBool = AtomicBool::new(true);
/// Wi-Fi and Bluetooth's width on the status line, from Android.
static STATUS_ICONS_W: AtomicU32 = AtomicU32::new(0);
/// When the GL surface was last made (uptime ms), until its first frame is
/// drawn and timed: after sleep, how long the screen stays black (beta43).
static FIRST_FRAME_SINCE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// The last frame drawn (uptime ms): a frame after a long gap (sleep, the
/// screen off) is written down with its gap.
static LAST_FRAME_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
const TASK_PROBLEM: u8 = 0;
const TASK_COPY: u8 = 1;
const TASK_DOWNLOADS: u8 = 3;
const TASK_SCAN: u8 = 5;
const TASK_DONE: u8 = 7;
/// Sync Saves with RomM: 0 RomM not connected, 1 off, 2 on.
static ROMM_SYNC: AtomicU8 = AtomicU8::new(0);
/// Sync States with RomM (3.0): as ROMM_SYNC, and 3 off and idle (Sync
/// Saves with RomM is off: a state holds its save).
pub(crate) static ROMM_STATES: AtomicU8 = AtomicU8::new(0);
/// The ROM folder's SD card isn't in this handheld.
static ROMS_MISSING: AtomicBool = AtomicBool::new(false);
/// Carts whose SD card is out: grey, as a handheld switched off, opaque
/// (Siham 2026-11-18). Lighter than beta38's (Siham 2026-11-19, beta39):
/// "D" over a light ground, "C" over a dark one, which look alike there.
const MISSING_INK_LIGHT: slot_gfx::InkMap = slot_gfx::InkMap { paper: [0.36, 0.36, 0.37], ink: [0.80, 0.80, 0.82] };
const MISSING_INK_DARK: slot_gfx::InkMap = slot_gfx::InkMap { paper: [0.22, 0.22, 0.23], ink: [0.68, 0.68, 0.70] };
const MISSING_FADE_S: f32 = 0.3;
/// Settings > Interface > RG Rotate: its rows and their keys (85, Sleep
/// When Closed, is Android's "Lock the screen" right, not a setting).
/// Game Info (84) right under Playing, which it shows on; Animations are
/// always on (Siham 2026-11-15).
const ROTATE_ROWS: [usize; 6] = [140, 145, 141, 142, 143, 144];
const ROTATE_KEYS: [usize; 6] = [80, 84, 81, 82, 83, 85];
/// A game runs with nothing over it (Android keeps the screen on).
pub(crate) static GAME_UNPAUSED: AtomicBool = AtomicBool::new(false);
/// Sleep When Closed (RG Rotate): 0 off, 1 on (slot. holds Android's "Lock
/// the screen" right), 2 on but the Rotate has no lock screen to sleep under.
pub(crate) static ROTATE_SLEEP_STATE: AtomicU8 = AtomicU8::new(0);
/// RG Rotate's dim and sleep delays in s, packed dim << 16 | sleep, bit 30
/// the black cover with no game, bit 31 animations on.
pub(crate) static ROTATE_DELAYS: AtomicU32 = AtomicU32::new(15 << 16 | 60 | 1 << 31);

/// An Anbernic RG Rotate (ro.product.model "RG Rotate", Siham's, 2026-11-14).
fn rg_rotate() -> bool {
    DEVICE_NAME.lock().unwrap_or_else(|e| e.into_inner()).1.contains("RG Rotate")
}

/// A handheld with a slot. button of its own over Android games, its slot
/// cap: the KONKR Pocket Advance's MODE, the RG Rotate's and the Retroid
/// Pocket Classic's centre button (3.5.0-rc1). Settings > Systems > Android
/// shows Slot Cap Press and Slot Cap Hold there, On Eject elsewhere.
pub(crate) fn slot_cap_device() -> bool {
    is_konkr() || slot_cap_centre()
}

/// A slot cap that is a centre button sending Back (the RG Rotate's, the
/// Retroid Pocket Classic's): Slot Cap Press is KEEP OPEN there by default.
pub(crate) fn slot_cap_centre() -> bool {
    rg_rotate() || DEVICE_NAME.lock().unwrap_or_else(|e| e.into_inner()).1
        .to_ascii_lowercase().contains("retroid pocket classic")
}

/// A near-square panel (the RG Rotate, the Retroid Pocket Classic): no room
/// on the console bar for the clock, battery or icons, so they stay on top
/// and Status Bar doesn't offer the bar (Siham 2026-11-14), only TOP or OFF
/// (3.3.0-rc2). 4:3 still does.
fn near_square_panel() -> bool {
    let packed = PANEL_SIZE.load(Ordering::Acquire);
    let (w, h) = ((packed >> 32) as u32, packed as u32);
    if w == 0 || h == 0 { return false; }
    (w.max(h) as f32 / w.min(h) as f32) < 1.25
}

/// The RG Rotate's close and open animations, in s.
const LID_ANIMATION_S: f32 = 0.45;

/// A draw scaled `k` times about (`cx`, `cy`), moved down `dy`, faded.
/// The closed Rotate's clocks, in canvas units (480 high). Faces are drawn
/// LID_CLOCK_FINE times finer than the status bar's, so they stay sharp.
const LID_CLOCK_FINE: u32 = 8;
/// A console slot bar's middle (slot_ui::refit_band keeps 160 px either side
/// of the centre), where its opening and housing sit.
const HOME_SLOT_BAY_W: f32 = 320.0;
/// Inserted Cart: the time's middle and size, above the seated cart.
const LID_INSERTED_CLOCK_Y: f32 = 175.0;
const LID_INSERTED_CLOCK_SCALE: f32 = 4.0;
/// Digital Clock: the time's middle and size.
const LID_DIGITAL_CLOCK_Y: f32 = 190.0;
const LID_DIGITAL_CLOCK_SCALE: f32 = 5.0;
/// Analog Clock: the dial's size and top.
const LID_DIAL_SIZE: f32 = 290.0;
const LID_DIAL_TOP: f32 = 52.0;
const LID_DATE_SCALE: f32 = 1.5;
const LID_BATTERY_SCALE: f32 = 1.4;

fn lid_place(draw: Draw, cx: f32, cy: f32, k: f32, dy: f32, fade: f32) -> Draw {
    let place = |x: f32, y: f32, w: f32, h: f32| (cx + (x - cx) * k, cy + (y - cy) * k + dy, w * k, h * k);
    match draw {
        Draw::Rect { x, y, w, h, colour } => {
            let (x, y, w, h) = place(x, y, w, h);
            Draw::Rect { x, y, w, h, colour: [colour[0], colour[1], colour[2], colour[3] * fade] }
        }
        Draw::Tex { x, y, w, h, tex, alpha } => {
            let (x, y, w, h) = place(x, y, w, h);
            Draw::Tex { x, y, w, h, tex, alpha: alpha * fade }
        }
        Draw::Turned { x, y, w, h, tex, alpha, turn } => {
            let (x, y, w, h) = place(x, y, w, h);
            Draw::Turned { x, y, w, h, tex, alpha: alpha * fade, turn }
        }
        other => other,
    }
}

fn interface_rows() -> (&'static [usize], &'static [usize]) {
    (&INTERFACE_ROWS, &INTERFACE_KEYS)
}

/// Whether the Neo Geo BIOS `name` (aes.zip, neogeo.zip) is among the BIOS
/// files Android staged from the ROM and BIOS folders.
fn neogeo_bios_present(name: &str) -> bool {
    PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .is_some_and(|(root, _)| root.join("BIOS").join(name).is_file())
}

/// An AES BIOS for the Neo Geo: aes.zip, or neogeo.zip holding the AES's
/// own (FinalBurn Neo's does), read once per change of the file.
fn neogeo_aes_present(japan: bool) -> bool {
    static SEEN: std::sync::Mutex<Option<(std::time::SystemTime, u64, bool, bool)>> = std::sync::Mutex::new(None);
    if neogeo_bios_present("aes.zip") { return true; }
    let Some(zip) = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .map(|(root, _)| root.join("BIOS").join("neogeo.zip")) else { return false };
    let Ok(meta) = std::fs::metadata(&zip) else { return false };
    let stamp = (meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, len, jp, has)) = *seen {
        if (at, len, jp) == (stamp.0, stamp.1, japan) { return has; }
    }
    let has = std::fs::read(&zip).is_ok_and(|bytes| crate::game::holds_aes_bios(&bytes, japan));
    *seen = Some((stamp.0, stamp.1, japan, has));
    has
}

/// The value face (an index in SETTING_VALUE_NAMES) a Settings key shows,
/// None for an action-only row. Every key a menu lists must have one: the
/// test every_settings_row_shows_its_value checks all menus on all screens.
fn setting_face(key: usize, settings: &Settings, scoped: &Settings,
                profile: &EmulationProfile, cart: Platform, video: VideoMode,
                cores: &[Core]) -> Option<usize> {
    use crate::settings::Shader;
    let shader = |shader| match shader {
        Shader::Off => 5, Shader::Lcd3x => 6, Shader::Grid => 7,
        Shader::Dot => 8, Shader::Simpletex => 9,
         Shader::LcdGridV2 => 27, Shader::LcdGridV2Gba => 28,
         Shader::ZfastLcd => 29, Shader::Lcd1x => 30,
         Shader::SimpletexGba => 31, Shader::Agb001 => 32,
         Shader::Ags001 => 33, Shader::SharpBilinear => 34,
         Shader::ZfastCrt => 90, Shader::CrtGdvTrinitron => 91,
         Shader::CrtGeomDeluxe => 92, Shader::CrtPi => 93,
         Shader::Fakelottes => 94, Shader::CrtAperture => 95,
         Shader::DotMatrix => 105, Shader::CrtEasymode => 106,
         Shader::CrtHyllian => 107, Shader::Sabr => 108,
         Shader::SuperEagle => 109, Shader::XbrLv2 => 110,
         Shader::DotMatrixColor => 113, Shader::CrtRoyale => 119,
    };
    Some(match key {
        0 => shader(scoped.shader_gba),
        1 => shader(scoped.shader_gb),
        2 => if scoped.look_shader(cart).includes_gba_color() {42}
             else if scoped.colour_for(cart) {4}else{5},
        3 => if scoped.gb_palettes { 4 } else { 5 },
        4 => match scoped.ff_speed { 0 => 5, 2 => 0, 3 => 1, 4 => 2,
            crate::settings::FF_MAX => 118, _ => 3 },
        5 => if scoped.ff_sound { 4 } else { 5 },
        6 => if !scoped.rewind { 5 } else {
            match scoped.rewind_speed { 1 => 38, 2 => 39, 3 => 40, _ => 41 }
        },
        7 => if scoped.turbo { 15 } else { 16 },
        8 => if !scoped.rumble { 5 } else {
            match scoped.rumble_level.clamp(1,4) { 1 => 23, 2 => 24, 3 => 25, _ => 118 }
        },
        9 => if scoped.eject_save { 4 } else { 5 },
        10 => if profile.show_fps { 4 } else { 5 },
        11 => if profile.responsive_loop { 11 } else { 45 },
        12 => match profile.run_ahead_frames { 1 => 12, 2 => 13, _ => 5 },
        13 => match (settings.show_wifi, settings.show_bluetooth) {
            (true, true) => 100, (true, false) => 101, (false, true) => 102, (false, false) => 5,
        },
        14 => if settings.show_bluetooth { 4 } else { 5 },
        15 => match (settings.show_integrations, settings.apps_running_only) {
            (false, _) => 5, (true, false) => 103, (true, true) => 104,
        },
        32 if settings.clock_hidden => OFF_VALUE,
        32 => if settings.clock_on_top || near_square_panel() { 99 } else { 98 },
        33 if settings.icons_hidden => OFF_VALUE,
        33 => if settings.icons_on_bottom && !near_square_panel() { 98 } else { 99 },
        16 => match &settings.wallpaper {
            crate::settings::WallpaperPick::None => 17,
            crate::settings::WallpaperPick::Random => 18,
            crate::settings::WallpaperPick::Shelf => 65,
            crate::settings::WallpaperPick::Default => 19,
            crate::settings::WallpaperPick::Blur => 20,
            crate::settings::WallpaperPick::Halo => HALO_WALLPAPER_VALUE,
            crate::settings::WallpaperPick::Slot => SLOT_WALLPAPER_VALUE,
            crate::settings::WallpaperPick::SlotBlur => SLOT_BLUR_WALLPAPER_VALUE,
            crate::settings::WallpaperPick::File(_) => 26,
        },
        17 => match settings.wallpaper_tint {
            crate::settings::WallpaperTint::Off => 5,
            crate::settings::WallpaperTint::Low => 23,
            crate::settings::WallpaperTint::Medium => 24,
            crate::settings::WallpaperTint::High => 25,
        },
        18 => THEME_VALUES + slot_ui::themes::all().iter()
            .position(|theme| theme.id == settings.appearance.id()).unwrap_or(0),
        19 => if settings.show_recents {4}else{5},
        20 => if settings.show_titles {4}else{5},
        CART_SHADOW_KEY if settings.cart_shadow == 0 => OFF_VALUE,
        CART_SHADOW_KEY => CART_SHADOW_VALUES + usize::from(settings.cart_shadow) - 1,
        SHELVES_LAYOUT_KEY if settings.shelves_off => OFF_VALUE,
        SHELVES_LAYOUT_KEY => SHELVES_LAYOUT_VALUES + usize::from(settings.shelves_grid),
        TEST_SHELF_KEY => if settings.test_shelf {4}else{5},
        21 => shader(scoped.shader_gbc),
        47 => shader(scoped.shader_nes),
        48 => shader(scoped.shader_snes),
        49 => shader(scoped.shader_md),
        crate::settings::SHADER_SMS_KEY => shader(scoped.shader_sms),
        crate::settings::SHADER_NGP_KEY => shader(scoped.shader_ngp),
        crate::settings::SHADER_WS_KEY => shader(scoped.shader_ws),
        crate::settings::SHADER_LYNX_KEY => shader(scoped.shader_lynx),
        crate::settings::SHADER_POKEMINI_KEY => shader(scoped.shader_pokemini),
        crate::settings::SHADER_PICO8_KEY => shader(scoped.shader_pico8),
        crate::settings::SHADER_GG_KEY => shader(scoped.shader_gg),
        crate::settings::SHADER_NEOGEO_KEY => shader(scoped.shader_neogeo),
        crate::settings::SHADER_PCE_KEY => shader(scoped.shader_pce),
        crate::settings::SHADER_PSX_KEY => shader(scoped.shader_psx),
        // Auto, AES, MVS, Universe BIOS; AES without aes.zip says so (the
        // game then starts on the MVS BIOS).
        crate::settings::NEOGEO_BIOS_KEY => match scoped.neogeo_bios.min(3) {
            0 => 66,
            1 if !neogeo_aes_present(scoped.neogeo_region == 2) => NEOGEO_BIOS_VALUES + 3,
            n => NEOGEO_BIOS_VALUES + usize::from(n) - 1,
        },
        22 => if scoped.look_shader(Platform::Gba).includes_gba_color() { 42 }
            else if scoped.colour_correction_gba {4}else{5},
        23 => if scoped.colour_correction_gbc {4}else{5},
        24 => if scoped.colour_correction_gb {4}else{5},
        25 => bezel_value(scoped.bezel_for(Platform::Gba)),
        44 => bezel_value(scoped.bezel_nes),
        45 => bezel_value(scoped.bezel_snes),
        46 => bezel_value(scoped.bezel_md),
        crate::settings::BEZEL_SMS_KEY..=crate::settings::BEZEL_POKEMINI_KEY
        | crate::settings::BEZEL_NEOGEO_KEY | crate::settings::BEZEL_PCE_KEY
        | crate::settings::BEZEL_PICO8_KEY | crate::settings::BEZEL_PSX_KEY =>
            bezel_value(scoped.bezel_for(Settings::bezel_platform(key)?)),
        crate::settings::NEOGEO_REGION_KEY => SPECIFIC_3_2_VALUES + usize::from(scoped.neogeo_region.min(2)),
        crate::settings::PCE_PAD_KEY => SPECIFIC_3_2_VALUES + 3 + usize::from(scoped.pce_six_buttons),
        crate::settings::ANDROID_AUTO_KEY => if settings.android_auto {4} else {5},
        crate::settings::ANDROID_ALL_APPS_KEY => if settings.android_all_apps {4} else {5},
        crate::settings::ANDROID_EJECT_KEY => ANDROID_VALUES + usize::from(settings.android_close_on_eject),
        crate::settings::ANDROID_RECENTS_KEY => ANDROID_VALUES + 3 + usize::from(settings.android_hide_recents),
        crate::settings::ANDROID_PRESS_KEY => match settings.android_press(slot_cap_centre()) {
            crate::settings::PRESS_KEEP_OPEN => ANDROID_VALUES,
            crate::settings::PRESS_CLOSE_GAME if android_games_closable() => ANDROID_VALUES + 1,
            crate::settings::PRESS_CLOSE_GAME => ANDROID_VALUES,
            _ => ANDROID_VALUES + 5,
        },
        crate::settings::ANDROID_MODE_KEY =>
            if ANDROID_STATUS.load(Ordering::Acquire) & 1 != 0 {4} else {5},
        crate::settings::ANDROID_HOME_KEY =>
            if ANDROID_STATUS.load(Ordering::Acquire) & 2 != 0 {SLOT_VALUE} else {ANDROID_VALUES + 2},
        crate::settings::VIGNETTE_NES_KEY..=crate::settings::CURVATURE_PCE_KEY
        | crate::settings::VIGNETTE_PSX_KEY | crate::settings::CURVATURE_PSX_KEY => {
            let (platform, curve) = Settings::crt_platform(key)?;
            crt_line_value(scoped.crt_look(platform, curve))
        }
        crate::settings::POKEMINI_FILTER_KEY => match scoped.pokemini_lcd_filter {
            1 => 149, 2 => 17, _ => 105,
        },
        // The 3.0 systems' own options: the limit is ON as on the console.
        crate::settings::SPRITE_LIMIT_SMS_KEY => if scoped.no_sprite_limit_sms {5}else{4},
        crate::settings::SPRITE_LIMIT_GG_KEY => if scoped.no_sprite_limit_gg {5}else{4},
        crate::settings::NGP_LANGUAGE_KEY => EXTRA_VALUES + usize::from(scoped.ngp_language.min(1)),
        crate::settings::WS_PALETTE_KEY => match scoped.ws_palette.min(3) {
            0 => 19, n => EXTRA_VALUES + 1 + usize::from(n) },
        crate::settings::POKEMINI_PALETTE_KEY => match scoped.pokemini_palette.min(6) {
            0 => 19, n => EXTRA_VALUES + 4 + usize::from(n) },
        crate::settings::POKEMINI_LCD_MODE_KEY =>
            EXTRA_VALUES + 11 + usize::from(scoped.pokemini_lcd_mode.min(2)),
        crate::settings::LEFT_BAR_SMS_KEY => if scoped.hide_left_bar_sms {4}else{5},
        crate::settings::LEFT_BAR_NES_KEY => if scoped.hide_left_bar_nes {4}else{5},
        // FM sound on its own for the games that have it, as the Japanese console.
        crate::settings::FM_SMS_KEY => if scoped.fm_off_sms {5}else{66},
        crate::settings::WS_LANGUAGE_KEY => EXTRA_VALUES + usize::from(scoped.ws_language.min(1)),
        crate::settings::POKEMINI_SHAKE_KEY => if scoped.pokemini_no_shake {5}else{4},
        crate::settings::NES_AUDIO_FILTER_KEY => if !scoped.nes_audio_filter { 5 }
            else if cores[Platform::Nes as usize] == Core::Nestopia { AUDIO_OPTION_VALUES + 4 }
            else { AUDIO_OPTION_VALUES },
        crate::settings::MD_FM_SOUND_KEY =>
            AUDIO_OPTION_VALUES + 2 + usize::from(scoped.md_fm_nuked),
        crate::settings::WS_AUDIO_FILTER_KEY => if scoped.ws_audio_filter {
            AUDIO_OPTION_VALUES + 1
        } else { 5 },
        SCREEN_SIZE_KEY => SCREEN_SIZE_VALUE + match video {
            VideoMode::Actual => 0, VideoMode::Aspect => 1, VideoMode::Stretch => 2,
        },
        26 => bezel_value(scoped.bezel_gbc),
        27 => bezel_value(scoped.bezel_gb),
        28 => if settings.time_format==crate::settings::TimeFormat::TwelveHour
            {35}else{36},
        29..=31 | 41..=43 | crate::settings::CORE_SMS_KEY | crate::settings::CORE_GG_KEY
        | crate::settings::CORE_NGP_KEY | crate::settings::CORE_LYNX_KEY
        | crate::settings::CORE_PICO8_KEY | crate::settings::CORE_PCE_KEY
        | crate::settings::CORE_PSX_KEY =>
            core_value(Engine::core_key_platform(key)
            .map_or(Core::Mgba, |platform| cores[platform as usize])),
        // Frame Blending, LCD Effect and Dither Blending: the game's own in
        // game, the system's default in Settings > Systems.
        60..=65 | crate::settings::BLENDING_SMS_KEY | crate::settings::BLENDING_GG_KEY
        | crate::settings::BLENDING_NGP_KEY | crate::settings::BLENDING_WS_KEY
        | crate::settings::BLENDING_LYNX_KEY | crate::settings::BLENDING_POKEMINI_KEY
        | crate::settings::BLENDING_PICO8_KEY | crate::settings::BLENDING_NEOGEO_KEY
        | crate::settings::BLENDING_PCE_KEY | crate::settings::BLENDING_PSX_KEY => {
            match scoped.blending_for(Settings::blending_platform(key)?) {
                crate::settings::Blending::Off => 5,
                crate::settings::Blending::Mix => 96,
                crate::settings::Blending::Ghosting => 97,
            }
        }
        k if Settings::lcd_effect_platform(k).is_some() => {
            match scoped.lcd_effect_for(Settings::lcd_effect_platform(k)?) {
                crate::settings::LcdEffect::Off => 5,
                crate::settings::LcdEffect::Transparency => 111,
                crate::settings::LcdEffect::Sunlight => 112,
            }
        }
        69 => if scoped.dither_blend_md { 4 } else { 5 },
        80 => ROTATE_VALUES + usize::from(settings.rotate_game_cover.min(2)),
        81 => match settings.rotate_shelf_cover {
            4 => ROTATE_VALUES + 16, 5 => ROTATE_VALUES + 17,
            n => ROTATE_VALUES + 3 + usize::from(n.min(3)) },
        82 => ROTATE_VALUES + 7 + usize::from(settings.rotate_dim.min(3)),
        83 => match settings.rotate_delays().1 { 30 => ROTATE_VALUES + 10, 60 => ROTATE_VALUES + 11,
            120 => ROTATE_VALUES + 12, 300 => ROTATE_VALUES + 13, _ => ROTATE_VALUES + 14 },
        // Game Info: Off, Title, Time, All.
        84 => match settings.rotate_game_info { 0 => 5, n => ROTATE_VALUES + 17 + usize::from(n.min(3)) },
        85 => match ROTATE_SLEEP_STATE.load(Ordering::Acquire) {
            1 => 4, 2 => ROTATE_VALUES + 15, _ => 5 },
        70 => match scoped.upscaler_gbav {
            crate::settings::Upscaler::Off => 5,
            crate::settings::Upscaler::Bilinear => 114,
            crate::settings::Upscaler::Fsr => 115,
            crate::settings::Upscaler::Anime4kFast => 116,
            crate::settings::Upscaler::Anime4k => 117,
        },
        _ => return None,
    })
}

/// The library's carts by system shelf, and the GBA Video carts (their own
/// shelf, behind the GBA's, as slot. original 1.15), each with its
/// app-private label path.
/// A library made ready on a worker (Engine::prepare_library): the shelf
/// takes it in a frame.
pub(super) struct PreparedLibrary {
    organization: crate::organizer::Data,
    systems: Vec<Vec<slot_store::Cart>>,
    video: Vec<slot_store::Cart>,
    /// Each game's portable name, only when some game is hidden.
    keys: std::collections::BTreeMap<String, String>,
    given: bool,
    has_games: bool,
}

fn library_carts(library: Option<&[RomEntry]>, root: Option<&std::path::Path>,
    organization: &crate::organizer::Data)
    -> (Vec<Vec<slot_store::Cart>>, Vec<slot_store::Cart>)
{
    let mut grouped = library.map(|entries| {
        if let Some(root) = root {
            carts_by_platform(&crate::library::load_shell_profiles(root, entries))
        } else { carts_by_platform(entries) }
    }).unwrap_or_else(|| std::array::from_fn(|_| Vec::new()));
    let (video, gba): (Vec<slot_store::Cart>, Vec<slot_store::Cart>) =
        std::mem::take(&mut grouped[Platform::Gba as usize]).into_iter()
            .partition(carousel_delete::is_gba_video);
    grouped[Platform::Gba as usize] = gba;
    let mut systems: Vec<Vec<slot_store::Cart>> = grouped.into_iter().collect();
    systems.push(video);
    if let Some(root) = root {
        // Labels by each game's portable name (2.5); a 2.4 label, named by
        // the Android address, is carried over. One listing of the folder
        // rather than a check per cart (thousands at startup).
        let keys = crate::library::game_keys(library.unwrap_or_default());
        let labels = root.join("Labels");
        let present: std::collections::HashSet<std::ffi::OsString> = std::fs::read_dir(&labels)
            .map(|dir| dir.flatten().map(|f| f.file_name()).collect()).unwrap_or_default();
        for cart in systems.iter_mut().flatten() {
            let uri = cart.rom.to_string_lossy().into_owned();
            let name = keys.get(&uri).map(String::as_str).unwrap_or(&uri);
            let filename = format!("{}.png", core_selection::key_of_name(name));
            let legacy = format!("{}.png", core_selection::legacy_key(&uri));
            if !present.contains(std::ffi::OsStr::new(&filename))
                && present.contains(std::ffi::OsStr::new(&legacy)) {
                core_selection::carry(&labels.join(&legacy), &labels.join(&filename));
            }
            // Only app-private labels are used; never rewrite ROMs.
            cart.label = Some(labels.join(filename));
        }
        // A Master System or Game Gear cart whose game has kept a battery
        // save shows its battery, as the known ones do (Siham 2026-11-22).
        let saved: std::collections::HashSet<std::ffi::OsString> = ["Genesis Plus GX", "Gearsystem"]
            .iter().flat_map(|core| std::fs::read_dir(root.join("Saves").join(core)).into_iter().flatten())
            .flatten().map(|f| f.file_name()).collect();
        for platform in [Platform::Sms, Platform::Gg] {
            for cart in systems[platform as usize].iter_mut().filter(|cart| !cart.battery) {
                cart.battery = saved.contains(std::ffi::OsStr::new(&format!("{}.srm", cart.stem)));
            }
        }
        // Splore, first on the PICO-8 shelf while PICO-8 is in the BIOS folder.
        if let Some(splore) = library.and_then(|_| crate::pico8::splore_cart(root)) {
            systems[Platform::Pico8 as usize].insert(0, splore);
        }
    }
    if !organization.hidden_games.is_empty() || !organization.hidden_systems.is_empty() {
        let keys = crate::library::game_keys(library.unwrap_or_default());
        // Editing: hidden games stay (as ghosts), hidden systems still go.
        let ghosts = SHOW_HIDDEN.load(Ordering::Acquire);
        let systems_too = SHOW_HIDDEN_SYSTEMS.load(Ordering::Acquire);
        for carts in &mut systems {
            carts.retain(|cart| {
                if organization.hidden_systems.contains(&cart.platform.dir_name().to_ascii_lowercase()) {
                    systems_too
                } else { ghosts || !organization.hidden(cart, &keys) }
            });
        }
    }
    let video = systems.pop().unwrap_or_default();
    (systems, video)
}

/// Simpletex's paper (slot.'s own, restored in 2.1.2) and Dot Matrix's
/// background grain (LuigiRa's dmg-bg, GPL-3), both greyscale PNGs.
const PAPER_PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/shaders/paper.png"));
const DOT_MATRIX_PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/shaders/dmg-bg.png"));

/// A square greyscale PNG as RGBA pixels for the GPU.
fn shader_texture(png: &[u8]) -> Option<(u32, Vec<u8>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.width != info.height || info.bit_depth != png::BitDepth::Eight { return None; }
    let channels = info.color_type.samples();
    let pixels = (info.width * info.height) as usize;
    let rgba = buf[..pixels * channels].chunks_exact(channels).flat_map(|p| match channels {
        1 | 2 => [p[0], p[0], p[0], 255],
        _ => [p[0], p[1], p[2], 255],
    }).collect();
    Some((info.width, rgba))
}

/// Dot Matrix colours for the game's palette: its lightest shade behind,
/// its dark shade for the dots. Without a palette the cores colour the
/// game, and the dots take the classic DMG preset's green.
fn dot_matrix_colours(view: &Settings) -> [u32; 4] {
    if view.gb_palettes {
        let palette = slot_store::GbPalette::all().nth(view.gb_palette as usize)
            .unwrap_or(slot_store::GbPalette::DEFAULT);
        let [light, dots, dark] = palette.dot_matrix();
        [light, dots, light, dark]
    } else {
        [0xD9C425, 0x1D6A6B, 0xFFFFFF, 0x000000]
    }
}

/// A core's name among the setting values.
fn core_value(core: Core) -> usize {
    match core {
        Core::Mgba => 50, Core::Gpsp => 51, Core::Gambatte => 52,
        Core::Gearsystem => 135, Core::Neopop => 136, Core::Race => 137,
        Core::Handy => 138, Core::BeetleLynx => 139,
        Core::Fake08 => PICO8_CORE_VALUES, Core::Pico8 => PICO8_CORE_VALUES + 1,
        Core::FbNeo => NEOGEO_PCE_CORE_VALUES, Core::Geolith => NEOGEO_PCE_CORE_VALUES + 1,
        Core::BeetlePceFast => NEOGEO_PCE_CORE_VALUES + 2, Core::BeetlePce => NEOGEO_PCE_CORE_VALUES + 3,
        Core::SwanStation => PSX_CORE_VALUES,
        Core::PcsxRearmed => PSX_CORE_VALUES + 1,
        other => 70 + other.index() - Core::Fceumm.index(),
    }
}

/// Pause Emulation's Sun row, drawn with the sun values, not a Settings key.
const SUN_KEY: usize = 100;
/// Pause Emulation's Sensitivity row (tilt and gyro games), drawn with the
/// number values 1 to 10.
const MOTION_KEY: usize = 102;
/// Pause Screen's Intro row (PokeDaisy in EXPAND or ZOOM): the start-up
/// screens in ORIGINAL or EXPAND, kept per game.
const POKEDAISY_INTRO_KEY: usize = 161;
/// The longest a core picker waits for a clear cart's lid before opening.
const PICKER_LID_WAIT_MS: u64 = 600;
/// Interface > Wallpaper > Shelf's value: GENERAL or a shelf name.
const SHELF_PICK_KEY: usize = 101;
/// "GENERAL" among the setting values: a shelf showing General's wallpaper.
const GENERAL_VALUE: usize = 121;
/// About's X: MainActivity saves slot.'s logs where the player picks (#107).
const EXPORT_LOGS_ACTION: i32 = 80;
/// Wallpaper slot. and slot. Blur's value faces.
const SLOT_WALLPAPER_VALUE: usize = 122;
const SLOT_BLUR_WALLPAPER_VALUE: usize = 123;
const HALO_WALLPAPER_VALUE: usize = 124;
/// Interface > Wallpaper > Wallpaper's value: the edited shelf's own
/// wallpaper (GENERAL when it shows General's), or General's.
const WALLPAPER_PICK_KEY: usize = 103;

/// Hand a motion game's sensitivity to the sensors; every other game
/// reads them as they are.
fn apply_motion(game: Option<&GameSession>, level: u8) {
    let motion = game.is_some_and(GameSession::motion);
    slot_retro::sensors::set_sensitivity(
        if motion { crate::emulation::motion_factor(level) } else { 1.0 });
}

fn light_sensor() -> bool {
    slot_retro::sensors::available() & slot_retro::sensors::ILLUMINANCE != 0
}

/// GB/GBC Bezel row value: OFF, SLOT., or a Watomsk overlay's name.
fn bezel_value(bezel: crate::settings::Bezel) -> usize {
    use crate::settings::Bezel::*;
    match bezel {
        None => 5,
        Default => 46,
        Gb => 47,
        Pocket => 48,
        Color => 49,
        // Watomsk's other designs: setting_values from 77, in this order.
        GbaClassic => 77, Gba => 78, GbaSp => 79, GbaAlt => 80,
        Nes => 81, NesGrayLogo => 82,
        Snes => 83, SnesAlt => 84, SnesGrayLogo => 85, SnesGrayLogoAlt => 86,
        GenesisClassic => 87, Genesis => 88, MegaDrive => 89,
        // slot.'s own 3.0 overlays: OWN_BEZEL_VALUES on, AUTO is 66.
        NgpAuto | WsAuto => 66,
        MasterSystem => 46, GameGear => OWN_BEZEL_VALUES + 1,
        Ngp => OWN_BEZEL_VALUES + 2, NgpColor => OWN_BEZEL_VALUES + 3,
        Ws => OWN_BEZEL_VALUES + 4, WsColor => OWN_BEZEL_VALUES + 5,
        Lynx => OWN_BEZEL_VALUES + 6, LynxGold => OWN_BEZEL_VALUES + 7,
        PokemonMini => OWN_BEZEL_VALUES + 8,
        // 3.2: Watomsk's Master System takes the name, slot.'s own is SLOT.
        WatomskMasterSystem => OWN_BEZEL_VALUES,
        PceAuto => 66,
        NeoGeo => WATOMSK_3_2_VALUES, PcEngine => WATOMSK_3_2_VALUES + 1,
        TurboGrafx => WATOMSK_3_2_VALUES + 2,
        // PICO-8's: POCKET, COLOR, PALETTE.
        Pico8Pocket => 48, Pico8Colour => 49, Pico8Palette => PICO8_BEZEL_VALUES,
    }
}

/// Gameplay page labels and the Settings keys they change, in row order.
/// Settings: General, Systems, Controls, Gameplay, Emulation, Status Bar.
// Interface, Systems, Gameplay, Emulation, Controls, then Handheld on a
// console with a page of its own (the RG Rotate). Status Bar is under
// Interface (Siham 2026-11-14).
const SETTINGS_ROWS: [usize; 6] = [81, 117, 33, 49, 125, 146];
fn settings_rows() -> &'static [usize] {
    if rg_rotate() { &SETTINGS_ROWS } else { &SETTINGS_ROWS[..5] }
}

/// Settings > Interface: Theme, Wallpaper (its page), Recents, Game Titles,
/// Shelves (Scroll, Grid or Off), Status Bar (its page).
/// 3.0 Test Shelf (156) left it in 3.0.0-lynxmini1: no test cart is left.
/// Cart Shadow (189) left it in 3.3.0: always SOFT (Siham 2026-12-06).
const INTERFACE_PAGE_ROWS: [usize; 6] = [85, 83, 86, 87, 177, 58];
const INTERFACE_PAGE_KEYS: [usize; 6] = [18, usize::MAX, 19, 20, SHELVES_LAYOUT_KEY, usize::MAX];
/// Interface > Cart Shadow's value.
const CART_SHADOW_KEY: usize = 177;
/// Interface > Shelves' value.
/// (161 is PokeDaisy's Intro, 162 the Neo Geo BIOS, settings::NEOGEO_BIOS_KEY.)
const SHELVES_LAYOUT_KEY: usize = 160;
/// Interface > 3.0 Test Shelf's value (3.0.0-cartes1).
const TEST_SHELF_KEY: usize = 107;
const INTERFACE_WALLPAPER_ROW: usize = 1;
const INTERFACE_STATUS_ROW: usize = 5;
/// Settings > Interface > Wallpaper (Engine::wallpaper_rows): Shelf
/// (General or a shelf), its Wallpaper, Blur, then Halo with Default or
/// Tint (idle but for an image), Import, Delete.
const BLUR_ROW: usize = 153;
const HALO_ROW: usize = 154;
const DARKEN_ROW: usize = 155;
const BLUR_KEY: usize = 104;
const HALO_KEY: usize = 105;
const DARKEN_KEY: usize = 106;
/// "10%" among the setting values; 20 % to 100 % follow.
const PERCENT_VALUES: usize = 125;
/// A look's value face: OFF at 0 %, then 10 % to 100 %.
fn percent_value(percent: u8) -> usize {
    match percent.min(100) / 10 { 0 => 5, tens => PERCENT_VALUES + usize::from(tens) - 1 }
}

/// Library: ROM folder, RomM, BIOS, Save and State folders, Share Saves,
/// Refresh. Seven rows: the page scrolls, six shown (Siham 2026-11-09).
/// Library, six rows (Siham 2026-11-16, slot. 2.5): slot. Folder, ROM,
/// BIOS, Saves & States, RomM Server, Refresh Library.
/// Collections & Visibility went (beta17): hidden games and systems show
/// in edit mode, collections are made and set from Shelves.
const LIBRARY_ROWS: [usize; 6] = [149, 6, 24, 150, 135, 9];
const LIBRARY_SLOT_ROW: usize = 0;
/// Library's slot. Folder row once showed its place and copy (beta16.1: no).
const SHOW_FOLDER_ON_LIBRARY: bool = false;
const LIBRARY_SAVES_ROW: usize = 3;
const LIBRARY_ROMM_ROW: usize = 4;
/// Library > Saves & States: Save Folder, Save State Folder, Share Core
/// Saves, Sync Saves with RomM.
const SAVES_ROWS: [usize; 5] = [7, 8, 79, 152, 174];
const SAVES_SHARE_ROW: usize = 2;
const SAVES_ROMM_ROW: usize = 3;
const SAVES_STATES_ROW: usize = 4;

/// X/Y Buttons (38, key 7) moved to Systems > Controls (X / Y), where its
/// old value is the default until a system or game chooses.
/// Multiplayer Rollback (193) has no row since 3.3.0: always on (Siham 2026-12-06).
const GAMEPLAY_ROWS: [usize; 5] = [27, 28, 37, 30, 39];
const GAMEPLAY_KEYS: [usize; 5] = [4, 5, 6, 8, 9];

/// Settings > Status Bar (Siham 2026-11-09).
const INTERFACE_ROWS: [usize; 5] = [127, 128, 129, 130, 116];
const INTERFACE_KEYS: [usize; 5] = [32, 33, 13, 15, 28];

#[derive(Clone, Copy)]
struct LiveGameOptions {
    ff_speed: u8,
    ff_sound: bool,
    rewind: bool,
    rewind_speed: u8,
    turbo: bool, // KONKR X/Y Buttons
    rumble: bool,
    rumble_level: u8,
    eject_save: bool,
}
impl LiveGameOptions {
    fn from_profile(global: &crate::settings::Settings, p: Option<EmulationProfile>) -> Self {
        let ff_speed=p.and_then(|v|v.ff_speed_override).unwrap_or(global.ff_speed);
        Self {
            ff_speed,
            ff_sound:p.and_then(|v|v.ff_sound_override).unwrap_or(global.ff_sound),
            rewind:p.and_then(|v|v.rewind_override).unwrap_or(global.rewind),
            rewind_speed:p.and_then(|v|v.rewind_speed_override).unwrap_or(global.rewind_speed),
            turbo:p.and_then(|v|v.turbo_override).unwrap_or(global.turbo),
            rumble:p.and_then(|v|v.rumble_override).unwrap_or(global.rumble),
            rumble_level:p.and_then(|v|v.rumble_level_override).unwrap_or(global.rumble_level).clamp(1,4),
            eject_save:p.and_then(|v|v.eject_save_override).unwrap_or(global.eject_save),
        }
    }
}

#[derive(Clone,Copy)]
struct ClearMaterial {
    key:(usize,usize),
    tex:[slot_gfx::TexId;3], // official back -> PCB -> plastic front
}

/// The page open when the library is built again, put back on the new
/// Engine (beta17): the overlay with Library's own page and its way back.
struct KeptPage {
    overlay: ShelfOverlay,
    pending: bool,
    org_page: organizer_ui::OrgPage,
    org_stack: Vec<(organizer_ui::OrgPage, usize)>,
    org_return: ShelfOverlay,
}

impl KeptPage {
    fn take(engine: &mut Engine) -> KeptPage {
        KeptPage {
            overlay: engine.overlay,
            pending: engine.external_pending,
            org_page: std::mem::replace(&mut engine.org_page, organizer_ui::OrgPage::Home),
            org_stack: std::mem::take(&mut engine.org_stack),
            org_return: engine.org_return,
        }
    }

    fn restore(self, engine: &mut Engine) {
        engine.overlay = self.overlay;
        engine.external_pending = self.pending;
        engine.org_page = self.org_page;
        engine.org_stack = self.org_stack;
        engine.org_return = self.org_return;
        // The page's own lists (slot. Folder's Local/Shared…) are read
        // again: the new Engine has none yet.
        if matches!(engine.overlay, ShelfOverlay::Organizer { .. }) { engine.org_refresh(); }
    }
}

struct Engine {
    gpu: Compositor,
    size: (u32, u32),
    shelves: Vec<Shelf>,
    organization: crate::organizer::Data,
    collection_faces: Vec<Option<(String, Printed, (slot_gfx::TexId, u32, u32))>>,
    collection_return: usize,
    last_collection_rack: Option<usize>,
    shelves_back_hold: Option<Instant>,
    /// B held in a menu: at MENU_BACK_HOLD, back to the carousel (or the
    /// game) the way B goes, page by page (keys::tick_menu_back_hold).
    menu_back_hold: Option<Instant>,
    organizer_hold: Option<(i32, Instant, String)>,
    /// A held Y / SELECT that already acted: its release is swallowed.
    organizer_hold_fired: Option<i32>,
    /// The first system tab shown (Cart Studio, RomM): see edge_tab_window.
    tab_strip_start: std::cell::Cell<usize>,
    /// Where the current shelf message was first drawn (its start, y).
    shelf_toast_y: Option<(Instant, f32)>,
    /// Collections & Visibility: the page shown, the pages under it (with
    /// their row), where B leaves to, and what Library Preferences and the
    /// wallpaper list read from disk on opening.
    org_page: organizer_ui::OrgPage,
    org_stack: Vec<(organizer_ui::OrgPage, usize)>,
    org_return: ShelfOverlay,
    /// A system's settings opened from Shelves (X, beta17): B goes back there.
    system_settings_return: Option<ShelfOverlay>,
    org_scopes: Option<crate::organizer::Scopes>,
    /// The RetroAchievements popup slot. draws in the frame (beta16).
    ra_popup: ra_popup::Popups,
    /// A held B that already opened the other Shelves.
    shelves_back_fired: bool,
    collection_picker: Option<collection_picker::CollectionPicker>,
    collection_edit:Option<collection_session::EditMode>,
    collection_edit_fan:Vec<(usize,usize)>,
    /// Hidden games on the shelves while editing (their ROMs), drawn see-through.
    ghosts: std::collections::HashSet<PathBuf>,
    /// Carts flying up out of the carousel as they leave it (hidden, taken
    /// out of a collection), slot. original's REMOVE_RISE (beta19).
    /// (face, place, since, opacity at the start, rising): a ghost just
    /// fades where it is (beta20).
    leaving: Vec<(slot_gfx::TexId, [f32; 4], Instant, f32, bool)>,
    /// slot. original's label scenes (beta21): the one playing, its
    /// textures, the carts whose labels just came down, and a downloaded
    /// label's new face waiting for its bared cart.
    label_scene: Option<label_scene::LabelScene>,
    scene_textures: label_scene::SceneTextures,
    label_arrivals: Vec<PathBuf>,
    label_fetch: Option<(slot_store::Cart, slot_gfx::TexId, slot_ui::CartFace, std::sync::mpsc::Receiver<label_scene::Prep>)>,
    /// Cart share (beta22): the cart being sent, the one coming in, and
    /// the texture of the faces that come in.
    share_out: Option<cart_share::ShareOut>,
    share_in: Option<cart_share::ShareIn>,
    share_tex: Option<slot_gfx::TexId>,
    /// The crossed-eye mark on hidden games while editing, made on first
    /// use, for the light or dark shelf it was made for.
    hidden_badge: Option<(slot_gfx::TexId, f32, f32, bool)>,
    share: cart_share::ShareLink,
    /// L2 / R2 between the systems and the collections: the rack left, since
    /// when, and the side the new row comes from (-1 left, 1 right).
    group_slide: Option<(usize, Instant, f32)>,
    /// The game a two-finger swipe just hid: a swipe up shows it again.
    last_swipe_hidden: Option<(String, Instant)>,
    /// Two fingers down on the middle cart: since when (it rises as with one).
    two_finger_lift: Option<Instant>,
    /// A finger in the edit mode: where it went down, the last step's
    /// place, whether it slides.
    edit_touch: Option<collection_session::EditTouch>,
    /// Moving by finger: the carts around the moved ones, off their places;
    /// and, once let go, from how far they come back and since when.
    edit_move_dx: f32,
    edit_move_settle: Option<(f32, Instant)>,
    /// A finger down on Cart Studio: where and when.
    studio_tap: Option<(f32, f32, i64)>,
    collection_edit_started:Instant,
    collection_edit_faces:Option<collection_session::EditFaces>,
    collection_picker_faces: Option<collection_picker::PickerFaces>,
    last_collection_target: Option<String>,
    active: usize,
    inserted: bool,
    progress: f32,
    // Original slot. 300ms/6px refusal shake; shelf visuals only.
    refusal: Option<slot_ui::Refusal>,
    insert_started: Option<Instant>,
    screen_power: f32,
    exiting_screen: bool,
    eject_hold_remaining: f32,
    select_down_at: Option<Instant>,
    // HOME release must not close the Link screen opened by SELECT + HOME.
    select_home_consumed: bool,
    select_chorded: bool,
    select_forwarded: bool,
    select_tap_frames: u8,
    chord_releases: u16,
    born: Instant,
    last: Instant,
    library_version: u64,
    /// Built from a real library (an empty one too), not the placeholder
    /// of a cold start before the cached library came: its shelves can take
    /// new games in place, with no 5 s rebuild (RomM's first games).
    has_library: bool,
    library_has_games: bool,
    texture_cache: VecDeque<(usize, usize, slot_gfx::TexId)>,
    cast_shadows: std::collections::HashMap<slot_ui::cartridge_shadow::RenderShadowKey, slot_ui::cartridge_shadow::CastShadow>,
    /// Labels that arrived (the label search, RomM), each redrawn on its
    /// cart one per frame when the shelf isn't moving: no wait for a still
    /// carousel or a closed menu (RetroPup's video, 2026-11-16).
    relabel: VecDeque<String>,
    /// Carts whose new label is being drawn by the raster workers: their
    /// old face stays on the shelf until the new one replaces it (beta41).
    relabelled: Vec<(usize, usize)>,
    last_cart_navigation: Instant,
    cart_render: CartRender,
    clear_material: Option<ClearMaterial>,
    game: Option<GameSession>,
    pending_game: Option<GameSession>,
    link_identity: Option<crate::link::rom::GbaIdentity>,
    link_role: LinkRow,
    link_mode: LinkKind,
    // Optional mode chosen from original Slot's SELECT Mode key. Reset on
    // each new cartridge; keep it when returning from a cancelled link menu.
    link_mode_override: Option<LinkKind>,
    link_phase: LinkMenu,
    link_entry: LinkEntry,
    link_worked_at: u64,
    link_starter: Option<LinkStarter>,
    // Internet tab, typed room code and relayed attempt (link_internet.rs),
    // and the one heading face it draws instead of the stock ones.
    link_inet: crate::link::internet::InternetUi,
    link_inet_face: Option<(slot_gfx::TexId, u32, u32)>,
    link_inet_face_text: String,
    link_art: Option<LinkSprites>,
    link_marks: Marks,
    // A single account-scoped engine outlives individual games, allowing
    // queued offline awards to sync even after the cartridge is ejected.
    ra_service: Option<slot_achievements::Service>,
    ra_signing_out: bool,
    buttons: u16,
    // Settings > Controls: who plays on which port, and Port 2's buttons.
    controls: crate::controls::Controls,
    pad_devices: Vec<crate::controls::Device>,
    pad_held: crate::controls::Held,
    buttons2: u16,
    sticks: [slot_retro::Sticks; 2],
    unseen2: u16,
    held_releases2: u16,
    controls_listen: Option<crate::controls::Listen>,
    controls_faces: std::collections::HashMap<String, (slot_gfx::TexId, u32, u32)>,
    controls_spare_faces: Vec<slot_gfx::TexId>,
    controls_hint_faces: std::collections::HashMap<(&'static str, &'static str), (slot_gfx::TexId, u32)>,
    /// Each legend's twin for Light and Original: the keycap as drawn, the
    /// word in the page's ink (menu_look::theme_hints).
    ink_hints: Vec<menu_look::InkHint>,
    /// The ink those twins are written in (None: the white of Dark).
    hint_ink: Option<[u8; 3]>,
    hint_swap_ab: bool,
    controls_view: controls_ui::ControlsView,
    /// Game menu > Cheats: the game's cheat files, and the one shown.
    cheat_sources: Vec<crate::cheats::Source>,
    cheat_source: usize,
    port2_remote_noticed: bool,
    // A key came from the handheld's own controls this session.
    builtin_seen: bool,
    // Bumped on every Controls change: the game's layouts are resolved
    // again (with the X/Y Buttons setting they were resolved with).
    controls_rev: u64,
    layouts_for: Option<(u64, bool)>,
    // Changed hotkeys: the Hotkey Button held, whether it made a hotkey or
    // reached the game, keys whose release belongs to a hotkey, and the
    // Hotkey Button held while a hotkey is being mapped.
    hk_mod_down: bool,
    hk_chorded: bool,
    hk_forwarded: bool,
    hk_releases: std::collections::BTreeMap<i32, crate::controls::Action>,
    hk_listen_mod: bool,
    // The game menu waits out a possible second slot. tap (Save States).
    menu_reveal_at: Option<Instant>,
    // Save States came from the game menu: B goes back there.
    states_from_menu: bool,
    // The second press of a double tap opened Save States: its release is spent.
    mode_double_press: bool,
    // The slot under the in-game menu: 0 down out of sight, 1 up.
    footer: f32,
    /// B on the in-game Screen page: the slot is sliding down before the
    /// opaque Settings page comes back.
    screen_closing: bool,
    /// The Screen page was opened by its hotkey: Back returns to the game.
    screen_direct: bool,
    /// The Hotkey Button is held on an in-game settings page.
    screen_hotkey_held: bool,
    frame_blend: crate::frame_blend::FrameBlend,
    /// Mega Drive Dither Blending (GDAPT), after Frame Blending.
    dither_blend: crate::dither_blend::DitherBlend,
    /// Sunlight Shimmer's light, and whether it follows the accelerometer.
    tilt: crate::tilt_light::TiltLight,
    tilt_on: bool,
    // Presses no core frame has read yet, and releases held back until one
    // has: a quick tap between two frames must still reach the game.
    unseen_presses: u16,
    held_releases: u16,
    ff_held: bool,
    ff_latched: bool,
    ff_last_release: Option<Instant>,
    rewind_held: bool,
    rewind_accum: f32,
    awaiting_game: bool,
    /// The inserted Android game was handed to Android: slot. waits for it
    /// to come back, the cart seated, then ejects it.
    android_handed: bool,
    /// Its screen coming on, black, before Android takes over.
    android_powering: bool,
    /// When it came back: its screen goes off once Android's own
    /// transition back to slot. is over (ANDROID_BACK_S).
    android_back_at: Option<Instant>,
    /// The RG Rotate shut over the Android game: slot. came back for its
    /// cover (NOW PLAYING), the cart seated; opened, Android has the game
    /// again, as it was (Siham 2026-12-11).
    android_lid: bool,
    /// Since when Android has the game: Game Info's time.
    android_since: Option<Instant>,
    requested_uri: Option<String>,
    prepared_rom: Option<String>,
    game_accum: f64,
    ra_clock: crate::ra_clock::Clock,
    ra_sync_steps: crate::ra_sync::VsyncSteps,
    ra_resampler: crate::ra_sync::Resampler,
    ra_resampled: Vec<i16>,
    home_pcm_resampler: crate::ra_sync::Resampler,
    /// Multiplayer: the last frame's sound and the waits since, for the
    /// fade played while the other console is late.
    link_audio_tail: Vec<i16>,
    link_waits: u32,
    home_pcm_active: bool,
    ra_adjust: f64,
    /// RETROARCH mode's automatic Frame Delay; `frame_delay_used_ns` is the
    /// wait applied in this callback.
    frame_delay: crate::ra_sync::FrameDelay,
    frame_delay_used_ns: Option<i64>,
    perf_last: Instant,
    perf_rendered: u32,
    perf_emulated: u32,
    perf_catchup: u32,
    // Read-only cadence: real libretro steps per GL callback, not RA guesses.
    perf_step0: u32,
    perf_step1: u32,
    perf_step_multi: u32,
    external_pending: bool,
    overlay: ShelfOverlay,
    studio: Option<cart_studio::Studio>,
    cart_library: Option<cart_library::CartLibrary>,
    apps: apps_page::AppsPage,
    /// Library > RomM's page, kept between visits (the server's list).
    romm: Option<romm::RommPage>,
    /// L2 / R2 on the carousel: delete held, GBA Video tapped.
    triggers: carousel_delete::Triggers,
    touch: Option<touch::Touch>,
    shelves_grid: shelves_grid::GridState,
    /// The cart flying between the shelf and Cart Studio (cart_studio.rs).
    studio_flight: Option<cart_studio::StudioFlight>,
    /// A long press on a side cart: Cart Studio once it reaches the middle.
    studio_when_settled: bool,
    /// The GBA Video shelf was the one of the two used last.
    gba_video: bool,
    /// Textures Cart Studio drew its small carts in, free to draw again.
    studio_pool: Vec<slot_gfx::TexId>,
    settings: Settings,
    game_emulation: Option<EmulationProfile>,
    emulation_core_labels: [(slot_gfx::TexId, u32, u32); Core::ALL.len()],
    video_mode: VideoMode,
    /// PokeDaisy's view of the game played (SELECT + Up / Down).
    pokedaisy_view: crate::pokedaisy_view::View,
    /// INTRO for the game played: its start-up screens in EXPAND.
    pokedaisy_intro: bool,
    /// The coming game's screen, read while its cart is seated (3.2 perf):
    /// its screen size, where that came from and the frame it was chosen
    /// for, PokeDaisy's view and Intro. Taken when its screen goes on.
    screen_ready: Option<ScreenReady>,
    /// The whole-library disk fill (3.2 perf): the next system shelf and
    /// cart to draw into the disk cache, how many carts the pass covers
    /// (a new count starts it again) and how many it has sent.
    disk_fill: (usize, usize, usize, usize),
    /// PokeDaisy's HUD, drawn by slot. over the picture.
    pokedaisy_hud: pokedaisy_hud::PokedaisyHud,
    /// PokeDaisy's companion is over the game: no shader, LCD Effect or
    /// Frame Blending on it. Its quick menu comes as its own picture (with
    /// the HUD, cores/pokedaisy/13-slot-quick-menu-own-picture.patch): the
    /// game keeps its look under it.
    pokedaisy_menu: bool,
    wallpaper_texture: Option<slot_gfx::TexId>,
    wallpaper_personal: bool,
    /// How light the wallpaper is behind the status bar's top line.
    wallpaper_top_luma: Option<f32>,
    /// Shelf wallpaper: one texture per shelf, decoded off the GL thread.
    shelf_wallpaper_texs: Vec<Option<slot_gfx::TexId>>,
    shelf_wallpaper_ready: Vec<bool>,
    shelf_wallpaper_luma: Vec<Option<f32>>,
    /// A shelf's own wallpaper is an image (its Tint shades it).
    shelf_wallpaper_personal: Vec<bool>,
    shelf_wallpaper_rx: Option<std::sync::mpsc::Receiver<(usize, Vec<u8>, f32, bool)>>,
    /// General's wallpaper being made (reload_wallpaper): the one on screen
    /// stays until it is ready.
    wallpaper_rx: Option<std::sync::mpsc::Receiver<(Option<Vec<u8>>, bool)>>,
    wallpaper_name_face: Option<(slot_gfx::TexId, u32, u32)>,
    /// Interface > Wallpaper > Shelf: None for General, else the shelf
    /// (SHELF_KEYS) whose own wallpaper the page shows and changes.
    wallpaper_edit: Option<usize>,
    /// The shelf an Import Wallpaper writes Wallpapers/<shelf>.png for,
    /// until the reload after it makes that the shelf's wallpaper.
    wallpaper_import: Option<usize>,
    /// The edited shelf's image name, as Wallpaper's value.
    wallpaper_edit_face: Option<(slot_gfx::TexId, u32, u32)>,
    /// The collection Interface > Wallpaper edits, its name for Shelf's value.
    collection_name_face: Option<(slot_gfx::TexId, u32, u32)>,
    shelf_name_faces: Vec<(slot_gfx::TexId, u32, u32)>,
    /// Live rear/front v1.7.0 slot textures. Always draw in proper depth order.
    slot_faces: Option<(slot_gfx::TexId, slot_gfx::TexId)>,
    slot_dark_faces: (slot_gfx::TexId, slot_gfx::TexId),
    /// Every console's slot bar in the current appearance's bar theme.
    home_slot_faces: [(slot_gfx::TexId, slot_gfx::TexId); slot_ui::bitmaps::CONSOLE_SLOTS],
    /// The console bars in the three bar themes, made once like slot.'s own.
    home_slot_themes: [[(slot_gfx::TexId, slot_gfx::TexId); slot_ui::bitmaps::CONSOLE_SLOTS];
        slot_ui::bitmaps::BAR_THEMES],
    /// The other bar themes' console bars, decoded off-thread and uploaded
    /// after the first frames (or at once when the theme changes).
    pending_bars: Vec<(slot_gfx::TexId, StartPicture)>,
    pending_bars_rx: Option<std::sync::mpsc::Receiver<(slot_gfx::TexId, StartPicture)>>,
    /// Whether the footer's clock and percent textures are inked black.
    footer_inked_dark: bool,
    /// What closes those slots' holes (none for the Famicom's open slot).
    home_closers: [Option<slot_ui::SlotCloser>; 4],
    slot_light_faces: (slot_gfx::TexId, slot_gfx::TexId),
    gb_bezel_tex: slot_gfx::TexId,
    gbc_bezel_tex: slot_gfx::TexId,
    /// The bezel fitted to the panel, and what it was fitted for (the
    /// picture rect it frames, rounded).
    fitted_bezel: Option<(slot_gfx::TexId, (crate::settings::Bezel, Platform, (u32, u32), [i32; 4], u32))>,
    /// The game picture sits at the top of the screen: a Watomsk logo is
    /// in the band under it.
    picture_top: bool,
    /// The player's own overlay the picture was placed for (its number and
    /// hole), so a change places it again (custom_overlay.rs).
    custom_shown: Option<(u32, [f32; 4])>,
    /// One that could not be read: not tried again each frame.
    custom_failed: Option<u32>,
    /// What was wrong with the player's theme files last time they were read.
    theme_problems: Vec<String>,
    /// The player's overlays' names, by their file name in lower case.
    custom_overlay_faces: std::collections::HashMap<String, (slot_gfx::TexId, u32, u32)>,
    /// The player's shaders' names, likewise (custom_shader.rs).
    custom_shader_faces: std::collections::HashMap<String, (slot_gfx::TexId, u32, u32)>,
    /// Settings > Systems > Android > Home Screen: the Home app's name when
    /// it isn't slot. (ANDROID_HOME_NAME), and the name it was made of.
    android_home_face: Option<(slot_gfx::TexId, u32, u32)>,
    android_home_seen: String,
    /// GameMenu > Disc Swap: inline disc indicator ("DISC 1 / 3"), cached
    /// and refreshed only while the game menu is open.
    disc_swap_face: Option<(slot_gfx::TexId, u32, u32)>,
    disc_swap_seen: String,
    /// Its legend: A Set as Home, A Change (slot. is the Home app).
    android_home_hints: [(slot_gfx::TexId, u32); 2],
    /// The player's shader given to the screen (its name in lower case,
    /// whether it runs or not), so it is built once.
    custom_shader_on: Option<String>,
    /// Built and waiting for its first picture: until then, a stop of
    /// slot. puts it aside (custom_shader::trying).
    custom_shader_trying: bool,
    custom_wallpaper_present: bool,
    /// user.png's modified time, to tell a fresh import from any other reload.
    user_wallpaper_stamp: Option<std::time::SystemTime>,
    /// The Screenshot hotkey: read the next frame shown.
    screenshot_requested: bool,
    setting_values: Vec<(slot_gfx::TexId, u32, u32)>,
    // Settings > Systems default cores, by Platform order.
    default_cores: [Core; Platform::ALL.len()],
    /// Settings > Systems' Screen Size, per system.
    system_video_modes: [VideoMode; Platform::ALL.len()],
    // The live Palette row shows the palette's own name, one face per palette.
    palette_values: Vec<(slot_gfx::TexId, u32, u32)>,
    setting_carets: [(slot_gfx::TexId, u32, u32); 2],
    /// slot_ui::quick_caret_mid: where the carets' ink is centred.
    caret_mid: f32,
    settings_hints: [(slot_gfx::TexId, u32); 2],
    /// The in-game Screen page's L1 R1 Size, right of the cart.
    screen_size_hint: (slot_gfx::TexId, u32),
    /// The in-game Screen page's legends as keys alone (B, L1+R1, arrows),
    /// beside a slot too wide for their words.
    screen_key_hints: [(slot_gfx::TexId, u32); 3],
    about_texture: Option<slot_gfx::TexId>,
    update_status: u8,
    update_auto: bool,
    update_installed_face: Option<(slot_gfx::TexId,u32,u32)>,
    update_version_face: Option<(slot_gfx::TexId,u32,u32)>,
    menu_seen: u8,
    menu_opened: Instant,
    /// The long text scrolling now (page, row) and since when.
    /// (page, row, travel), since when, last drawn.
    marquee: std::cell::Cell<Option<((usize, usize, u32), Instant, Instant)>>,
    /// The selected game's title's own scroll, apart from the menus' (#119).
    title_marquee: std::cell::Cell<Option<((usize, usize, u32), Instant, Instant)>>,
    menu_cursor_y: f32,
    /// A long page's first row shown, and where its list is on the way there.
    menu_scroll_top: usize,
    menu_scroll_y: f32,
    /// The selected row's bar: left end, strip, right end.
    menu_pill: [(slot_gfx::TexId, u32, u32); 3],
    /// Where the selection bar was last drawn (x0, x1, y, h): the in-game
    /// Screen page writes what sits on it in the theme's ink.
    pill_band: std::cell::Cell<Option<[f32; 4]>>,
    /// The mark on a row that opens a page.
    menu_opens: (slot_gfx::TexId, u32, u32),
    /// About's yellow "Update available" capsule.
    update_badge: (slot_gfx::TexId, u32, u32),
    /// LIBRARY_VALUE_NAMES' faces.
    library_values: [(slot_gfx::TexId, u32, u32); 3],
    /// Library's slot. folder row while the first copy runs: COPYING n%.
    slot_copy_face: (slot_gfx::TexId, u32, u32),
    slot_copy_shown: i32,
    /// The task pill: the tasks as last read, and its face (beta39).
    task_pill_rev: u64,
    task_pill: Vec<(u8, f32, String)>,
    task_pill_face: Option<(slot_gfx::TexId, u32, u32)>,
    task_pill_key: String,
    shelf_toast: Option<(String, bool, Instant)>,
    shelf_toast_face: Option<(slot_gfx::TexId, u32, u32)>,
    shelf_toast_key: String,
    /// How grey the carts are without their SD card (0 normal, 1 grey) and
    /// when it was last moved: a 0.3 s fade (beta38).
    missing_mix: f32,
    missing_at: Instant,
    /// Each page's path line, made when first shown.
    menu_paths: std::collections::HashMap<&'static str, (slot_gfx::TexId, u32, u32)>,
    /// The cart beside the main and game menus: its name, then its title
    /// and system lines.
    menu_side: Option<(String, [(slot_gfx::TexId, u32, u32); 2])>,
    menu_textures: Vec<(slot_gfx::TexId, u32, u32)>,
    /// Values' short forms where the whole word has no room (SHORT_VALUES).
    short_values: Vec<(slot_gfx::TexId, (slot_gfx::TexId, u32, u32))>,
    menu_hints: [(slot_gfx::TexId, u32); 2],
    /// About's third legend, X Logs: saves slot.'s logs to a file (#107).
    about_logs_hint: (slot_gfx::TexId, u32),
    first_run_hint: (slot_gfx::TexId, u32),
    onboarding_note: (slot_gfx::TexId, u32),
    shelf_no_games_hint: (slot_gfx::TexId, u32),
    shelf_status: u8,
    /// The scan under way: carts read, of how many (0 while listing).
    scan_progress: (u32, u32),
    /// Its count under the bar, and the text it was drawn from.
    scan_count: Option<(slot_gfx::TexId, u32, u32)>,
    scan_count_text: String,
    shelf_status_faces: [(slot_gfx::TexId, u32, u32); 10],
    shelf_status_start: (slot_gfx::TexId, u32),
    game_menu_hints: [(slot_gfx::TexId, u32); 3],
    // Same centered role, progress and failure faces as original slot.
    link_role_faces: [(slot_gfx::TexId, u32, u32); 2],
    link_step_faces: [(slot_gfx::TexId, u32, u32); 2],
    link_fail_faces: [(slot_gfx::TexId, u32, u32); 4],
    link_connected_face: (slot_gfx::TexId, u32, u32),
    link_hints: [[(slot_gfx::TexId, u32); 3]; 2],
    link_switch_hints: [[(slot_gfx::TexId, u32); 4]; 2],
    link_swap_icon: [(slot_gfx::TexId, u32); 2],
    /// Multiplayer's LAN / WAN slide switch: track, knob, house, globe.
    net_switch_faces: [(slot_gfx::TexId, u32, u32); 4],
    /// Where its knob is: 0 at the house (LAN), 1 at the globe (WAN).
    net_switch_t: f32,
    link_connected_hints: [[(slot_gfx::TexId, u32); 2]; 2],
    link_failed_hints: [[(slot_gfx::TexId, u32); 1]; 2],
    // R1 WAN, L1 LAN, Y Share, UP Digit, arrows Move, A Join.
    link_inet_hints: [[(slot_gfx::TexId, u32); 6]; 2],
    board_texture: Option<slot_gfx::TexId>,
    /// A Pokemon game's board: PokeDaisy's chip beside the two (3.1.1).
    picker_three: Option<slot_ui::ThreeChips>,
    /// The three-chip pak board's shorter chips: PokeDaisy, mGBA, Gambatte
    /// and blank, made the first time one opens.
    pak_three_textures: Option<[slot_gfx::TexId; 4]>,
    /// The opened home cart's chips at its own mould's footprints (its two
    /// cores' and the blank one in a hop): each mould's are not one size.
    picker_mould_chips: Option<[slot_gfx::TexId; 3]>,
    picker_mould_cores: Option<[Core; 2]>,
    picker_mould_cache: Option<(slot_ui::HomeMould,[Core;2])>,
    picker_pce_ready: Option<(slot_store::Cart,slot_ui::CartFace)>,
    picker_pce_rx: Option<std::sync::mpsc::Receiver<(slot_store::Cart,slot_ui::CartFace)>>,
    /// The front that lifts off a cart that leaves its contacts on the board
    /// (the Lynx), and whether the open picker's cart has one.
    picker_lid: (Option<slot_gfx::TexId>, bool),
    picker_clear_shadows: std::collections::HashMap<slot_ui::Body, slot_ui::cartridge_shadow::CastShadow>,
    picker: Option<CorePicker>,
    /// A finger chose a core: A once the chip has hopped there (ms, born).
    picker_auto_seat: Option<u64>,
    /// PlayStation 1 Disc-Flip & Cyan Laser-Burn core picker state and GPU textures.
    disc_picker: Option<disc_picker_ui::DiscPickerState>,
    disc_textures: disc_picker_ui::DiscPickerTextures,
    socket_textures: [slot_gfx::TexId; Core::ALL.len()],
    chip_textures: [slot_gfx::TexId; Core::ALL.len()],
    chip_blank: slot_gfx::TexId,
    pak_chip_textures: [slot_gfx::TexId; Core::ALL.len()],
    pak_chip_blank: slot_gfx::TexId,
    /// The NES, Super Nintendo and Mega Drive chips with no core name.
    home_chip_blanks: [slot_gfx::TexId; 10],
    chip_shadow: slot_gfx::TexId,
    core_legend_faces: [(slot_gfx::TexId, u32); 3],
    /// The same, their words in Light's dark ink: over a light shelf
    /// (shelf_ink), as the shelf's name (Siham 2026-11-18).
    core_legend_dark: [(slot_gfx::TexId, u32); 3],
    a_down_at: Option<Instant>,
    home_launch_held: bool,
    fresh_launch: bool,
    mode_down_at: Option<Instant>,
    /// RG Rotate closed over its controls: the game pauses under its
    /// cartridge; with no game the shelf drifts, back where it was on opening.
    lid_covered: bool,
    lid_shelf_index: Option<(usize, usize)>,
    /// The Shelves page the lid closed over (it shuts for the cover): open
    /// again once the lid is (beta 9).
    lid_shelves: Option<usize>,
    /// 0 open .. 1 closed: the close and open animations' progress.
    lid_t: f32,
    lid_title_started: Option<Instant>,
    /// LidStep ticks (6 s) since the last Random Cart.
    lid_ticks: u32,
    /// The clock and battery percentage drawn three times finer, so they
    /// grow without blurring: (text, dark ink, texture, logical width).
    lid_faces: [(String, bool, Option<slot_gfx::TexId>, u32); 2],
    /// The closed Rotate's big time, date and dial: (what they show, texture,
    /// pixel width, pixel height), redrawn only when that changes.
    /// 0 time, 1 date, 2 dial; 3-5 Game Info: NOW PLAYING, the title, the
    /// system and time.
    lid_clock_faces: [(String, Option<slot_gfx::TexId>, u32, u32); 6],
    /// The game's time played this session, in s: only while it runs (no
    /// menu, no cover, slot. on screen); from 0 at each start.
    play_time: f32,
    /// SELECT is physically down, whatever screen has the input.
    select_physical: bool,
    /// SELECT+X / SELECT+START presses whose releases are still to consume.
    combo_releases: u8,
    eject_sound_armed: bool,
    mode_last_tap: Option<Instant>,
    polaroids: Option<Polaroids>,
    photo_textures: Vec<slot_gfx::TexId>,
    polaroid_title_texture: Option<slot_gfx::TexId>,
    hud: Hud,
    clock_text: String,
    /// SystemStatus::date, as last read.
    date_text: String,
    last_system_status_rev: u64,
    clock_texture: Option<slot_gfx::TexId>,
    clock_face: Printed,
    battery_percent: Option<u8>,
    /// The percent printed in red, the battery low (#87).
    battery_low_shown: bool,
    /// The game's blinking low battery sign (#87).
    low_battery_badge: slot_gfx::TexId,
    battery_texture: Option<slot_gfx::TexId>,
    battery_face: Printed,
    battery: Option<Battery>,
    bolt_texture: slot_gfx::TexId,
    bolt_light_texture: slot_gfx::TexId,
    letter_texture: Option<slot_gfx::TexId>,
    letter_face: Printed,
    letter_shown_at: Option<Instant>,
    // Unmodified upstream system names: 200ms in, 1200ms hold, 800ms out.
    platform_faces: [Printed; Platform::ALL.len()],
    recents_platform_face: Printed,
    favorites_platform_face: Printed,
    video_platform_face: Printed,
    test_platform_face: Printed,
    focus_seen: Option<(usize, String)>,
    focus_dirty_since: Option<Instant>,
    // Upstream v1.7 menu key-repeat belongs to the UI clock, never libretro.
    menu_held: Option<(i32,u64,usize)>,
    menu_repeat_dispatch: bool,
    platform_shown_at: Option<Instant>,
    selected_title_name: String,
    selected_title_face: Printed,
    selected_title_texture: Option<slot_gfx::TexId>,
}

/// The upstream wallpaper.deck expects Config/ to exist on an SD card.
/// Android's fresh app-private filesDir does not necessarily contain it yet.
fn pick_wallpaper_android(root: &Path) -> Option<PathBuf> {
    if let Err(error) = std::fs::create_dir_all(root.join("Config")) {
        crate::log_warn(&format!("cannot initialize wallpaper deck: {error}"));
    }
    crate::wallpaper::pick(root, 0)
}

/// Reuse Slot v1.7.0's exact wallpaper selector. Only Android app-private
/// The Screenshot hotkey's PNG, for Android to file in Pictures/Screenshots.
pub(crate) static SCREENSHOT: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// The screen as shown, encoded off the GL thread; Android saves it.
fn capture_screenshot(gpu: &Compositor, size: (u32, u32)) {
    let (w, h) = size;
    if w == 0 || h == 0 { return; }
    let rgba = gpu.read_window(size);
    std::thread::spawn(move || {
        if let Some(png) = cart_studio::encode_png(&rgba, w, h) {
            *SCREENSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(png);
            UI_ACTION.lock().unwrap_or_else(|e| e.into_inner()).push_back(40);
        }
    });
}

/// When Wallpapers/user.png was last written, if it exists.
fn user_wallpaper_stamp(root: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(root.join("Wallpapers/user.png")).and_then(|m| m.modified()).ok()
}

/// Wallpapers/ files are eligible: never access ROMs or external SAF paths.
/// Default is shelf `shelf`'s mosaic in `theme`; with no shelf yet (the
/// engine is being built) there is none to make. `look`'s Blur softens
/// every wallpaper and its Halo lights Default's lines.
fn wallpaper_pixels(root: Option<&Path>, selection: &crate::settings::WallpaperPick,
    look: crate::settings::WallpaperLook, shelf: Option<usize>, theme: &'static slot_ui::themes::ThemeDef)
    -> (Option<Vec<u8>>, bool)
{
    use crate::settings::WallpaperPick;
    let blurred = |mut rgba: Vec<u8>| {
        slot_ui::blur_wallpaper(&mut rgba, slot_ui::native_w(), slot_ui::native_h(), look.blur);
        rgba
    };
    let mosaic = || shelf.and_then(|shelf| slot_ui::mosaic_native(shelf, theme, look.mosaic()));
    let wood = || slot_ui::default_background_native().map(|v| blurred(v.to_vec()));
    let default = || if shelf.is_some() { mosaic() } else { wood() };
    let personal = match (selection, root) {
        (WallpaperPick::None, _) => return (None, false),
        // Default Blur and Halo are read as Default with their look.
        (WallpaperPick::Default | WallpaperPick::Blur | WallpaperPick::Halo, _) =>
            return (mosaic(), false),
        (WallpaperPick::Slot | WallpaperPick::SlotBlur, _) => return (wood(), false),
        // Shelves without their own file show the bundled default.
        (WallpaperPick::Shelf, _) => return (default(), false),
        (WallpaperPick::File(name), Some(root)) => {
            if crate::wallpaper::list(root).contains(name) {
                Some(root.join("Wallpapers").join(name))
            } else { None }
        }
        (WallpaperPick::Random, Some(root)) => pick_wallpaper_android(root),
        _ => None,
    };
    if let Some(image) = personal.and_then(|p|slot_ui::wallpaper_face_native(&p)) {
        (Some(blurred(image)), true)
    } else {
        // Official Slot falls back to the bundled default for an empty random
        // deck or a deleted file. Never silently mutate the saved selection.
        (default(), false)
    }
}

/// A shelf's own wallpaper as its worker makes it: None when its image is
/// gone (the shelf shows General's).
fn shelf_wallpaper_pixels(root: Option<&Path>, pick: &crate::settings::WallpaperPick,
    look: crate::settings::WallpaperLook, shelf: usize, theme: &'static slot_ui::themes::ThemeDef)
    -> (Option<Vec<u8>>, bool)
{
    use crate::settings::WallpaperPick;
    match pick {
        WallpaperPick::File(name) => (root
            .map(|root| root.join("Wallpapers").join(name))
            .filter(|path| path.is_file())
            .and_then(|path| slot_ui::wallpaper_face_native(&path))
            .map(|mut rgba| {
                slot_ui::blur_wallpaper(&mut rgba, slot_ui::native_w(), slot_ui::native_h(), look.blur);
                rgba
            }), true),
        WallpaperPick::Default | WallpaperPick::Blur | WallpaperPick::Halo
        | WallpaperPick::Slot | WallpaperPick::SlotBlur =>
            wallpaper_pixels(root, pick, look, Some(shelf), theme),
        _ => (None, false),
    }
}

/// The carousel as an update found it (Engine::shelf_seen).
struct ShelfSeen {
    rack: usize,
    roms: Vec<PathBuf>,
    ghosts: std::collections::HashSet<PathBuf>,
    selected: usize,
    on_screen: Vec<(PathBuf, slot_gfx::TexId, [f32; 4])>,
}

impl Engine {

    fn handle(&mut self, input: Input) {
        match input {
            Input::LinkPeerRomConsent(choice) => self.on_link_peer_rom_consent(choice),
            Input::LinkNetworkReady(address) => self.on_link_network_ready(address),
            Input::LinkNetworkError(reason) => {
                if matches!(self.overlay, ShelfOverlay::Multiplayer) &&
                    matches!(self.link_phase, LinkMenu::Working {..}) {
                    self.fail_multiplayer(&reason, LinkFail::Radio);
                }
            }
            Input::RaAccountConfigured => {
                // A newly authenticated account may start a fresh worker.
                self.ra_signing_out = false;
                self.ensure_ra_service();
            }
            Input::RaPrefetchHash(hash, console) => {
                // In-flight Android SAF scans from the old account must not
                // relaunch native networking during a hot logout.
                if !self.ra_signing_out {
                    self.ensure_ra_service();
                    if let Some(service) = self.ra_service.as_ref() {
                        service.prefetch_rom_hash_for_console(&hash, console);
                    }
                }
            }
            Input::RaNetworkAvailable => {
                if let Some(service) = self.ra_service.as_ref() {
                    service.network_available();
                }
            }
            Input::ReloadVisuals => self.on_reload_visuals(),
            Input::StudioArt { uri, real, logo, kind, name } => self.studio_art(uri, real, logo, kind, name),
            Input::ReloadCartLabel { uri } => if !self.relabel.contains(&uri) { self.relabel.push_back(uri) },
            Input::ShareNetwork(ip, name) => self.share_network(&ip, &name),
            Input::ShareNetworkError(reason) => self.share_network_error(&reason),
            Input::ShareRomReady(path) => self.share_rom_ready(&path),
            Input::ShareImported(uri) => self.share_imported(&uri),
            Input::ShareSaveChoice(choice) => self.share_choice(choice),
            Input::RommCatalog(entries) => self.romm_catalog(entries),
            Input::RommStatus(kind, text) => self.romm_status(kind, text),
            Input::RommLabel(id) => self.romm_label(id),
            Input::RommHeader(entry) => self.romm_header(entry),
            Input::RommProgress(done, total, percent) => self.romm_progress(done, total, percent),
            Input::RommDownloaded(id, ok) => self.romm_downloaded(id, ok),
            Input::GameDeleted(uri, ok) => self.game_deleted(uri, ok),
            Input::RommFilter(filter) => self.romm_filter(filter),
            Input::ExternalClose => self.on_external_close(),
            Input::ExternalReturn => {
                if self.external_pending {
                    self.external_pending = false;
                    self.menu_held = None;
                    // Keep the original Menu and selected row when coming back
                    // from Cart Studio, Apps or the RetroAchievements panel.
                    // The page stays as it is, never faded in again from
                    // nothing (beta21.4: each Shared/Local switch and each
                    // collection's Games page left flashed the page blank).
                }
            }
            Input::AndroidReturn => self.on_android_return(),
            Input::RetroidHome => self.retroid_home(),
            Input::Reset => self.on_reset_input(),
            Input::Suspend if matches!(self.overlay, ShelfOverlay::Multiplayer)
                && self.link_inet.keeps_room_in_background(self.link_phase) => {
                // The host is away sending its room code (WhatsApp, SMS):
                // the relay connection lives on a worker thread, so keep
                // the room and pick up where it is when slot. returns.
                if let Some(session) = self.game.as_mut() {
                    let _ = session.save(true);
                }
                self.buttons = 0;
                AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            Input::Suspend => self.on_suspend(),
            Input::SlotButtonReleased { held } => {
                let down = self.mode_down_at.take().is_some();
                self.mode_last_tap = None;
                self.home_launch_held = false;
                if held && down && self.game.is_some() && !self.exiting_screen {
                    crate::game::log_launch_timing("Exit requested by system long press");
                    self.handle(Input::Exit);
                }
            }
            Input::LidCover(closed, now) => self.on_lid_cover(closed, now),
            Input::LidStep => self.on_lid_step(),
            Input::Exit => self.on_exit_game(),
            Input::UpdateProgress(percent) => {
                if self.update_status == 3 {
                    self.set_download_text(&format!("DOWNLOADING {}%", percent.min(100)));
                }
            }
            Input::UpdateStatus(status, installed, available, automatic) => self.on_update_status(status, installed, available, automatic),
            Input::ShelfStatus(code) => {
                self.shelf_status = if usize::from(code) < SHELF_STATUS_TEXT.len() {
                    code
                } else { 0 };
                if status_has_bar(self.shelf_status) { self.set_scan_progress(0, 0); }
            }
            Input::ScanProgress(done, total) => self.set_scan_progress(done, total),
            Input::GameError { uri, message } => self.on_game_error(uri, message),
            Input::GameReady { uri, path } => {
                // ROM preparation is asynchronous: a previously cancelled cart must
                // never launch after selecting another cartridge.
                if self.awaiting_game && self.inserted
                    && self.requested_uri.as_deref() == Some(uri.as_str())
                {
                    self.awaiting_game = false;
                    self.prepared_rom = Some(path);
                    crate::frame_watch::rom_ready();
                }
            }
            Input::PadKey { device, code, pressed, stick } =>
                self.pad_key(device, code, pressed, stick),
            Input::PadSticks { device, lx, ly, rx, ry } =>
                self.pad_sticks(device, lx, ly, rx, ry),
            Input::Controllers(devices) => self.controllers_changed(devices),
            Input::Touch(action, x, y, ms) => {
                if !self.collection_picker_touch(action,x,y) && !self.collection_edit_touch(action,x,y,ms) {self.touch(action,x,y,ms);}
            },
            Input::Key(code, pressed) => self.key(code, pressed),
        }
    }

}

/// Same finite marquee for the carousel and the closed Rotate cover.
fn finite_title_scroll(travel: f32, t: f32) -> (f32, bool) {
    if travel <= 0.5 { return (0.0, false); }
    const HOLD: f32 = 1.2;
    const PACE: f32 = 40.0;
    const PASSES: f32 = 3.0;
    let run = travel / PACE;
    let pass = HOLD + run + HOLD;
    if t >= PASSES * pass { return (0.0, false); }
    (((t % pass - HOLD) / run).clamp(0.0, 1.0) * travel, true)
}

#[cfg(test)]
#[test]
fn finite_title_scroll_holds_moves_and_stops_after_three_passes() {
    assert_eq!(finite_title_scroll(0.0, 2.0), (0.0, false));
    assert_eq!(finite_title_scroll(80.0, 1.0), (0.0, true));
    assert!((finite_title_scroll(80.0, 2.2).0 - 40.0).abs() < 0.01);
    assert_eq!(finite_title_scroll(80.0, 3.5), (80.0, true));
    assert_eq!(finite_title_scroll(80.0, 4.5), (0.0, true));
    assert_eq!(finite_title_scroll(80.0, 13.3), (0.0, false));
}

/// How far a long text has scrolled, kept in `cell` (see marquee_offset).
fn marquee_shift(cell: &std::cell::Cell<Option<((usize, usize, u32), Instant, Instant)>>,
                 what: (usize, usize), travel: f32) -> f32 {
    {
        if travel <= 0.5 { return 0.0; }
        let now = Instant::now();
        // From its start whenever it comes back into view or changes
        // (another value is another travel): it once picked up where an
        // earlier pass had left off, at its end (Siham 2026-11-15).
        let key = (what.0, what.1, travel.to_bits());
        let since = match cell.get() {
            Some((seen, at, last)) if seen == key
                && now.duration_since(last) < Duration::from_millis(200) => at,
            _ => now,
        };
        cell.set(Some((key, since, now)));
        const HOLD: f32 = 1.2;
        const PACE: f32 = 40.0;
        let run = travel / PACE;
        let t = now.duration_since(since).as_secs_f32() % (HOLD + run + HOLD);
        ((t - HOLD) / run).clamp(0.0, 1.0) * travel
    }
}

impl Engine {

    fn screen_panel(&self) -> bool {
        self.game.is_some() && matches!(self.overlay, ShelfOverlay::PauseScreenSettings { .. })
    }

    fn draw(&mut self, vsync_frame_ns: i64, mut on_pcm_ready: impl FnMut()) {
        if !self.gpu.graphics_ready() { return; }
        self.update_menu_palette();
        // Includes Slot-side input/menu/RA/status preparation in "other_us".
        // The enclosing JNI caller's library gate and later EGL swap remain
        // outside the scope; Kotlin times the broader nativeDrawFrame call.
        let phase_native_started = Instant::now();
        LINK_ACTIVE.store(self.game.as_ref().is_some_and(|game| game.linked()), Ordering::Release);
        self.tick_menu_repeat();
        self.tick_collection_picker();
        self.leaving.retain(|(_, _, at, ..)| at.elapsed().as_secs_f32() < 0.3);
        self.tick_label_fetch();
        self.tick_label_scene();
        self.tick_cart_share();
        if LOOKS_ARRIVED.swap(false, Ordering::AcqRel) {
            self.refresh_custom_overlays();
            let root = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(root, _)| root.clone());
            if let Some(root) = root { self.refresh_player_themes(&root); }
        }
        self.watch_custom_shader();
        self.tick_share_link();
        // Shelves' edit mode on or off: hidden systems' carts come or go.
        let want = self.shelves_grid.edit.is_some();
        if SHOW_HIDDEN_SYSTEMS.swap(want, Ordering::AcqRel) != want && !self.organization.hidden_systems.is_empty() {
            RESHELVE.store(true, Ordering::Release);
        }
        self.tick_long_presses();
        self.tick_collection_edit();
        // A game on screen, no menu or polaroid over it: Android keeps the
        // screen on (MainActivity.keepScreenOn).
        let unpaused = self.game.is_some() && matches!(self.overlay, ShelfOverlay::None)
            && self.polaroids.is_none() && !self.exiting_screen && !self.lid_covered;
        GAME_UNPAUSED.store(unpaused, Ordering::Release);
        if self.game.is_some() || self.inserted ||
            (!matches!(self.overlay, ShelfOverlay::None | ShelfOverlay::Core) && !self.footer_feedback_menu()) {
            SHELF_TOAST_ALLOWED.store(false, Ordering::Release);
            self.shelf_toast = None;
        }
        RA_SURFACE_VISIBLE.store(unpaused || (self.game.is_none() && !self.inserted
            && !self.exiting_screen && !self.lid_covered && self.progress == 0.0
            && matches!(self.overlay, ShelfOverlay::None | ShelfOverlay::Shelves { .. })), Ordering::Release);
        let home_link = self.game.as_ref().is_some_and(|game|
            game.linked() && game.home_netplay());
        HOME_NETPLAY_ACTIVE.store(home_link, Ordering::Release);
        VOLUME_PERCENT.store(i32::from(self.settings.volume.min(100)), Ordering::Release);
        let home_pcm = unpaused && home_link;
        if self.home_pcm_active != home_pcm {
            self.home_pcm_resampler.reset();
            self.home_pcm_active = home_pcm;
        }
        if !unpaused || self.rewind_held { clear_rumble(); }
        let (dim, sleep) = self.settings.rotate_delays();
        ROTATE_DELAYS.store(u32::from(dim) << 16 | u32::from(sleep)
            | u32::from(self.settings.rotate_shelf_cover == 3) << 30
            | 1 << 31, Ordering::Release);
        self.refresh_system_status();
        self.refresh_slot_copy_face();
        let missing_mix = self.advance_missing();
        let wallpaper_at = Instant::now();
        // The current wallpaper remains available. Do not spend a CRT/cart
        // transition uploading an unrelated shelf's wallpaper when the
        // active shelf already has its own. Workers retain queued results.
        let cart_transition = self.exiting_screen || self.eject_hold_remaining > 0.0
            || (self.game.is_none() && (self.inserted || self.progress > 0.0));
        let active_wallpaper_ready = self.shelf_wallpaper_ready.get(self.active).copied().unwrap_or(false);
        if !self.shelves_grid.animating() {
            if !self.poll_wallpaper() && !(cart_transition && active_wallpaper_ready) {
                self.poll_shelf_wallpapers();
            }
        }
        crate::frame_watch::part(crate::frame_watch::PART_WALLPAPER, wallpaper_at.elapsed());
        let before_at = Instant::now();
        self.poll_ra_service();
        if before_at.elapsed().as_millis() > 50 {
            crate::game::log_launch_timing(&format!("RetroAchievements held a frame {}ms",
                before_at.elapsed().as_millis()));
        }
        let now = Instant::now();
        // After an idle gap (the settled shelf draws at 4 Hz) the first frame
        // advances one display frame, not a 50 ms jump: a scroll that wakes
        // the carousel then starts as smoothly as one that continues.
        let elapsed = (now - self.last).as_secs_f32();
        let mut dt = if elapsed > 0.1 && self.game.is_none() { 1.0 / 60.0 }
            else { elapsed.min(0.05) };
        self.last = now;
        // Game Info's time: one add a frame, while the game really runs. A
        // gap (slot. in the background) counts at most a quarter second.
        if GAME_UNPAUSED.load(Ordering::Relaxed) && !self.lid_covered && self.lid_t == 0.0 {
            self.play_time += elapsed.min(0.25);
        }
        let mut cover_with_hold = false;
        {
            let goal = if self.lid_covered { 1.0 } else { 0.0 };
            // From rest (the shelf may have been drawing at 4 Hz) the first
            // step is one display frame; after that real time, so a slow
            // frame does not stretch the animation.
            let at_rest = self.lid_t == 0.0 || self.lid_t == 1.0;
            // The lid's first animated frame, timed on Android's uptime, to
            // set against the lid's key and the display's turn (beta43).
            if at_rest && self.lid_t != goal {
                crate::game::log_launch_timing(&format!("Rotate: [{}] lid animation starts ({})",
                    uptime_ms(), if self.lid_covered { "closing" } else { "opening" }));
            }
            let lid_dt = if at_rest { 1.0 / 60.0 } else { elapsed.min(0.1) };
            let step = lid_dt / LID_ANIMATION_S;
            self.lid_t = if goal > self.lid_t { (self.lid_t + step).min(goal) } else { (self.lid_t - step).max(goal) };
        }
        self.reopen_lid_shelves();

        self.count_game_fps(now);
        self.frame_delay_used_ns = self.frame_delay_wanted(vsync_frame_ns);
        if let Some(delay) = self.frame_delay_used_ns {
            let wait = (vsync_frame_ns + delay - crate::ra_sync::monotonic_ns()).min(delay);
            if wait > 0 { std::thread::sleep(Duration::from_nanos(wait as u64)); }
        }
        let events: Vec<Input> = INPUT
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .drain(..)
            .collect();
        // Before onPause's Reset among them (bridge::EXTERNAL_BEGIN).
        if bridge::EXTERNAL_BEGIN.swap(false, Ordering::AcqRel) { self.external_pending = true; }
        for event in events {
            self.handle(event);
        }
        self.publish_menu_keys();
        self.poll_multiplayer();
        if self.picker.is_some_and(|p| p.finished(self.born.elapsed().as_millis() as u64)) {
            self.picker = None;
            self.overlay = ShelfOverlay::None;
        }
        self.tick_disc_picker(dt);
        self.settle_studio_flight();
        self.touch_tick();
        self.shelves_glide();
        if let Some(at) = self.picker_auto_seat {
            let now = self.born.elapsed().as_millis() as u64;
            if !matches!(self.overlay, ShelfOverlay::Core) || self.picker.is_none_or(|p| p.closing()) {
                self.picker_auto_seat = None;
            } else if now >= at {
                self.picker_auto_seat = None;
                self.seat_core_picker();
            }
        }
        if self.menu_reveal_at.is_some_and(|at| Instant::now() >= at) {
            self.menu_reveal_at = None;
            self.menu_seen = 0; // the menu's own fade-in, now
        }
        if !matches!(self.overlay, ShelfOverlay::GameMenu { .. }) { self.menu_reveal_at = None; }
        // slot. original: the slot rises with the in-game menu and slides
        // back down as the game resumes, over a power-on's 220 ms.
        if self.game.is_none() || matches!(self.overlay, ShelfOverlay::States | ShelfOverlay::Multiplayer) {
            self.footer = 0.0;
            self.screen_closing = false;
            self.screen_direct = false;
        } else {
            let step = dt / SCREEN_POWER_ON_S;
            self.footer = if self.screen_panel() && !self.screen_closing { (self.footer + step).min(1.0) }
                else { (self.footer - step).max(0.0) };
            // Leaving the Screen page: once the slot is down, Settings (or
            // the game, when its hotkey opened it).
            if self.screen_closing && self.footer <= 0.0 {
                self.screen_closing = false;
                if self.screen_panel() {
                    self.overlay = if self.screen_direct { ShelfOverlay::None }
                        else { ShelfOverlay::PauseSettings { row: 0 } };
                }
            }
            if !self.screen_panel() { self.screen_direct = false; self.screen_hotkey_held = false; }
        }
        // Multiplayer's LAN / WAN knob slides over 220 ms, as the slot.
        {
            let wan = if self.link_inet.internet || self.link_inet.entry.is_some() { 1.0 } else { 0.0 };
            if matches!(self.overlay, ShelfOverlay::Multiplayer) {
                let step = dt / SCREEN_POWER_ON_S;
                self.net_switch_t = if wan > self.net_switch_t { (self.net_switch_t + step).min(wan) }
                    else { (self.net_switch_t - step).max(wan) };
            } else {
                self.net_switch_t = wan;
            }
        }
        let menus_at = Instant::now();
        {
            use crate::frame_watch::{span, SPAN_MENU_CONTROLS, SPAN_MENU_LIBRARY, SPAN_MENU_LOOK, SPAN_MENU_ROMM, SPAN_MENU_STUDIO};
            let at = Instant::now();
            self.prepare_controls();
            self.prepare_cart_share();
            span(SPAN_MENU_CONTROLS, at.elapsed());
            let at = Instant::now();
            self.prepare_menu_look();
            span(SPAN_MENU_LOOK, at.elapsed());
            let at = Instant::now();
            self.prepare_cart_studio();
            span(SPAN_MENU_STUDIO, at.elapsed());
            let at = Instant::now();
            self.prepare_cart_library();
            self.prepare_apps();
            span(SPAN_MENU_LIBRARY, at.elapsed());
            let at = Instant::now();
            self.prepare_romm();
            span(SPAN_MENU_ROMM, at.elapsed());
        }
        crate::frame_watch::span(crate::frame_watch::SPAN_MENUS, menus_at.elapsed());
        // Update full-screen menus and spring-smooth the selection bar.
        // Keep animation entirely in rendering: never delay controller input.
        let (kind, selected, count) = match self.overlay {
            ShelfOverlay::Menu { row } => (1u8, row, 6usize),
            ShelfOverlay::Library { row } => (2u8, row, LIBRARY_ROWS.len()),
            ShelfOverlay::SavesStates { row } => (33u8, row, SAVES_ROWS.len()),
            ShelfOverlay::GameMenu { row } => (3u8, row, self.game_menu_rows().len()),
            ShelfOverlay::PauseSettings { row } => (13u8, row, self.pause_settings_rows().len()),
            ShelfOverlay::PauseScreenSettings { row } =>
                (14u8, row, self.pause_screen_page_rows().len()),
            ShelfOverlay::PauseGameplaySettings { row } => (15u8, row, self.pause_gameplay().1.len()),
            ShelfOverlay::Multiplayer => (11u8, 0, 0usize),
            ShelfOverlay::Settings { row } => (4u8, row, settings_rows().len()),
            ShelfOverlay::ControlsSettings { .. } | ShelfOverlay::ControlsPort { .. }
            | ShelfOverlay::LayoutPorts { .. } | ShelfOverlay::LayoutPort { .. }
            | ShelfOverlay::Hotkeys { .. } | ShelfOverlay::Cheats { .. }
            | ShelfOverlay::Organizer { .. } =>
                self.controls_cursor().unwrap_or((0, 0, 0)),
            ShelfOverlay::GeneralSettings { row } =>
                (12u8, row, self.general_rows().len()),
            ShelfOverlay::About { row } => (17u8, row, 2usize),
            ShelfOverlay::InterfaceSettings { row } => (10u8, row, interface_rows().0.len()),
            ShelfOverlay::RotateSettings { row } => (18u8, row, ROTATE_ROWS.len()),
            ShelfOverlay::WallpaperSettings { row } => (19u8, row, self.wallpaper_rows().0.len()),
            ShelfOverlay::EmulationSettings { row } => (8u8, row, 3usize),
            ShelfOverlay::PauseEmulationSettings { row } =>
                (9u8, row, self.pause_emulation_rows().len()),
            ShelfOverlay::ScreenSettings { row } => {
                let count=self.shelf_systems().len();
                (5u8,row.min(count.saturating_sub(1)),count)
            },
            ShelfOverlay::ScreenSystemSettings { platform,row } =>
                (16u8,row,self.page_rows(platform).len()),
            ShelfOverlay::GameplaySettings { row } => (6u8, row, GAMEPLAY_KEYS.len()),
            ShelfOverlay::CartStudio => (30u8, 0, 0),
            ShelfOverlay::CartLibrary => (31u8, 0, 0),
            ShelfOverlay::Apps => (34u8, 0, 0),
            ShelfOverlay::Romm => (32u8, 0, 0),
            _ => (0, 0, 0),
        };
        // A page of more than six rows shows six and slides its list: the
        // bar moves freely inside them, and the list follows it only once it
        // comes within a row of an edge. The bar's place is in the list's
        // own frame, so both glide together.
        let row_top = |engine: &Self| if kind == 17 { about_row_top() }
            else { engine.menu_rows_top(count.min(engine.visible_rows())) };
        if kind != self.menu_seen {
            self.menu_seen = kind;
            self.menu_opened = now;
            self.menu_scroll_top = crate::controls::scroll_follow_in(0, selected, count, self.visible_rows());
            self.menu_scroll_y = self.menu_scroll_top as f32 * QUICK_PITCH;
            if count > 0 {
                self.menu_cursor_y = row_top(self) + selected as f32 * QUICK_PITCH;
            }
        } else if count > 0 {
            self.menu_scroll_top = crate::controls::scroll_follow_in(self.menu_scroll_top, selected, count, self.visible_rows());
            let goal = row_top(self) + selected as f32 * QUICK_PITCH;
            let response = 1.0 - (-dt * 24.0).exp();
            self.menu_cursor_y += (goal - self.menu_cursor_y) * response;
            self.menu_scroll_y += (self.menu_scroll_top as f32 * QUICK_PITCH - self.menu_scroll_y) * response;
        }

        self.step_android_screen(dt);
        self.refresh_android_home_face();
        self.refresh_disc_swap_face();
        // Upstream CRT: 160ms extinction, 350ms black hold, 450ms ejection.
        // Do not move the cart during screen power-off or the blank hold.
        if self.exiting_screen || self.eject_hold_remaining > 0.0 {
            if self.exiting_screen {
                self.screen_power = (self.screen_power - dt / SCREEN_POWER_OFF_S).max(0.0);
            } else {
                self.eject_hold_remaining = (self.eject_hold_remaining - dt).max(0.0);
            }
            self.gpu.set_screen_power(self.screen_power);
            if !self.exiting_screen && self.game.is_none() {
                // Keep the GPU on the shelf's workload through the black hold:
                // a frozen (dt = 0) shelf frame is drawn over the hold picture
                // at 1/255 opacity, so its textures are really sampled (an
                // occluded draw would be culled) and the GPU clock stays up.
                cover_with_hold = true;
                dt = 0.0;
            } else {
                let mut commands = Vec::new();
                self.push_hold_scene(&mut commands);
                self.gpu.fit(self.size);
                self.gpu.begin_frame();
                self.gpu.draw_list(&commands);
                self.gpu.end_frame(self.size);
                if self.screen_power <= 0.0 { self.exiting_screen = false; }
                return;
            }
        }
        if self.game.is_some() {
            self.screen_power = (self.screen_power + dt / SCREEN_POWER_ON_S).min(1.0);
            self.gpu.set_screen_power(self.screen_power);
        }
        // Holding physical MENU saves, ejects, and returns to shelf without
        // requiring a second keypress or sending MENU to libretro.
        if self.game.is_some()
            && self.mode_down_at.is_some_and(|t| t.elapsed().as_millis() >= 650)
        {
            self.mode_down_at = None;
            crate::game::log_launch_timing(&format!(
                "Exit requested by held MODE key (rewind_held={})", self.rewind_held));
            self.handle(Input::Exit);
        }

        // A long A press skips loading the auto-save state, but preserves SRAM.
        // At least 400ms must pass before treating a held A as a fresh launch.
        if let Some(when) = self.a_down_at {
            if when.elapsed().as_millis() >= 400 {
                self.fresh_launch = true;
                self.a_down_at = None;
            }
        }
        self.open_core_during_insert();
        if self.step_android_lid() { return; }
        if self.game.is_some() && (self.lid_covered || self.lid_t > 0.0) {
            // RG Rotate closed: the game waits under its cover. No libretro
            // frame, so no audio either, until the lid is open again.
            if let Some(game) = self.game.as_mut() { game.set_link_paused(true); }
            self.game_accum = 0.0;
            self.draw_lid_game();
            return;
        }
        if self.game.is_some() && matches!(self.overlay, ShelfOverlay::States) {
            // Polaroids are a full-screen, paused overlay. Render once per
            // display frame (not from a key event) and never advance libretro
            // or enqueue audio while browsing saved states.
            self.game_accum = 0.0;
            let mut commands = Vec::new();
            if let Some(p) = self.polaroids.as_mut() {
                p.set_undo(self.game.as_ref()
                    .is_some_and(|game| game.undo_available())
                    .then_some("undo"));
                p.draw(None, Printed::default(), None, Printed::default(), &mut commands);
            }
            self.gpu.fit(self.size);
            self.gpu.begin_frame();
            self.gpu.draw_list(&commands);
            self.gpu.end_frame(self.size);
            return;
        }
        if self.game.is_some() && matches!(self.overlay,
            ShelfOverlay::GameMenu { .. } | ShelfOverlay::Multiplayer |
            ShelfOverlay::PauseSettings { .. } | ShelfOverlay::PauseScreenSettings { .. } |
            ShelfOverlay::PauseGameplaySettings { .. } | ShelfOverlay::PauseEmulationSettings { .. } |
            ShelfOverlay::LayoutPorts { game: true, .. } | ShelfOverlay::LayoutPort { game: true, .. } |
            ShelfOverlay::Cheats { .. }) {
            // Coordinate the pause with the remote game. Without this
            // the other Cable peer times out and gpSP RFU can drift.
            if let Some(game) = self.game.as_mut() { game.set_link_paused(true); }
            // No libretro frames are evaluated while a native overlay is
            // visible. Poll transport atomics here as well; otherwise a remote
            // End Link or a broken socket is invisible until the local player
            // closes the menu, potentially leaving a permanent "Linked" UI.
            if let Some(fault) = self.game.as_ref().and_then(GameSession::link_fault) {
                self.peer_link_stopped(fault);
            }
            self.game_accum = 0.0;
            // The paused game as it plays: under its overlay, which the
            // Screen page changes live.
            let bezel = self.game_bezel();
            let mut commands = vec![Draw::Game];
            if let Some((tex,[x,y,w,h])) = bezel {
                commands.push(Draw::Tex { x,y,w,h,tex,alpha:1.0 });
            }
            if let Some(session) = self.game.as_ref().filter(|s| s.core_kind() == Core::PokeDaisy) {
                self.pokedaisy_hud.draw(self.gpu.game_rect(), session.frame_size(), &mut commands);
            }
            self.draw_overlay(&mut commands);
            // The original Slot app draws the HUD AFTER draw_game_menu()
            // (app.rs), including during its Linked animation. The four
            // cyan/purple chain badges are already loaded into our Hud but
            // used to disappear behind the Multiplayer overlay because we
            // skipped this final HUD pass. Keep the exact upstream z-order.
            // The Screen page shows the game, and its toasts (Integer,
            // Original Ratio, Stretch) at the top as in game.
            if matches!(self.overlay, ShelfOverlay::Multiplayer) || self.screen_panel() {
                self.hud.draw(self.born.elapsed().as_millis() as u64, &mut commands);
            }
            self.draw_ra_popup(&mut commands);
            self.gpu.fit(self.size);
            self.gpu.begin_frame();
            self.gpu.draw_list(&commands);
            self.gpu.end_frame(self.size);
            return;
        }
        if self.game.is_some() && self.select_down_at.is_some_and(
            |at| at.elapsed().as_millis() >= SELECT_CHORD_MS)
            && !self.select_chorded && !self.select_forwarded
        {
            self.select_forwarded = true;
            self.buttons |= ButtonMask::SELECT;
        }
        let profile = self.current_emulation();
        // Only a game draws its bezel: fitting one on the shelf, each time
        // the selected cart's system changed, held a shelf switch ~200ms on
        // the KONKR (beta41 bench); the game's first frame fits it.
        let bezel = if self.game.is_some() { self.game_bezel() } else { None }; // resolved before mutably borrowing GameSession
        let cart_platform=self.current_cart_platform();
        let live=self.live_game_options(); // Copy, zero allocations on 60/120Hz callback
        FF_AUDIO_ENABLED.store(live.ff_sound,Ordering::Release);
        if live.ff_speed == 0 && (self.ff_held || self.ff_latched) {
            // Fast Forward was set to Off while held or latched: a 0x
            // multiplier would freeze the game, so drop back to 1x.
            self.ff_held = false;
            self.ff_latched = false;
            AUDIO_SPEED_PERMILLE.store(1000, Ordering::Release);
            self.hud.set_ff(FfState::Off);
        }
        // Android's frame callback switches GLSurfaceView to Choreographer
        // frame requests while a solo game runs (RetroArch pacing). No engine
        // work or GL resource ownership ever leaves the GL render thread.
        // Linked sessions keep continuous rendering and wall-clock pacing.
        let solo = self.game.as_ref().is_some_and(|session| !session.linked());
        DISPLAY_SYNC.store(solo, Ordering::Release);
        RA_SWAP_LOOP.store(solo && !profile.responsive_loop, Ordering::Release);
        // Grab clear-cart textures before borrowing the mutable emulator
        // session. They are used only for the 220ms CRT start transition.
        let (transition_back, transition_front) = self.clear_layers();
        let a12_native_started = Instant::now();
        let mut frame_phases = crate::frame_phases::FramePhaseSample::default();
        self.apply_layouts(live.turbo);
        let blending = self.game_blending(cart_platform);
        if let Some(game) = self.game.as_mut() { game.set_frame_blending(blending); }
        let dither = cart_platform == Platform::Md && self.game_dither();
        if self.tilt_on {
            let [x, y] = self.tilt.step(slot_retro::sensors::gravity());
            self.gpu.set_light(x, y);
        }
        // The slot sliding back down over the game just resumed.
        let mut footer_draws = Vec::new();
        self.draw_game_footer(&mut footer_draws);
        // Read before the session's borrow: the low battery sign (#87).
        let mut low_battery = Vec::new();
        self.push_low_battery(&mut low_battery);
        // PokeDaisy's view and menu as this frame leaves them.
        let mut pd_view_seen = None;
        let mut pd_menu_now = self.pokedaisy_menu;
        if let Some(session) = self.game.as_mut() {
            // Resume only after the remote has also left its pause menu;
            // LinkPlay::frame holds either core while peer_paused is true.
            session.set_link_paused(false);
            session.set_throttle(if self.rewind_held { slot_retro::Throttle::Rewinding }
                else if self.ff_held || self.ff_latched { slot_retro::Throttle::FastForward }
                else { slot_retro::Throttle::Normal });
            // In-game HUD replaces the shelf chrome; never let the upper
            // Android indicators remain visible on the first game frame.
            SHELF_INDICATOR_FLAGS.store(0, Ordering::Release);
            let mut stepped = 0;
            let mut peer_fault = None;
            // RETROARCH mode runs Run-Ahead as RetroArch's Preemptive Frames.
            let mut preemptive = false;
            if self.rewind_held {
                self.ra_clock.reset();
                self.ra_sync_steps.reset();
                // Rewind is mutually exclusive with forward libretro frames.
                // Restore up to 3 historical snapshots per render frame and
                // never pass rewound audio into the normal AudioTrack.
                self.game_accum = 0.0;
                // At 1x this restores 10 snapshots/s; at 2x (upstream feel)
                // 20/s; at 5x, 50/s. Native Slot replays ~60 of its 30
                // captures per second. Each restored state
                // refreshes just one video frame, with no forward PCM or
                // speculative Run-Ahead; keep bounded work per callback.
                let rewind_period = crate::settings::rewind_step_seconds(live.rewind_speed);
                self.rewind_accum = (self.rewind_accum + dt).min(0.30);
                while self.rewind_accum >= rewind_period && stepped < 3 {
                    self.rewind_accum -= rewind_period;
                    let rewind_started = Instant::now();
                    let rewound = session.rewind_step();
                    frame_phases.rewind_work_us = frame_phases.rewind_work_us
                        .saturating_add(rewind_started.elapsed().as_micros() as u64);
                    if !rewound {
                        self.rewind_accum = 0.0;
                        break;
                    }
                    stepped += 1;
                }
                AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
                self.hud.show(HudKind::Rewind, session.rewind_fill(), false,
                    self.born.elapsed().as_millis() as u64);
            } else {
                // Original Slot offers 2/3/4/6x, independent of display Hz.
                let fast = self.ff_held || self.ff_latched;
                // MAX: as many frames as fit in most of one refresh, leaving
                // the rest to draw and to read the keys (Siham 2026-11-11).
                let ff_max = fast && live.ff_speed == crate::settings::FF_MAX;
                let ff_max_until = Instant::now() + Duration::from_micros(FF_MAX_BUDGET_US);
                let multiplier = if fast { f64::from(live.ff_speed) } else { 1.0 };
                let period = 1.0 / session.fps;
                // RETROARCH: the display refresh clocks the core whenever the
                // panel is within RetroArch's 5% timing skew of the core rate.
                // Audio is always resampled to 48kHz in solo play (also while
                // fast-forwarding) so the AudioTrack is never rebuilt.
                let ra_sync = !session.linked();
                let display_hz = f64::from(DISPLAY_REFRESH_MILLIHZ.load(Ordering::Acquire)) / 1000.0;
                let ra_display_clocked = ra_sync && !fast
                    && crate::ra_sync::display_can_clock_core(display_hz, session.fps);
                // Fast Forward at 2/3/4/6x on a panel at the core's rate:
                // exactly that many frames each refresh, never a catch-up
                // burst (3.2.1-beta4: GBA at 3x on the RG Rotate was emulated
                // at full speed but shown at 20 fps, up to 12 frames between
                // two pictures). A device too slow for the speed runs a little
                // slower instead of jerking.
                let ff_clocked = ra_sync && fast && !ff_max
                    && crate::ra_sync::display_can_clock_core(display_hz, session.fps);
                let wanted_rate = if ra_sync { crate::ra_sync::OUTPUT_RATE } else { session.sample_rate };
                let current_rate = SAMPLE_RATE.load(Ordering::Acquire);
                if current_rate != 0 && current_rate != wanted_rate {
                    // Mode switched mid-game: never play PCM at the wrong rate.
                    SAMPLE_RATE.store(wanted_rate, Ordering::Release);
                    AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    AUDIO_OUT_QUEUED_FRAMES.store(0, Ordering::Release);
                    self.ra_resampler.reset();
                }
                let home_pcm_control = self.home_pcm_active && !fast;
                let ra_ratio = if ra_sync {
                    let core_rate = f64::from(session.sample_rate);
                    let base = if ra_display_clocked {
                        crate::ra_sync::base_ratio(core_rate, session.fps,
                            self.ra_sync_steps.display_hz(display_hz))
                    } else { f64::from(crate::ra_sync::OUTPUT_RATE) / core_rate };
                    self.ra_adjust = if fast { 1.0 } else {
                        let fifo_frames = AUDIO.lock().unwrap_or_else(|e| e.into_inner()).len() / 2;
                        let track = AUDIO_OUT_QUEUED_FRAMES.load(Ordering::Acquire).max(0) as usize;
                        let capacity = AUDIO_OUT_CAPACITY_FRAMES.load(Ordering::Acquire).max(0) as usize;
                        crate::ra_sync::rate_control_adjust(fifo_frames + track, capacity)
                    };
                    base * self.ra_adjust
                } else {
                    self.ra_resampler.reset();
                    self.ra_adjust = if home_pcm_control {
                        let fifo_frames = AUDIO.lock().unwrap_or_else(|e| e.into_inner()).len() / 2;
                        let track = AUDIO_OUT_QUEUED_FRAMES.load(Ordering::Acquire).max(0) as usize;
                        let capacity = AUDIO_OUT_CAPACITY_FRAMES.load(Ordering::Acquire).max(0) as usize;
                        crate::ra_sync::home_netplay_audio_adjust(fifo_frames + track, capacity, session.sample_rate)
                    } else { 1.0 };
                    self.ra_adjust
                };
                // When the panel cannot clock the core, accumulate UI VSync
                // time instead of GL wall time (RA CLOCK).
                let ra_clock = ra_sync && !ra_display_clocked && !fast;
                let ra_elapsed = if ra_clock {
                    self.ra_clock.sample(vsync_frame_ns, f64::from(dt))
                } else {
                    self.ra_clock.reset();
                    f64::from(dt)
                };
                // Preemptive Frames: only real frames are shown, and the core
                // rolls back and replays only when the buttons change.
                preemptive = ra_sync && !fast;
                session.set_preemptive_frames(
                    if preemptive { profile.run_ahead_frames } else { 0 });
                // A11: this is the *same* double-GBA lockstep on both ends,
                // even for equal ROMs. One late packet must not make gameplay
                // and audio permanently lose an emulated frame. Restrict
                // recovery to mGBA Cable; gpSP and solo retain their policy.
                let mgba_cable_pacing = session.linked()
                    && session.core_kind() == Core::Mgba && !fast
                    && MGBA_CABLE_RECOVERY.load(Ordering::Acquire);
                // Linked home games do not use ra_display_clocked: that
                // path explicitly excludes every linked session. Keep bounded
                // native-rate debt here instead (never predict remote input).
                let home_netplay_pacing = session.linked() && session.home_netplay() && !fast;
                if ra_display_clocked {
                    // No fractional debt: run exactly the refreshes that elapsed.
                    let refreshes = if RA_SWAP_LOOP.load(Ordering::Acquire) {
                        self.ra_sync_steps.swap_paced_steps(vsync_frame_ns, display_hz)
                    } else {
                        self.ra_sync_steps.steps(vsync_frame_ns, display_hz)
                    };
                    self.game_accum = period * refreshes as f64;
                } else if home_netplay_pacing {
                    self.ra_sync_steps.reset();
                    self.game_accum = crate::settings::frame_debt_home_netplay(
                        self.game_accum, f64::from(dt), period);
                } else if mgba_cable_pacing {
                    self.ra_sync_steps.reset();
                    self.game_accum = crate::settings::frame_debt_mgba_cable(
                        self.game_accum, f64::from(dt), period);
                } else if ff_max {
                    self.game_accum = period * FF_MAX_FRAMES as f64;
                } else if ff_clocked {
                    self.game_accum = period * multiplier;
                } else if ra_clock {
                    self.game_accum = crate::settings::frame_debt_ra_clock(
                        self.game_accum, ra_elapsed, multiplier, period);
                } else {
                    self.game_accum = crate::settings::frame_debt(
                        self.game_accum, f64::from(dt), multiplier, fast);
                    // Other panels' Fast Forward: at most one frame more than
                    // the speed of debt, so it never piles up into bursts.
                    if fast { self.game_accum = self.game_accum.min(period * (multiplier + 1.0)); }
                }
                // RA CLOCK commits strictly one frame per callback: two-frame
                // catch-up measured worse motion and controls on the KONKR.
                let frame_limit = if ra_display_clocked || mgba_cable_pacing || home_netplay_pacing { 2 }
                    else if ff_max { FF_MAX_FRAMES }
                    else if ff_clocked { usize::from(live.ff_speed) }
                    else if fast { usize::from(live.ff_speed) + 1 }
                    else if ra_clock { crate::ra_sync::ra_clock_frame_limit(display_hz, session.fps) }
                    else { 4 };
                // A13.1: revert the experimental second-frame budget.
                // Real-world A13 KONKR/AVD tests suffered repeated Link
                // wait_peer stalls and severe AudioTrack starvation.
                // A12's A11 bounded-debt/2-frame policy was smoother.
                while self.game_accum >= period && stepped < frame_limit {
                    // Cable lockstep must not consume emulation time while
                    // the remote frame has not arrived. NEVER invent a solo
                    // frame or perform speculative Run-Ahead on a held link.
                    session.set_port2(self.buttons2);
                    let menu_open = !matches!(self.overlay, ShelfOverlay::None);
                    session.set_sticks(0, if menu_open { [0; 4] } else { self.sticks[0] });
                    session.set_sticks(1, if menu_open { [0; 4] } else { self.sticks[1] });
                    let advanced = session.advance(self.buttons, live.turbo,
                        live.rewind && !session.linked());
                    let timing = session.last_step_timings();
                    frame_phases.core_us = frame_phases.core_us
                        .saturating_add(timing.core_us);
                    frame_phases.rewind_work_us = frame_phases.rewind_work_us
                        .saturating_add(timing.rewind_work_us);
                    frame_phases.periodic_battery_us = frame_phases.periodic_battery_us
                        .saturating_add(timing.periodic_battery_us);
                    if !advanced {
                        // A waiting frame is not an emulated frame. Home
                        // multiplayer retains bounded native-rate debt; mGBA
                        // Cable retains its existing recovery policy.
                        self.game_accum = if home_netplay_pacing && session.link_fault().is_none() {
                            // A frame waited to fall back in step with the
                            // other console: its time is given up.
                            if session.take_link_balance_wait() {
                                (self.game_accum - period).clamp(0.0, period * 3.0)
                            } else { self.game_accum.min(period * 3.0) }
                        } else if mgba_cable_pacing && session.link_fault().is_none() {
                            if session.take_link_balance_wait() {
                                (self.game_accum - period).clamp(0.0, period * 2.0)
                            } else { self.game_accum.min(period * 2.0) }
                        } else { 0.0 };
                        if let Some(fault) = session.link_fault() {
                            // Release the session borrow after its last frame, then recover.
                            peer_fault = Some(fault);
                        } else if session.linked() && !fast {
                            // The other console is late: rather than let the
                            // sound run dry (a click), the last frame's sound
                            // fades out, only when the queue is nearly empty.
                            self.link_waits += 1;
                            let mut audio = AUDIO.lock().unwrap_or_else(|e| e.into_inner());
                            if audio.len() < self.link_audio_tail.len() {
                                let mut fill = Vec::with_capacity(self.link_audio_tail.len());
                                crate::audio_pcm::wait_fill(&self.link_audio_tail, self.link_waits, &mut fill);
                                if !fill.is_empty() {
                                    crate::audio_pcm::enqueue_pcm_bounded(&mut audio, &fill, 96_000);
                                    drop(audio);
                                    on_pcm_ready();
                                }
                            }
                        }
                        break;
                    }
                    if self.link_waits > 0 {
                        crate::game::log_launch_timing(&format!(
                            "Link wait: {} frames, sound faded over {}", self.link_waits,
                            self.link_waits.min(crate::audio_pcm::WAIT_FILL_FRAMES)));
                        self.link_waits = 0;
                    }
                    // This frame read every pending press: apply held releases.
                    self.unseen_presses = 0;
                    self.buttons &= !self.held_releases;
                    self.held_releases = 0;
                    self.unseen2 = 0;
                    self.buttons2 &= !self.held_releases2;
                    self.held_releases2 = 0;
                    self.perf_emulated = self.perf_emulated.saturating_add(1);
                    frame_phases.core_steps = frame_phases.core_steps.saturating_add(1);
                    self.game_accum -= period;
                    stepped += 1;
                    if ff_max && Instant::now() >= ff_max_until { self.game_accum = 0.0; }
                    let samples = session.take_audio();
                    let queue_pcm = (!fast || (live.ff_sound &&
                        FF_AUDIO_SUPPORTED.load(Ordering::Acquire)))
                        && !samples.is_empty();
                    if queue_pcm {
                        // Only the committed timeline's PCM is forwarded.
                        // Drop AUDIO's lock before waking its Java writer;
                        // speculative Run-Ahead MUST never supply audio.
                        {
                            let mut audio = AUDIO.lock().unwrap_or_else(|e| e.into_inner());
                            // Extracted, host-tested copy of the beta8 FIFO
                            // policy. The observed dropped-old count never
                            // changes ordering, capacity or playback timing.
                            let pcm: &[i16] = if ra_sync {
                                self.ra_resampled.clear();
                                self.ra_resampler.process(&samples, ra_ratio, &mut self.ra_resampled);
                                &self.ra_resampled
                            } else if home_pcm_control {
                                self.ra_resampled.clear();
                                self.home_pcm_resampler.process(&samples, ra_ratio, &mut self.ra_resampled);
                                &self.ra_resampled
                            } else { &samples };
                            // RETROARCH keeps at most one output buffer
                            // waiting here, so audio can never lag the picture
                            // by more than that even if production runs fast.
                            let limit = if ra_sync && !fast {
                                crate::ra_sync::fifo_limit_shorts(
                                    AUDIO_OUT_CAPACITY_FRAMES.load(Ordering::Acquire).max(0) as usize)
                            } else { 96_000 };
                            if session.linked() {
                                self.link_audio_tail.clear();
                                self.link_audio_tail.extend_from_slice(pcm);
                            }
                            let dropped = crate::audio_pcm::enqueue_pcm_bounded(
                                &mut audio, pcm, limit);
                            if dropped > 0 {
                                AUDIO_FIFO_OVERFLOW_EVENTS.fetch_add(1, Ordering::Relaxed);
                                AUDIO_FIFO_DROPPED_SHORTS.fetch_add(dropped as u64, Ordering::Relaxed);
                            }
                        }
                        // The Android notification otherwise happens only
                        // AFTER speculation + GLES. Wake AudioTrack as soon
                        // as committed PCM exists, so its writer can run
                        // during speculation.
                        if (ra_sync || home_netplay_pacing) && !fast { on_pcm_ready(); }
                    }
                    // The only consumer has already queued/muted these samples.
                    // Retain its Vec allocation for the next committed frame.
                    // No changes to packet contents, audio scheduling or
                    // speculative Run-Ahead frame ordering.
                    session.recycle_audio(samples);
                }
                // Solo display-clocked play and MAX start afresh. Linked
                // home games carry their bounded debt to the next callback.
                if ra_display_clocked || ff_max { self.game_accum = 0.0; }
            }
            session.drive_core_runahead(if self.rewind_held || self.ff_held || self.ff_latched { 0 }
                else { profile.run_ahead_frames });
            if stepped > 0 && !self.rewind_held && !self.ff_held && !self.ff_latched
                && profile.run_ahead_frames > 0 && !preemptive {
                // The normal frames and their audio are already consumed.
                // Predicted video never advances the real saved/RA timeline.
                let speculation_started = Instant::now();
                session.set_port2(self.buttons2);
                session.prepare_runahead(self.buttons, live.turbo,
                    profile.run_ahead_frames);
                frame_phases.speculative_us = speculation_started.elapsed().as_micros() as u64;
            }
            // Run-Ahead or Preemptive Frames may have quarantined the session.
            if session.runahead_rollback_failed() {
                // A partially restored speculative core must never tick
                // or reach any periodic/manual/eject save path. Stop audio
                // and force a visible, retryable unsaved-exit warning.
                self.game_accum = 0.0;
                self.rewind_held = false;
                self.ff_held = false;
                self.ff_latched = false;
                clear_rumble();
                PLAYING.store(false, Ordering::Release);
                AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
                self.overlay = ShelfOverlay::GameMenu { row: 0 };
                set_message("Save protected. Eject twice to quit.".into());
            }
            match stepped {
                0 => self.perf_step0 = self.perf_step0.saturating_add(1),
                1 => self.perf_step1 = self.perf_step1.saturating_add(1),
                _ => self.perf_step_multi = self.perf_step_multi.saturating_add(1),
            }
            if stepped > 1 {
                self.perf_catchup = self.perf_catchup.saturating_add(1);
            }
            if stepped > 0 {
                if self.select_tap_frames > 0 {
                    self.select_tap_frames = self.select_tap_frames.saturating_sub(stepped as u8);
                    if self.select_tap_frames == 0 { self.buttons &= !ButtonMask::SELECT; }
                }
                let upload_started = Instant::now();
                if session.frame_size() == (slot_retro::GBA_W, slot_retro::GBA_H)
                    && session.display_aspect() <= 0.0 {
                    self.gpu.upload_game(session.frame());
                } else {
                    // Home consoles: the frame at its own size, fitted at
                    // the aspect the core reports (it may change mid-game).
                    // NES, SNES and Mega Drive Frame Blending: mixed here,
                    // before any shader draws the picture.
                    let size = session.frame_size();
                    let picture = self.frame_blend.apply(session.slot_blending(), session.frame(), size);
                    let picture = if dither { self.dither_blend.apply(picture, size) } else { picture };
                    self.gpu.upload_game_sized(picture, size);
                    let square = video_mode::square_game(cart_platform, panel_size(),
                        session.square_listed());
                    self.gpu.set_game_fit(if session.core_kind() == Core::PokeDaisy {
                        video_mode::pokedaisy_fit(self.pokedaisy_view, cart_platform, self.video_mode, size)
                    } else {
                        video_mode::home_fit(cart_platform, self.video_mode,
                            session.display_aspect(), session.frame_size(), square)
                    });
                }
                if let Some(hud) = session.take_pokedaisy_hud() {
                    self.pokedaisy_hud.update(&mut self.gpu, hud);
                }
                pd_view_seen = session.take_pokedaisy_view();
                pd_menu_now = session.pokedaisy_menu();
                frame_phases.gpu_upload_us = upload_started.elapsed().as_micros() as u64;
                let peak = session.take_rumble_peak();
                if live.rumble && !self.rewind_held && GAME_UNPAUSED.load(Ordering::Acquire) {
                    RUMBLE_PEAK.fetch_max(scale_rumble(peak, live.rumble_level), Ordering::AcqRel);
                    RUMBLE_STRENGTH.store(scale_rumble(session.rumble_strength(), live.rumble_level), Ordering::Release);
                } else { clear_rumble(); }
            }
            // CPU wall time issuing the GL draw work. This is NOT asynchronous
            // GPU execution and excludes Android's later eglSwapBuffers.
            let submit_started = Instant::now();
            self.gpu.fit(self.size);
            self.gpu.begin_frame();
            frame_phases.submit_setup_us = submit_started.elapsed().as_micros() as u64;
            let build_started = Instant::now();
            let mut commands = Vec::new();
            if self.screen_power < 1.0 {
                // PSX already faded to black after its seated disc spin-up:
                // open the game screen cleanly out of black.
                if cart_platform == Platform::Psx {
                    commands.push(Draw::Rect {
                        x: 0.0, y: 0.0, w: out_w() as f32, h: OUT_H as f32,
                        colour: [0.0, 0.0, 0.0, 1.0],
                    });
                    commands.push(Draw::Game);
                } else {
                    // Native Slot v1.7 draws the seated cart and slot behind the
                    // CRT picture while the LCD grows to full width (220ms).
                    // We use the existing GamePass screen-power shader, without
                    // adding a separate full-screen fade or extra libretro frames.
                    let shelf = &self.shelves[self.active];
                    if let Some(cart) = shelf.carts.get(shelf.index) {
                        let (rest, scale) = shelf.selected_at();
                        slot_ui::draw_ground_tinted(None, 0.0, &mut commands);
                        SlotChrome {
                            cart, face: shelf.face(shelf.index), rest, scale,
                            seat: self.progress, alert: None, dim: 0.0,
                            screen: self.screen_power, game: true, over: false,
                            slot_faces: pick_slot_faces(self.slot_faces, self.home_slot_faces, Some(cart)),
                        }.draw_with_cast_shadow(&mut commands, transition_back, transition_front,
                        pick_closer(self.slot_faces, self.home_closers, Some(cart)),
                        !self.inserted && self.progress > 0.0, shelf.cast_shadow(shelf.index));
                    } else {
                        commands.push(Draw::Game);
                    }
                }
            } else {
                commands.push(Draw::Game);
            }
            if let Some((tex,[x,y,w,h]))=bezel {
                commands.push(Draw::Tex { x,y,w,h,tex,alpha:1.0 });
            }
            if session.core_kind() == Core::PokeDaisy {
                self.pokedaisy_hud.draw(self.gpu.game_rect(), session.frame_size(), &mut commands);
            }
            commands.extend_from_slice(&footer_draws);
            commands.append(&mut low_battery);
            self.hud.draw_in(self.born.elapsed().as_millis() as u64, self.gpu.hud_game_rect(), &mut commands);
            self.ra_popup.indicators.draw(&mut self.gpu, &mut commands);
            self.ra_popup.draw(&mut self.gpu, &mut commands);
            frame_phases.submit_build_us = build_started.elapsed().as_micros() as u64;
            let draw_started = Instant::now();
            self.gpu.draw_list(&commands);
            frame_phases.submit_draw_us = draw_started.elapsed().as_micros() as u64;
            let blit_started = Instant::now();
            let end_phases = self.gpu.end_frame_profiled(self.size);
            if std::mem::take(&mut self.screenshot_requested) { capture_screenshot(&self.gpu, self.size); }
            frame_phases.submit_blit_us = blit_started.elapsed().as_micros() as u64;
            frame_phases.end_setup_us = end_phases.setup_us;
            frame_phases.end_geometry_us = end_phases.geometry_us;
            frame_phases.end_bind_us = end_phases.bind_us;
            frame_phases.end_viewport_us = end_phases.viewport_us;
            frame_phases.end_clear_us = end_phases.clear_us;
            frame_phases.end_state_us = end_phases.state_us;
            frame_phases.end_quad_us = end_phases.quad_us;
            // The nested setup/build/draw/blit timers are subsets of submit;
            // do not add them a second time in the native residual.
            frame_phases.gpu_submit_us = submit_started.elapsed().as_micros() as u64;
            frame_phases.native_total_us = phase_native_started.elapsed().as_micros() as u64;
            FRAME_PHASE_PROBE.with(|probe| {
                let mut probe = probe.borrow_mut();
                let window = probe.get_or_insert_with(crate::frame_phases::PhaseWindow::new);
                if let Some(summary) = window.add(frame_phases) {
                    // Exactly one log entry per ~5s; never stringify each draw.
                    crate::game::log_launch_timing(&summary.report());
                    // What the core last showed and where this thread ran:
                    // a black screen that is the core's own, or a slow core
                    // left on a little CPU (Geolith, 3.2.0).
                    let (w, h) = session.frame_size();
                    crate::game::log_launch_timing(&format!(
                        "Game picture: {} ({w}x{h}, {}), on CPU {}",
                        crate::frame_phases::picture_light(session.frame()),
                        session.core_kind().text(), crate::frame_phases::current_cpu()));
                }
            });
            a12_draw_sample(session.linked() && session.core_kind() == Core::Mgba,
                stepped, a12_native_started.elapsed().as_micros() as u64,
                MGBA_CABLE_RECOVERY.load(Ordering::Acquire));
            let shut_down = session.shut_down();
            if let Some(view) = pd_view_seen { self.keep_pokedaisy_view(view); }
            if pd_menu_now != self.pokedaisy_menu {
                self.pokedaisy_menu = pd_menu_now;
                self.apply_game_look();
            }
            if let Some(fault) = peer_fault { self.peer_link_stopped(fault); }
            if shut_down {
                crate::game::log_launch_timing("The game shut itself down: ejecting");
                self.handle(Input::Exit);
            }
            return;
        }

        // Shelf mode clears the opt-in clock between cartridges.
        self.ra_clock.reset();
        self.ra_sync_steps.reset();
        self.frame_delay.reset();
        // Shelf mode is not emulation: do not merge idle UI into game phases.
        FRAME_PHASE_PROBE.with(|probe| *probe.borrow_mut() = None);
        let ms = self.born.elapsed().as_millis() as u64;
        // A refusal is a 300ms effect, not a persistent render mode.
        // Previously a single SELECT on a single-core cart left Some forever,
        // disqualifying the carousel row from every later Shelves morph.
        if self.refusal.is_some_and(|r|!r.active(ms)) {
            self.refusal=None;
        }
        let repeated_letter = if !self.inserted && matches!(self.overlay,ShelfOverlay::None) {
            self.shelves[self.active].tick(ms)
        } else {
            self.shelves[self.active].release_hold();
            false
        };
        if repeated_letter { self.show_selected_letter(); }
        let tick_at = Instant::now();
        self.shelves[self.active].update(dt);
        self.tick_triggers();
        crate::frame_watch::span(crate::frame_watch::SPAN_TICK, tick_at.elapsed());
        crate::frame_watch::span(crate::frame_watch::SPAN_BEFORE, before_at.elapsed());
        let upload_at = Instant::now();
        self.relabel_one();
        self.prepare_visible();
        self.prepare_shelves_grid();
        let carousel_visible = !self.inserted && self.progress == 0.0
            && matches!(self.overlay, ShelfOverlay::None) && !self.shelves_grid.animating();
        self.shelves[self.active].begin_visible_arrivals(carousel_visible);
        crate::frame_watch::part(crate::frame_watch::PART_UPLOAD, upload_at.elapsed());
        self.start_waiting_picker();
        // Only warm a settled carousel selection. Actual ROM I/O takes place
        // on an independently cancelable Android background executor.
        let warming = !self.inserted && self.game.is_none()
            && self.pending_game.is_none() && !self.awaiting_game
            && self.progress <= 0.0
            && matches!(self.overlay, ShelfOverlay::None)
            && !self.shelves[self.active].is_scrolling()
            && self.last_cart_navigation.elapsed() >= Duration::from_millis(900);
        let candidate = if warming {
            self.shelves[self.active].carts
                .get(self.shelves[self.active].index)
                .map(|cart|cart.rom.to_string_lossy().into_owned())
                // only ROM files are copied ahead (Splore is none)
                .filter(|uri|uri.starts_with("content://"))
        } else { None };
        let mut last = WARM_ROM_URI.lock().unwrap_or_else(|e|e.into_inner());
        if *last != candidate { *last = candidate; }
        drop(last);
        let title_at = Instant::now();
        self.refresh_selected_title();
        crate::frame_watch::span(crate::frame_watch::SPAN_TITLE, title_at.elapsed());
        let focus_at = Instant::now();
        self.persist_focus_if_idle();
        crate::frame_watch::span(crate::frame_watch::SPAN_FOCUS, focus_at.elapsed());
        let state_at = Instant::now();
        // Resolve the optional transparent material before mutably borrowing
        // the selected rack, otherwise Rust rejects the overlapping borrows.
        let (selected_clear_back, selected_clear_front) = self.clear_layers();
        // L2 + R2: the cart leaving, the ring while held (over the slot).
        let ejecting_stem = self.ejecting_stem().map(str::to_owned);
        let mut trigger_draws = Vec::new();
        self.draw_triggers(&mut trigger_draws);
        self.draw_leaving(&mut trigger_draws);
        self.draw_label_scene(&mut trigger_draws);
        self.draw_cart_share(&mut trigger_draws);
        // The shelf's own wallpaper, else General's, read before the shelf
        // is borrowed for drawing.
        let wallpaper_none = self.wallpaper_none();
        let wallpaper = self.active_wallpaper();
        // A long press lifts the selected cart; it hides while it flies to or
        // from Cart Studio (Siham 2026-11-17). Read before the shelf's borrow.
        let press_lift = self.press_lift();
        // The cart flying home from the collection picker is drawn by it.
        let flight_hides = self.studio_flight_hides_cart() || self.picker_returning_cart() || self.share_hides_cart();
        // A cart offered: the carousel steps back under it.
        let (share_recede, share_dim) = self.share_row();
        // Keep the existing short/long button actions while introducing the
        // original's physical 150ms hold feedback. No extra texture work.
        let edit_motion = self.organizer_hold.as_ref().filter(|(code, _, _)| *code != 99).and_then(|(_,since,uri)| {
            let elapsed = since.elapsed().as_millis() as u64;
            (elapsed >= crate::collection_editing::JIGGLE_DELAY_MS
                && self.overlay == ShelfOverlay::None && self.progress == 0.0
                && !self.inserted && !self.lid_covered && !self.shelves_grid.animating()
                && self.selected_rom_uri().as_deref() == Some(uri.as_str()))
                .then(|| (crate::collection_editing::hold_jiggle(elapsed).to_radians(),
                    crate::collection_editing::neighbor_dim(elapsed)))
        });
        // A title too long for a narrow screen scrolls (#119).
        let (title_shift, _) = self.title_scroll();
        let edit_turns=self.collection_edit_turns();
        let (edit_raised,edit_ghosts)=(self.collection_edit_raised(),self.collection_edit_ghosts());
        let edit_fan=self.collection_edit_fan_count();
        let hidden_badge = if self.collection_edit.is_some() { self.hidden_badge() } else { None };
        let edit_dx=self.edit_move_offset();
        let editing=self.collection_edit.is_some();
        let lifted = self.shelves[self.active].selected_rect().map(|(x, y, w, h)| self.lifted([x, y, w, h]));
        let mut studio_return = Vec::new();
        self.draw_studio_return(&mut studio_return);
        // The grey of carts whose card is out (beta39), read before the
        // shelf is borrowed.
        let (missing_ink, cart_ink) = (self.missing_ink(), self.cart_ink());
        let (mut title_feedback_alpha, feedback_draw) = self.prepare_shelf_toast();
        if self.collection_edit.is_some(){title_feedback_alpha=0.0;}
        let menu_feedback=self.footer_feedback_menu();
        crate::frame_watch::span(crate::frame_watch::SPAN_STATE, state_at.elapsed());
        let shelf_at = Instant::now();
        // L2 / R2 between the groups: the row left behind, drawn going.
        if self.group_slide.is_some_and(|(_, at, _)| at.elapsed().as_secs_f32() >= GROUP_SLIDE_S) { self.group_slide = None; }
        let mut slide_in: Option<(f32, f32)> = None;
        let mut leaving_row: Vec<Draw> = Vec::new();
        if let Some((from, at, side)) = self.group_slide {
            let e = slot_ui::ease((at.elapsed().as_secs_f32() / GROUP_SLIDE_S).clamp(0.0, 1.0));
            if let Some(old) = self.shelves.get(from) {
                old.draw_row(None, 0.0, 0.0, 1.0, &mut leaving_row);
                shift_draws(&mut leaving_row, -side * GROUP_SLIDE_PX * e, 1.0 - e);
            }
            slide_in = Some((side * GROUP_SLIDE_PX * (1.0 - e), e));
        }
        let shelf = &mut self.shelves[self.active];

        // Original Slot: 450ms seating + 280ms hold. Start the original
        // insert clip 97ms before full contact; its embedded lead completes
        // exactly at the seating point. Ejection follows CRT-off + black hold.
        let previous_progress = self.progress;
        self.progress = advance_cart(self.progress, self.inserted, dt);
        if self.inserted && previous_progress < INSERT_SOUND_PROGRESS
            && self.progress >= INSERT_SOUND_PROGRESS
        {
            CART_SFX.lock().unwrap_or_else(|e| e.into_inner()).push_back(CART_INSERT_SFX);
            crate::frame_watch::sound();
        }
        if !self.inserted && self.eject_sound_armed
            && self.progress < previous_progress
            && self.progress <= EJECT_SOUND_PROGRESS {
            self.eject_sound_armed = false;
            CART_SFX.lock().unwrap_or_else(|e| e.into_inner()).push_back(CART_EJECT_SFX);
            crate::frame_watch::sound();
        }
        if previous_progress > 0.0 && self.progress <= 0.0 && !self.inserted {
            crate::frame_watch::cart_out();
        }

        // The shelf's carts in `commands` (the closed RG Rotate shrinks them).
        let mut lid_row = 0..0;
        let mut commands = vec![Draw::Rect {
            x: 0.0,
            y: 0.0,
            w: out_w() as f32,
            h: OUT_H as f32,
            // None: the theme's colour, Dark's grey, OLED's black, Light's
            // and Original's own (Siham 2026-11-14). An image covers it.
            colour: if wallpaper_none {
                menu_style::shelf_ground()
            } else { menu_style::page_ground(menu_style::DARK_SHELF) },
        }];
        // Slot v1.7 carousel ground: None has no wallpaper; personal images
        // receive only their Tint (never a fixed scrim).
        // The shelf's own wallpaper, else General's (Interface > Wallpaper).
        // OLED blackens only the ground: a chosen wallpaper shows as in Dark.
        let tint = wallpaper.map_or(0.0, |(_, tint, _)| tint);
        slot_ui::draw_ground_tinted(wallpaper.map(|(tex, _, _)| tex), tint, &mut commands);
        if self.progress == 0.0 {
            if let Some(picker) = self.picker {
                let openness = picker.openness(self.born.elapsed().as_millis() as u64);
                let t = slot_ui::ease(openness);
                let dim = 1.0 + (0.614 - 1.0) * t;
                let span = Some(picker_span(shelf, openness));
                let selected = shelf.carts.get(shelf.index).map(|c| c.stem.as_str());
                let row_from = commands.len();
                let grey = cart_ink;
                if grey.is_some() { commands.push(Draw::Ink(grey)); }
                shelf.draw_row_clear_of(selected, 0.0, 0.26 * t, dim, span, &mut commands);
                if grey.is_some() { commands.push(Draw::Ink(None)); }
                lid_row = row_from..commands.len();
                slot_ui::draw_empty_slot_closed(
                    pick_slot_faces(self.slot_faces, self.home_slot_faces, shelf.carts.get(shelf.index)),
                    pick_closer(self.slot_faces, self.home_closers, shelf.carts.get(shelf.index)), &mut commands);
            } else if let Some(openness) = self.disc_picker.as_ref().map(|d| d.picker.openness()) {
                let t = slot_ui::ease(openness);
                let dim = 1.0 + (0.614 - 1.0) * t;
                let span = Some(disc_picker_ui::disc_picker_span(shelf, openness));
                let selected = shelf.carts.get(shelf.index).map(|c| c.stem.as_str());
                let row_from = commands.len();
                let grey = cart_ink;
                if grey.is_some() { commands.push(Draw::Ink(grey)); }
                shelf.draw_row_clear_of(selected, 0.0, 0.26 * t, dim, span, &mut commands);
                if grey.is_some() { commands.push(Draw::Ink(None)); }
                lid_row = row_from..commands.len();
                slot_ui::draw_empty_slot_closed(
                    pick_slot_faces(self.slot_faces, self.home_slot_faces, shelf.carts.get(shelf.index)),
                    pick_closer(self.slot_faces, self.home_closers, shelf.carts.get(shelf.index)), &mut commands);
            } else {
                // Match upstream Refusal: only the shelf carts shake.
                // The physical slot stays fixed; no input delay or layout changes.
                let shake = self.refusal.map_or(0.0, |r| r.offset(ms));
                commands.append(&mut leaving_row);
                let row_from = commands.len();
                let hidden = ejecting_stem.as_deref().or_else(|| {
                    (press_lift > 0.0 || flight_hides)
                        .then(|| shelf.carts.get(shelf.index).map(|c| c.stem.as_str())).flatten()
                });
                // In colour, then grey over it as the card goes (a crossfade
                // while it changes; one row only otherwise).
                let grey = missing_mix;
                if grey < 1.0 {
                    if editing && hidden.is_none() {
                        shelf.draw_row_edit(&edit_turns,&edit_raised,&edit_ghosts,hidden_badge,edit_fan,edit_dx,1.0,&mut commands);
                    } else if let Some((turn,dim)) = edit_motion.filter(|_|hidden.is_none()) {
                        shelf.draw_row_editing(turn,dim,1.0,&mut commands);
                    } else { shelf.draw_row(hidden, shake, share_recede, share_dim, &mut commands); }
                    if let Some([x, y, w, h]) = lifted.filter(|_| press_lift > 0.0 && !flight_hides) {
                        // The lifted cart keeps its shadow, half gone by the top.
                        shelf.draw_selected_shadow([x, y, w, h], 1.0 - 0.5 * press_lift, 1.0, &mut commands);
                        shelf.draw_selected_at(x, y, w, h, 1.0, &mut commands);
                    }
                }
                if grey > 0.0 {
                    commands.push(Draw::Ink(Some(missing_ink)));
                    if editing && hidden.is_none() {
                        shelf.draw_row_edit(&edit_turns,&edit_raised,&edit_ghosts,hidden_badge,edit_fan,edit_dx,grey,&mut commands);
                    } else if let Some((turn,dim)) = edit_motion.filter(|_|hidden.is_none()) {
                        shelf.draw_row_editing(turn,dim,grey,&mut commands);
                    } else { shelf.draw_row(hidden, shake, share_recede, grey * share_dim, &mut commands); }
                    if let Some([x, y, w, h]) = lifted.filter(|_| press_lift > 0.0 && !flight_hides) {
                        shelf.draw_selected_shadow([x, y, w, h], 1.0 - 0.5 * press_lift, grey, &mut commands);
                        shelf.draw_selected_at(x, y, w, h, grey, &mut commands);
                    }
                    commands.push(Draw::Ink(None));
                }
                if let Some((dx, alpha)) = slide_in { shift_draws(&mut commands[row_from..], dx, alpha); }
                lid_row = row_from..commands.len();
                slot_ui::draw_empty_slot_closed(
                    pick_slot_faces(self.slot_faces, self.home_slot_faces, shelf.carts.get(shelf.index)),
                    pick_closer(self.slot_faces, self.home_closers, shelf.carts.get(shelf.index)), &mut commands);
                commands.append(&mut trigger_draws);
                // Official v1.7.0 shelf: system (L1/R1) or letter
                // (D-pad Up/Down) uses a 200/1200/800 ms full-opacity name.
                // Game Titles crossfade back in during the last 800ms, and
                // stay visible after the name expires. Plain Left/Right
                // scrolling swaps the title immediately with no name fade.
                let name = if let Some(since) = self.platform_shown_at {
                    let elapsed=since.elapsed().as_millis() as u64;
                    if platform_name_running(elapsed) {
                        let face=match self.active {
                                RECENTS_RACK=>self.recents_platform_face,
                                FAVORITES_RACK=>self.favorites_platform_face,
                                VIDEO_RACK=>self.video_platform_face,
                                TEST_RACK=>self.test_platform_face,
                                index if index >= COLLECTION_BASE => self.collection_faces.get(index - COLLECTION_BASE)
                                    .and_then(|face| face.as_ref()).map(|(_, face, _)| *face).unwrap_or_default(),
                                index=>self.platform_faces.get(index).copied()
                                    .unwrap_or(self.test_platform_face),
                            };
                        Some((face,elapsed,true))
                    } else {
                        self.platform_shown_at=None;
                        None
                    }
                } else if let Some(since)=self.letter_shown_at {
                    let elapsed=since.elapsed().as_millis() as u64;
                    if platform_name_running(elapsed) {
                        Some((self.letter_face,elapsed,false))
                    } else {
                        self.letter_shown_at=None;
                        None
                    }
                } else {None};
                // The words over a light Theme wallpaper turn dark.
                let shelf_ink = self.shelf_ink();
                if shelf_ink.is_some() { commands.push(Draw::Ink(shelf_ink)); }
                if let Some((face,elapsed,is_platform))=name {
                    let alpha=slot_name_alpha(elapsed) * title_feedback_alpha;
                    if alpha>0.0 {
                        if is_platform {draw_platform_name(face,alpha,&mut commands);}
                        else {draw_slot_name(face,alpha,&mut commands);}
                    }
                }
                // HOLD TO DELETE takes the title's place while L2 + R2 are held.
                if self.settings.show_titles && self.triggers.hold.is_none() && self.triggers.ejecting.is_none()
                    && self.share_in.is_none() && self.share_out.is_none() {
                    let alpha=name.map_or(1.0,|(_,elapsed,_)|slot_title_alpha(elapsed)) * title_feedback_alpha;
                    slot_ui::draw_slot_title_scrolled(self.selected_title_face,alpha,title_shift,&mut commands);
                }
                if shelf_ink.is_some() { commands.push(Draw::Ink(None)); }
                if !self.any_picker_open() && !menu_feedback && self.collection_edit.is_none()
                    && !matches!(self.overlay, ShelfOverlay::Shelves { .. }) {
                    if let Some(draw) = feedback_draw { commands.push(draw); }
                }
                commands.append(&mut studio_return);
            }
        } else {
            let cart = &shelf.carts[shelf.index];
            let (rest, scale) = shelf.selected_at();
            // Identical 450ms recede/return as upstream slot. v1.7.
            // Use the existing seat progress; never alter the ROM or game timing.
            shelf.draw_row(Some(cart.stem.as_str()), 0.0, self.progress, 1.0, &mut commands);
            // An Android game's screen comes on as a game's, black, and
            // stays on while Android plays it (frame_steps).
            let android_screen = self.android_powering || self.android_handed;
            let (turn, fade_black) = if self.inserted && self.game.is_none()
                && cart.platform == Platform::Psx
            {
                let elapsed = self.insert_started.map_or(0.0, |t| t.elapsed().as_secs_f32());
                (disc_turn(elapsed), disc_dim(elapsed))
            } else {
                (0.0, 0.0)
            };
            SlotChrome {
                cart,
                face: shelf.face(shelf.index),
                rest,
                scale,
                seat: self.progress,
                alert: None,
                dim: 0.0,
                screen: if android_screen { self.screen_power } else { 0.0 },
                game: android_screen,
                over: !android_screen,
                slot_faces: pick_slot_faces(self.slot_faces, self.home_slot_faces, Some(cart)),
            }
            .draw_with_cast_shadow_turned(&mut commands,selected_clear_back,selected_clear_front,
                pick_closer(self.slot_faces, self.home_closers, Some(cart)),
                !self.inserted && self.progress > 0.0, shelf.cast_shadow(shelf.index), turn);
            if fade_black > 0.0 {
                commands.push(Draw::Rect {
                    x: 0.0, y: 0.0, w: out_w() as f32, h: OUT_H as f32,
                    colour: [0.0, 0.0, 0.0, fade_black],
                });
            }
        }
        self.draw_shelf_hints(&mut commands);
        crate::frame_watch::span(crate::frame_watch::SPAN_SHELF, shelf_at.elapsed());
        let overlay_at = Instant::now();
        self.draw_overlay_with_row(&mut commands,(self.lid_t==0.0 && self.progress==0.0 && !self.any_picker_open()
            && press_lift==0.0 && !flight_hides && missing_mix==0.0
            && self.refusal.is_none() && ejecting_stem.is_none()).then_some(lid_row.clone()));
        if (self.any_picker_open() || self.footer_feedback_menu()
            || matches!(self.overlay, ShelfOverlay::Shelves { .. })) && self.collection_edit.is_none() {
            if let Some(draw) = feedback_draw { commands.push(draw); }
        }
        crate::frame_watch::span(crate::frame_watch::SPAN_OVERLAY, overlay_at.elapsed());
        let chrome_at = Instant::now();
        self.draw_menu_task_pill(&mut commands);
        self.draw_collection_edit(&mut commands);
        // Over the edit mode's page, in place of its buttons.
        if self.collection_edit.is_some() {
            if let Some(draw) = feedback_draw { commands.push(draw); }
        }
        self.draw_collection_picker(&mut commands);
        if cover_with_hold {
            let mut hold = Vec::with_capacity(commands.len() + 8);
            self.push_hold_scene(&mut hold);
            hold.extend(commands.iter().filter_map(|draw| ghost(*draw)));
            self.gpu.fit(self.size);
            self.gpu.begin_frame();
            self.gpu.draw_list(&hold);
            self.gpu.end_frame(self.size);
            return;
        }
        let lid = self.game.is_none() && self.lid_t > 0.0;
        if lid { self.push_lid_shelf(&mut commands, lid_row); }
        // Keep the upper indicators on the identical visibility lifecycle
        // as Slot's footer: only on an idle, menu-free cartridge carousel.
        // A first run shows its sentence alone: no clock, battery or icons
        // until the first scan starts (Siham 2026-11-09).
        let first_run = self.shelf_status == 0 && self.shelves.iter().all(|s| s.carts.is_empty());
        // Not over the shelves page: its tiles take the screen (3.0.1-beta12).
        let chrome = self.progress == 0.0 && matches!(self.overlay, ShelfOverlay::None)
            && self.collection_picker.is_none() && self.collection_edit.is_none() && !first_run;
        let indicator_flags = self.draw_shelf_chrome(&mut commands, chrome, lid);
        SHELF_INDICATOR_FLAGS.store(indicator_flags, Ordering::Release);
        crate::frame_watch::span(crate::frame_watch::SPAN_CHROME, chrome_at.elapsed());
        self.draw_ra_popup(&mut commands);
        let gpu_at = Instant::now();
        self.gpu.fit(self.size);
        self.gpu.begin_frame();
        self.gpu.draw_list(&commands);
        self.gpu.end_frame(self.size);
        self.shelves_grid.presented();
        crate::frame_watch::part(crate::frame_watch::PART_GPU, gpu_at.elapsed());
        // Idle throttle is an output-only pacing hint; never change upstream
        // animation timings, input handling, or cartridge prefetch priorities.
        let quiet = !self.inserted
            && self.game.is_none() && self.pending_game.is_none()
            && !self.awaiting_game && !self.external_pending
            && self.progress <= 0.0
            && matches!(self.overlay, ShelfOverlay::None)
            && !self.shelves_grid.animating()
            && !status_has_bar(self.shelf_status) // scan and download progress stay animated
            && self.last_cart_navigation.elapsed() >= Duration::from_millis(3200)
            && self.menu_opened.elapsed() >= Duration::from_millis(1200)
            && !self.shelves[self.active].is_scrolling()
            // A cart moving in place or leaving (beta19) plays smoothly.
            && !self.shelves[self.active].playing() && self.leaving.is_empty()
            && self.label_scene.is_none() && self.label_fetch.is_none()
            // A cart shared, going or coming: its scenes play smoothly.
            && self.share_in.is_none() && self.share_out.is_none() && self.two_finger_lift.is_none()
            && self.group_slide.is_none()
            // The delete hold and the eject animate with no key held down
            // anew: dozing there made them stutter (Siham 2026-11-10).
            && self.triggers.hold.is_none() && self.triggers.ejecting.is_none()
            && self.organizer_hold.is_none() && self.collection_picker.is_none() && self.collection_edit.is_none()
            // The RG Rotate's cover animation (clock and battery growing).
            && self.lid_t == if self.lid_covered { 1.0 } else { 0.0 }
            // A long title scrolling its passes (#119).
            && !self.title_scroll().1
            && self.shelf_toast.is_none()
            && self.missing_mix == if ROMS_MISSING.load(Ordering::Acquire) { 1.0 } else { 0.0 }
            && self.cart_render.is_idle();
        CAROUSEL_QUIET.store(quiet, Ordering::Release);
    }
}

/// The same draw at 1/255 opacity: invisible, but never culled by the GPU.
fn ghost(draw: Draw) -> Option<Draw> {
    const GHOST: f32 = 1.0 / 255.0;
    match draw {
        Draw::Rect { x, y, w, h, colour: [r, g, b, a] } =>
            Some(Draw::Rect { x, y, w, h, colour: [r, g, b, a * GHOST] }),
        Draw::Tex { x, y, w, h, tex, alpha } =>
            Some(Draw::Tex { x, y, w, h, tex, alpha: alpha * GHOST }),
        Draw::Turned { x, y, w, h, tex, alpha, turn } =>
            Some(Draw::Turned { x, y, w, h, tex, alpha: alpha * GHOST, turn }),
        Draw::Quad { corners, tex, uv, alpha } => Some(Draw::Quad { corners, tex, uv, alpha: alpha * GHOST }),
        Draw::Game | Draw::Shot { .. } | Draw::Ink(_) | Draw::Span(_) => None,
    }
}

/// Do not report an unsuccessful core reopen as "solo restored".
/// Always surface the genuine checkpoint error to the user: the durable
/// solo state and battery files remain on disk for safe cartridge relaunch.
/// Match the upstream Eject-first rule even if Android onPause occurs
/// outside the Multiplayer menu. Pure so its fullscreen branch cannot
/// silently regress when editing the lifecycle handling.
fn suspend_returns_to_eject_menu(requires_relaunch: bool,
                                 menu_is_multiplayer: bool) -> bool {
    requires_relaunch || menu_is_multiplayer
}

fn link_boot_failure(context: &str, error: &str,
                     recovery: Result<(), String>) -> String {
    match recovery {
        Ok(()) => {
            crate::game::log_launch_timing(&format!(
                "{context}: {error}; original solo progress restored"));
            "Couldn't start the link. Your game is back to solo.".into()
        }
        Err(cause) => {
            crate::game::log_launch_timing(&format!(
                "{context}: {error}; solo recovery failed: {cause}"));
            "Couldn't start the link. Eject and reinsert the cartridge; your saves are safe.".into()
        }
    }
}

// Keep the upstream centred heading and keycaps. The hints sit below the
// sockets on the console’s 58-pixel bar, including on narrow canvases.
const LINK_TEXT_Y: f32 = 44.0;
const LINK_LEGEND_Y: f32 = OUT_H as f32 - HINT_H as f32 - 11.0;
const LINK_LEGEND_GAP: f32 = 40.0;

fn link_heading_x(width: u32) -> f32 {
    ((out_w() as f32 - width as f32) / 2.0).round()
}

/// Room kept free each side of a legend.
const LEGEND_MARGIN: f32 = 8.0;

/// How wide a legend is drawn, as centred_hints lays it out.
fn legend_width(hints: &[(slot_gfx::TexId, u32)]) -> f32 {
    hints.iter().map(|&(_, w)| w.saturating_sub(HINT_EDGE) as f32).sum::<f32>()
        + LEGEND_GAP * hints.len().saturating_sub(1) as f32
}

/// A legend too wide for the screen: true, and a hint the user can do
/// without should go (Siham 2026-11-09).
fn legend_too_wide(hints: &[(slot_gfx::TexId, u32)]) -> bool {
    legend_width(hints) > out_w() as f32 - 2.0 * LEGEND_MARGIN
}

const LINK_LEGEND_MIN_GAP: f32 = 14.0;

/// The gap that fits the legend on screen with 12 px either side: the
/// original 40 px, or less, down to 14; None if even that is too wide.
fn link_legend_gap(hints: &[(slot_gfx::TexId, u32)]) -> Option<f32> {
    let gaps = hints.len().saturating_sub(1) as f32;
    let keys = hints.iter().map(|(_, w)| w.saturating_sub(HINT_EDGE) as f32).sum::<f32>();
    let room = out_w() as f32 - 24.0 - keys;
    if gaps == 0.0 { return (room >= 0.0).then_some(LINK_LEGEND_GAP); }
    let gap = (room / gaps).min(LINK_LEGEND_GAP).floor();
    (gap >= LINK_LEGEND_MIN_GAP).then_some(gap)
}

fn link_legend_start(hints: &[(slot_gfx::TexId, u32)], gap: f32) -> f32 {
    let total = hints.iter().map(|(_, w)| w.saturating_sub(HINT_EDGE) as f32)
        .sum::<f32>() + gap * hints.len().saturating_sub(1) as f32;
    ((out_w() as f32 - total) / 2.0).round()
}

/// Original Slot / fork draw_game_menu() picks exactly these groups of
/// bottom keycaps. Keep selection separate from the GL scene so changes
/// cannot accidentally show A Link while searching/linked or conceal
/// SELECT Mode on a real gpSP RFU/Cable switchable title.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LinkLegendProfile {
    PickerWithMode, // B CANCEL | SELECT MODE | arrows SWAP | A LINK
    Picker,         // B CANCEL | arrows SWAP | A LINK
    Searching,      // B CANCEL
    ConnectedMenu,  // B BACK | A END LINK (only reopened overlay)
    Failed,         // A OK
    None,           // initial LINKED / animated Unplug
}

fn link_legend_profile(menu: LinkMenu, selectable_mode: bool) -> LinkLegendProfile {
    match menu {
        LinkMenu::Pick(_) if selectable_mode => LinkLegendProfile::PickerWithMode,
        LinkMenu::Pick(_) => LinkLegendProfile::Picker,
        LinkMenu::Working { .. } => LinkLegendProfile::Searching,
        LinkMenu::Linked { opened: true, .. } => LinkLegendProfile::ConnectedMenu,
        LinkMenu::Linked { opened: false, .. } | LinkMenu::Unplug { .. } =>
            LinkLegendProfile::None,
        LinkMenu::Failed { .. } => LinkLegendProfile::Failed,
    }
}

/// A Link Mode toggle must never lie about actual physical/serial support.
fn link_mode_can_switch(core: Core, chosen: LinkKind, code: &str,
                        title: &str, clean: bool) -> bool {
    if core != Core::Gpsp || !link_kind::link_carried(code, title)
        || !link_kind::has_wireless_adapter(code)
        || !link_kind::gpsp_runtime_mode_supported(code, chosen)
        || !link_kind::gpsp_runtime_mode_supported(code, chosen.other()) { return false; }
    let automatic = link_kind::link_kind(code, title, clean);
    let selected_serial = link_kind::serial_option(chosen, automatic, code, title);
    let opposite_serial = link_kind::serial_option(chosen.other(), automatic, code, title);
    selected_serial != opposite_serial
}

/// These rows are modelled by *action*, not by a hardcoded screen index.
/// It prevents a linked session from routing "Save & Eject" to "Resume".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PauseRow { Resume, States, DiscSwap, Multiplayer, Cheats, Settings, SaveEject }
const SOLO_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::Multiplayer, PauseRow::Cheats,
    PauseRow::Settings, PauseRow::SaveEject,
];
const SOLO_DISC_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::DiscSwap, PauseRow::Multiplayer,
    PauseRow::Cheats, PauseRow::Settings, PauseRow::SaveEject,
];
const LINK_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::Multiplayer, PauseRow::Settings,
    PauseRow::SaveEject,
];
// If a Link core must be relaunched before solo, it must not expose
// unsafe actions or a misleading Resume control.
const RELAUNCH_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::SaveEject, PauseRow::Multiplayer,
];
/// A system with no Multiplayer at all shows no Multiplayer row (Siham
/// 2026-11-22): the Game Gear (no second pad, no Gear-to-Gear over the
/// network), the Neo Geo Pocket, the WonderSwan, the Lynx, the Pokemon mini,
/// and PlayStation 1 (solo / local 2P).
const SOLO_ONLY_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::Cheats,
    PauseRow::Settings, PauseRow::SaveEject,
];
const SOLO_ONLY_DISC_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::DiscSwap, PauseRow::Cheats,
    PauseRow::Settings, PauseRow::SaveEject,
];
/// Neither Multiplayer nor Cheats: the Neo Geo Pocket, the Lynx, the
/// Pokemon mini and PICO-8, whose cores apply no cheats (3.2.0-beta11).
const PLAIN_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::Settings, PauseRow::SaveEject,
];
const PLAIN_DISC_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::DiscSwap, PauseRow::Settings,
    PauseRow::SaveEject,
];
const SOLO_NO_CHEATS_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::Multiplayer,
    PauseRow::Settings, PauseRow::SaveEject,
];
const SOLO_NO_CHEATS_DISC_PAUSE_ROWS: &[PauseRow] = &[
    PauseRow::Resume, PauseRow::States, PauseRow::DiscSwap, PauseRow::Multiplayer,
    PauseRow::Settings, PauseRow::SaveEject,
];
fn multiplayer_offered(platform: Platform) -> bool {
    !matches!(platform, Platform::Gg | Platform::Ngp | Platform::Ws | Platform::Lynx | Platform::Pokemini
        | Platform::Pico8 | Platform::Psx)
}
/// A core that plays Multiplayer: the home consoles' netplay cores and the
/// handhelds' Link cores. Not bsnes nor Gearsystem (3.2.0-beta11 audit).
fn core_has_multiplayer(core: Core) -> bool {
    core.netplay() || matches!(core, Core::Mgba | Core::Gpsp | Core::Gambatte)
}
/// Whether the paused game offers Cheats: not where its cores apply none
/// (NeoPop, RACE, Handy, Beetle Lynx, PokeMini, fake-08, PICO-8: their
/// retro_cheat_set does nothing), nor the Neo Geo (FinalBurn Neo and
/// Geolith apply none). The PC Engine's are Beetle PCE Fast's: a game on
/// Beetle PCE (SuperGrafx) offers none.
fn cheats_offered(platform: Platform) -> bool {
    !matches!(platform, Platform::Ngp | Platform::Lynx | Platform::Pokemini | Platform::Pico8
        | Platform::NeoGeo)
}
/// Cheats for this game's core: its system's, but none with Beetle PCE
/// (retro_cheat_set does nothing), and on the Neo Geo only FinalBurn Neo's
/// own (Geolith has none).
fn core_cheats_offered(platform: Platform, core: Core) -> bool {
    match core {
        Core::BeetlePce => false,
        Core::FbNeo => true,
        _ => cheats_offered(platform),
    }
}
/// A system one of whose cores makes the handheld rumble (mGBA, gpSP,
/// Gambatte, PokeDaisy, PokeMini, SwanStation, PCSX ReARMed ask for rumble; the others never do).
fn rumble_offered(platform: Platform) -> bool {
    matches!(platform, Platform::Gb | Platform::Gbc | Platform::Gba | Platform::Pokemini | Platform::Psx)
}
/// A core that never runs ahead: bsnes (its first frame after a load),
/// PokeDaisy (its map past the edges), PICO-8's two and PlayStation's two
/// (their states' size).
fn core_runs_ahead(core: Core) -> bool {
    !matches!(core, Core::Bsnes | Core::PokeDaisy | Core::Pico8 | Core::Fake08
        | Core::SwanStation | Core::PcsxRearmed)
}
/// The paused game's Emulation page: rows and the Settings key of each,
/// one for one (3.2.0-beta9 drew Run-Ahead's value under two rows).
fn pause_emulation_page(core: Option<Core>, platform: Platform, solar: bool, motion: bool)
    -> (Vec<usize>, Vec<usize>) {
    let mut page = vec![(51, 10), (52, 11)];
    let ahead = core.map_or(true, core_runs_ahead) && !matches!(platform, Platform::Pico8 | Platform::Psx);
    if ahead { page.push((55, 12)); }
    if solar { page.push((119, SUN_KEY)); } else if motion { page.push((137, MOTION_KEY)); }
    page.into_iter().unzip()
}
/// The paused game's Gameplay page: no Rumble where no core rumbles, no
/// Rewind on PICO-8 (33 MB state) or PlayStation / SwanStation (~11.5 MB state).
fn pause_gameplay_page(core: Option<Core>, platform: Platform) -> (Vec<usize>, Vec<usize>) {
    GAMEPLAY_ROWS.into_iter().zip(GAMEPLAY_KEYS)
        .filter(|&(label, _)| label != 30 || rumble_offered(platform))
        .filter(|&(label, _)| {
            label != 37 || (core.is_none_or(crate::game::core_supports_rewind) && platform != Platform::Psx)
        })
        .unzip()
}
fn pause_rows(linked: bool, requires_relaunch: bool, offered: bool) -> &'static [PauseRow] {
    pause_rows_with(linked, requires_relaunch, offered, true)
}
/// The pause menu's rows, with Multiplayer (`offered`) and Cheats
/// (`cheats`) only where the game's core plays them.
fn pause_rows_with(linked: bool, requires_relaunch: bool, offered: bool, cheats: bool) -> &'static [PauseRow] {
    pause_rows_with_disc(linked, requires_relaunch, offered, cheats, false)
}
/// The pause menu's rows, including Disc Swap for multi-disc optical games.
fn pause_rows_with_disc(linked: bool, requires_relaunch: bool, offered: bool, cheats: bool,
                        multi_disc: bool) -> &'static [PauseRow] {
    if requires_relaunch { RELAUNCH_PAUSE_ROWS }
    else if linked { LINK_PAUSE_ROWS }
    else if multi_disc {
        if offered && cheats { SOLO_DISC_PAUSE_ROWS }
        else if offered { SOLO_NO_CHEATS_DISC_PAUSE_ROWS }
        else if cheats { SOLO_ONLY_DISC_PAUSE_ROWS }
        else { PLAIN_DISC_PAUSE_ROWS }
    } else if offered && cheats { SOLO_PAUSE_ROWS }
    else if offered { SOLO_NO_CHEATS_PAUSE_ROWS }
    else if cheats { SOLO_ONLY_PAUSE_ROWS }
    else { PLAIN_PAUSE_ROWS }
}
fn pause_row_text(row: PauseRow, requires_relaunch: bool) -> usize {
    match row {
        PauseRow::Resume => 20,
        PauseRow::States => 22,
        PauseRow::DiscSwap => 204,
        PauseRow::Multiplayer => 66, // Entry always opens status; End Link stays inside adapter
        PauseRow::Cheats => 134,
        PauseRow::Settings => 25,
        PauseRow::SaveEject if requires_relaunch => 78,
        PauseRow::SaveEject => 21,
    }
}

/// Ejection and resume are never inferred from their displayed row numbers.
#[cfg(test)]
fn game_menu_ejects(row: usize, linked: bool, requires_relaunch: bool) -> bool {
    matches!(pause_rows(linked, requires_relaunch, true).get(row), Some(PauseRow::SaveEject))
}

/// The original Slot HUD distinguishes a remote end and a BIOS mismatch.
fn link_fault_toast(fault: crate::link::play::LinkError) -> Toast {
    match fault {
        crate::link::play::LinkError::BiosMismatch => Toast::BiosMismatch,
        crate::link::play::LinkError::PeerEnded
        | crate::link::play::LinkError::Disconnected
        | crate::link::play::LinkError::InvalidState
        | crate::link::play::LinkError::Timeout => Toast::PeerEnded,
    }
}

/// Map the negotiated on-wire role to upstream Slot Link icon variants.
fn link_badge_for(role: LinkRow, disconnected: bool) -> LinkBadge {
    match (role, disconnected) {
        (LinkRow::Host, false) => LinkBadge::Hosting,
        (LinkRow::Join, false) => LinkBadge::Joined,
        (LinkRow::Host, true) => LinkBadge::HostingLost,
        (LinkRow::Join, true) => LinkBadge::JoinedLost,
    }
}

/// Only the initial "Linked" seating animation is self-dismissing.
/// Reopening from SELECT+HOME must keep End Link/Back visible until input.
fn link_menu_auto_closes(phase: LinkMenu, now: u64) -> bool {
    matches!(phase, LinkMenu::Linked { since, opened: false, .. }
        if now.saturating_sub(since) >= 1000)
}

/// Hold the screen through the cable or RFU release and its settling time.
fn link_unplug_complete(phase: LinkMenu, now: u64) -> bool {
    // Includes the RFU’s initial button press and the return to the free pose.
    matches!(phase, LinkMenu::Unplug { since, .. }
        if now.saturating_sub(since) >= 420)
}

/// A library refresh may never terminate an inserted or pending game.
fn may_apply_library_update(game_active: bool, inserted: bool, awaiting: bool) -> bool {
    !game_active && !inserted && !awaiting
}

/// A clean install has three shelves but zero cartridges. Never enqueue
/// nonexistent artwork for the first draw (or after clearing the library).
fn selected_prefetch_entry(shelves: &[Shelf], active: usize) -> Option<(usize, usize)> {
    let shelf = shelves.get(active)?;
    shelf.carts.get(shelf.index).map(|_| (active, shelf.index))
}

/// Restart on the exact platform + cart when possible; if a hidden/removed
/// Recents or Favorites rack no longer contains it, recover the source cart.
fn restore_saved_focus(shelves:&mut [Shelf], focus:&crate::selection::Focus)->Option<usize> {
    let candidate=shelves.get(focus.rack).and_then(|shelf|
        shelf.carts.iter().position(|cart|cart.rom.to_string_lossy()==focus.uri.as_str()));
    if let Some(index)=candidate {
        shelves[focus.rack].select(index);
        return Some(focus.rack);
    }
    for rack in (0..Platform::ALL.len()).chain(std::iter::once(VIDEO_RACK)) {
        if let Some(index)=shelves.get(rack).and_then(|shelf|
            shelf.carts.iter().position(|cart|cart.rom.to_string_lossy()==focus.uri.as_str())) {
            shelves[rack].select(index);
            return Some(rack);
        }
    }
    None
}

/// A rebuilt carousel (launch, update, scan) opens on the GBA shelf rather
/// than GBA Video behind it, when the GBA shelf has carts (Siham 2026-11-10).
pub(super) fn gba_before_video(shelves: &[Shelf], active: usize) -> usize {
    if active == VIDEO_RACK && shelves.first().is_some_and(|s| !s.carts.is_empty()) { 0 } else { active }
}

/// Preserve stable ROM identity and platform on a Cart Studio shelf rebuild.
/// Missing/removed games safely fall back to the first available cartridge.
fn restore_shelf_focus(shelves: &mut [Shelf], active: usize, uris: &[Option<PathBuf>]) -> usize {
    for (shelf, wanted) in shelves.iter_mut().zip(uris.iter()) {
        if let Some(path) = wanted {
            if let Some(index) = shelf.carts.iter().position(|cart| cart.rom == *path) {
                shelf.select(index);
            }
        }
    }
    if shelves.get(active).is_some_and(|shelf| !shelf.carts.is_empty()) {
        active
    } else {
        next_nonempty_shelf(shelves, active.min(shelves.len().saturating_sub(1)), 1)
    }
}

/// Slot. keeps the label timer alive even when fade-in alpha is initially zero.
/// Time-based expiry (not alpha-based) is essential for reliable GBA startup
/// and every L1/R1 GB/GBC/GBA switch on a high-refresh-rate Android panel.
/// Game Info's time played: 42:13 under an hour, 1:02:13 from one.
fn played_text(seconds: f32) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h == 0 { format!("{m}:{s:02}") } else { format!("{h}:{m:02}:{s:02}") }
}

fn platform_name_running(elapsed_ms: u64) -> bool {
    elapsed_ms < 200 + 1200 + 800
}

/// Official upstream v1.7 name / title animation is full opacity (1.0).
/// Hide titles until 1400ms, then crossfade during the 800ms fade-out.
fn slot_title_alpha(elapsed_ms: u64) -> f32 {
    if elapsed_ms < 1400 { return 0.0; }
    (1.0 - slot_name_alpha(elapsed_ms)).clamp(0.0, 1.0)
}

fn slot_name_alpha(elapsed_ms: u64) -> f32 {
    let level = if elapsed_ms < 200 {
        elapsed_ms as f32 / 200.0
    } else if elapsed_ms < 1400 {
        1.0
    } else {
        (1.0 - (elapsed_ms - 1400) as f32 / 800.0).max(0.0)
    };
    slot_ui::ease(level)
}

/// Native About rows share one cursor. The third status line never receives focus.
/// The About sticker on screen (x, y, w, h): the canvas' width at most,
/// never above its own size (720 on the KONKR's 3:2, 480 on the RG Rotate).
fn about_sticker_box() -> (f32, f32, f32, f32) {
    let width = out_w() as f32;
    let sticker_w = about_sticker_width() as f32;
    let scale = ((width - 24.0) / sticker_w).min(1.0);
    let (w, h) = (sticker_w * scale, STICKER_H as f32 * scale);
    ((width - w) / 2.0, 30.0, w, h)
}

/// The About sticker's own width: the screen's, less its margins, from
/// slot_ui::STICKER_MIN_W to STICKER_W. A handheld's label is printed that
/// wide rather than shrunk (the KONKR's keeps its 660).
fn about_sticker_width() -> u32 {
    if is_konkr() { return STICKER_W; }
    (out_w().saturating_sub(24)).clamp(slot_ui::STICKER_MIN_W, STICKER_W)
}
/// The About rows start just under the sticker: where they always were on a
/// full-size sticker, higher as it shrinks (Siham 2026-11-15).
fn about_row_top() -> f32 {
    let (_, y, _, h) = about_sticker_box();
    (y + h + 14.0).min(270.0)
}

/// The KONKR keeps its own logos; every other handheld gets slot.'s
/// wordmark and its own name (Siham, 2026-11-04).
fn about_sticker(fields: &StickerFields) -> slot_ui::UndoFace {
    if is_konkr() {
        sticker_face_konkr(fields)
    } else {
        let (name, model) = DEVICE_NAME.lock().unwrap_or_else(|e| e.into_inner()).clone();
        slot_ui::sticker_face_handheld_w(fields, &name, &model, about_sticker_width())
    }
}

/// A verified downloaded release (READY=5) remains eligible for installation.
fn about_primary_action(status: u8) -> i32 {
    if matches!(status, 1 | 5) { 21 } else { 19 }
}

/// Physical D-pad UP and DOWN must move the selection in opposite
/// directions, including wraparound; never leak navigation to libretro.
/// Rows that L1 / R1 skip in a list menu: one screen (Siham 2026-11-15).
const MENU_PAGE_ROWS: usize = 6;

fn move_menu_row(row: usize, key: i32, count: usize, repeating: bool) -> usize {
    if count == 0 { return 0; }
    // L1 / R1: a screen up / down, stopping at the first and last rows (a
    // short page goes straight to them).
    match key {
        102 => return row.min(count - 1).saturating_sub(MENU_PAGE_ROWS),
        103 => return (row + MENU_PAGE_ROWS).min(count - 1),
        _ => {}
    }
    if repeating {
        return match key {
            19 => row.saturating_sub(1),
            20 => (row + 1).min(count - 1),
            _ => row.min(count - 1),
        };
    }
    match key {
        19 => (row + count - 1) % count,
        20 => (row + 1) % count,
        _ => row % count,
    }
}

/// Match Slot's centred menu row layout on the 720x480 design canvas.
/// Move draws down by `dy` (the slot rising with the in-game menu).
fn shift_down(draws: &mut [Draw], dy: f32) {
    if dy == 0.0 { return; }
    for draw in draws {
        match draw {
            Draw::Rect { y, .. } | Draw::Tex { y, .. } | Draw::Turned { y, .. } => *y += dy,
            Draw::Quad { corners, .. } => for c in corners.iter_mut() { c[1] += dy },
            Draw::Game | Draw::Shot { .. } | Draw::Ink(_) | Draw::Span(_) => {}
        }
    }
}

fn settings_row_top(rows: usize) -> f32 {
    ((OUT_H as f32 - QUICK_PITCH * rows as f32) / 2.0).round()
}

/// Same easing timeline for the shelf and CRT-composited exit frames.
/// Separating progress from rendering makes the animation durations testable.
fn advance_cart(progress: f32, inserted: bool, dt: f32) -> f32 {
    if inserted {
        (progress + dt / SEATED_AT).min(1.0)
    } else {
        (progress - dt / EJECT_S).max(0.0)
    }
}

/// Return the current shelf if it is the only populated one, and never
/// select an empty GB/GBC/GBA shelf. Safe even if all libraries are empty.
fn next_nonempty_shelf(shelves: &[Shelf], current: usize, delta: i32) -> usize {
    let mut counts: Vec<usize> = shelves.iter().map(|s| s.carts.len()).collect();
    // GBA Video sits behind the GBA shelf: never a stop of its own, the
    // GBA's place one even when only GBA Video has carts.
    let current = if current == VIDEO_RACK { 0 } else { current };
    if let Some(video) = counts.get_mut(VIDEO_RACK).map(std::mem::take) {
        if let Some(gba) = counts.first_mut() { *gba += video; }
    }
    crate::library::next_populated(current, delta, &counts)
}

/// The slot bar a cart goes into: its console's own for NES, Famicom, Super
/// Nintendo and Mega Drive carts. Custom theme colours keep the drawn bar
/// for every system.
/// The GBA's bar in `home_slot`'s order.
const GBA_SLOT: usize = 6;



fn pick_slot_faces(
    faces: Option<(slot_gfx::TexId, slot_gfx::TexId)>,
    home: [(slot_gfx::TexId, slot_gfx::TexId); slot_ui::bitmaps::CONSOLE_SLOTS],
    cart: Option<&slot_store::Cart>,
) -> Option<(slot_gfx::TexId, slot_gfx::TexId)> {
    faces?;
    // No cart yet (a fresh install): the GBA's bar, in the chosen theme
    // (Siham 2026-11-09). The old plain bar is no longer shown.
    Some(home[cart.map_or(GBA_SLOT, slot_ui::bitmaps::console_slot_family)])
}

/// What closes the slot a cart goes into: the NES flap, the Super Nintendo's
/// flaps, the Mega Drive's doors, the Famicom's open slot. None for the GBA /
/// Game Boy bar and for custom theme colours.
fn pick_closer(
    faces: Option<(slot_gfx::TexId, slot_gfx::TexId)>,
    closers: [Option<slot_ui::SlotCloser>; 4],
    cart: Option<&slot_store::Cart>,
) -> Option<slot_ui::SlotCloser> {
    faces?;
    closers.get(cart.and_then(slot_ui::bitmaps::home_slot_family)?).copied().flatten()
}

/// The screen columns the core picker covers at `progress`.
fn picker_span(shelf: &Shelf, progress: f32) -> [f32; 2] {
    let (rest, scale) = shelf.selected_at();
    let body = shelf.carts.get(shelf.index).map_or(slot_ui::Body::Gba, slot_ui::body_of);
    slot_ui::picker_span_body(body, slot_ui::shelf_cart_body(body, rest, scale), progress)
}

#[cfg(test)]
mod ui_feedback_tests;
#[cfg(test)]
mod settings_pages_tests;

#[cfg(test)]
mod link_hardware_tests;

mod bridge;
mod controls_ui;
mod menu_look;
mod cheats_ui;
mod cart_studio;
mod cart_library;
mod apps_page;
mod romm;
mod carousel_delete;
mod touch;
mod pokedaisy_hud;
mod shelves_grid;
mod label_scene;
mod cart_share;
mod collection_picker;
mod collection_session;
mod organizer_ui;
mod ra_popup;
mod startup;
mod keys;
mod frame_steps;
mod events;
mod themes_ui;
mod wallpaper_ui;
mod status_bar;
mod hotkeys;
mod link_menu;
mod core_picker_ui;
mod disc_picker_ui;
mod carousel;
mod game_options;
mod menu_pages;
mod menu_draw;
mod library_ui;
mod lid;
mod states_ui;
mod launch;
use startup::StartPicture;
use carousel_delete::VIDEO_RACK;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use bridge::exercise_session_graphics_recovery;

/// Every row of every Settings and game menu shows its value, on every
/// screen shape and for every choice the row cycles through. A key missing
/// from setting_face would draw a blank value (the NES/SNES/MD Shader row,
/// 2026-11-04, after the Default Core rows on 2026-11-02).
#[cfg(test)]
mod texture_pool_tests;

#[cfg(test)]
mod settings_value_tests;

#[cfg(all(test, target_os = "linux"))]
mod library_update_tests;


#[cfg(test)]
mod hotkey_eject_tests;

#[cfg(test)]
mod audio_and_refresh_parity_tests;

/// The shelf's message says with its icon what just happened: a long one is
/// a warning, a favourite a star, a hidden game an eye, and so on.
fn shelf_feedback_glyph(words: &str, long: bool) -> slot_ui::FeedbackGlyph {
    use slot_ui::FeedbackGlyph as G;
    let lower = words.to_ascii_lowercase();
    let has = |any: &[&str]| any.iter().any(|w| lower.contains(w));
    // Something failed or is missing: a warning, whatever it is about.
    if long || has(&["couldn't", "can't", "cannot", "failed", "isn't", "not available", "unavailable",
        "needs ", "need ", " first", "lost", "no access", "disconnected", "incompatible", " must"])
        || lower.starts_with("insert ") { G::Warning }
    // What it is about, when one picture says it.
    else if has(&["favorite"]) { G::Star }
    else if has(&["hidden"]) || lower.starts_with("hide") { G::Hidden }
    else if lower.starts_with("removed from") { G::Remove }
    else if lower.starts_with("added to") { G::Add }
    else if has(&["order saved"]) { G::Move }
    else if has(&["achievement"]) { G::Trophy }
    else if has(&["run-ahead"]) { G::Speed }
    else if has(&["shader"]) { G::Palette }
    else if has(&["sets the sun"]) { G::Sun }
    else if has(&["save protected", "save kept"]) { G::Save }
    else if has(&["multiplayer", "link", "play solo", "controller 2"]) { G::Link }
    // Done.
    else if has(&["shared", "saved", "reset to default", "updated", "removed", "deleted", "copied",
        " ready", "shown", "kept"]) { G::Check }
    // A hint or a plain fact.
    else { G::Info }
}

#[cfg(test)]
mod feedback_glyph_tests;

/// The original's hold times (slot-input gesture.rs): Y 485 ms, SELECT 600 ms.
/// L2 / R2 between the systems and the collections on the carousel: as
/// Shelves' groups, the new row slides in from the side as it appears.
const GROUP_SLIDE_S: f32 = 0.3;
const GROUP_SLIDE_PX: f32 = 80.0;

/// Draws moved sideways by `dx` and faded to `alpha` (a row going or coming).
fn shift_draws(draws: &mut [Draw], dx: f32, alpha: f32) {
    for draw in draws {
        match draw {
            Draw::Rect { x, colour, .. } => { *x += dx; colour[3] *= alpha; }
            Draw::Tex { x, alpha: a, .. } | Draw::Turned { x, alpha: a, .. } => { *x += dx; *a *= alpha; }
            Draw::Quad { corners, alpha: a, .. } => { for c in corners.iter_mut() { c[0] += dx; } *a *= alpha; }
            _ => {}
        }
    }
}

fn organizer_hold_ms(code: i32) -> u64 { if matches!(code, 99 | 100) { 485 } else { 600 } }
