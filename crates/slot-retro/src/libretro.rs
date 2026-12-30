use std::cell::Cell;
use std::ffi::{c_char, c_int, c_uint, c_void, CString};
use std::marker::PhantomData;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

use libloading::Library;

use crate::core::{AvInfo, ButtonMask, CoreError, PdHud, RetroCore, Sticks, Throttle, GBA_H, GBA_W};
use crate::ffi::*;
use crate::link::Link;
use crate::rumble::Rumble;
use crate::sensors;

const VIDEO_BYTES: usize = (GBA_W * GBA_H * 4) as usize;
/// Largest frame a core hands over at its own size: SNES hi-res and PAL
/// Mega Drive interlaced (512), PokeDaisy's widest canvas (640x480), and
/// PS1 interlaced hi-res (640x480 NTSC, 640x512 PAL).
const NATIVE_MAX: u32 = 720;

static LIVE: AtomicBool = AtomicBool::new(false);
// Run-Ahead "second instance": one private prediction copy of the core,
// loaded from a separate file so it owns its own globals.
static SECONDARY_LIVE: AtomicBool = AtomicBool::new(false);

// Libretro's implicit pixel format is 0RGB1555, not XRGB8888.
// Pinned bsnes emits this 16-bit format without SET_PIXEL_FORMAT.
#[derive(Copy, Clone, PartialEq, Eq, Default)]
enum PixelFormat {
    #[default]
    Rgb1555,
    Xrgb8888,
    Rgb565,
}

struct Host {
    video: Vec<u8>,
    /// false: frames are centred in the 240x160 Game Boy Advance canvas.
    /// true: each frame keeps the size the core gave it (home consoles).
    native: bool,
    frame: (u32, u32),
    /// The core's display aspect, from its geometry (0: not reported).
    aspect: f32,
    /// SET_ROTATION: the core's picture turned by this many 90° steps
    /// counter-clockwise (an upright Lynx game in Beetle Lynx). Native
    /// frames only; the aspect the core reports is the turned picture's.
    rotation: u8,
    /// The frame before it is turned, reused.
    unturned: Vec<u8>,
    /// Timing the core changed with SET_SYSTEM_AV_INFO, not yet read.
    timing: Option<(f64, f64)>,
    format: PixelFormat,
    audio: Vec<i16>,
    inputs: [u16; 2],
    sticks: [Sticks; 2],
    /// A second local player's buttons (NES, SNES, Mega Drive) for solo frames.
    port2: u16,
    /// The finger on the picture, as libretro's pointer reads it: x, y
    /// (-0x7fff to 0x7fff) and whether it is down (PokeDaisy's touch).
    pointer: (i16, i16, bool),
    // Borrowed memory descriptors, valid only while game/core are loaded.
    memory: Vec<MemoryDescriptor>,
    system_dir: CString,
    save_dir: CString,
    rumble: Rumble,
    asked_for_rumble: bool,
    suppress_speculative_rumble: bool,
    sensors: sensors::Enabled,
    netpacket: Option<NetpacketCallback>,
    net: Link,
    net_peer: Option<u16>,
    audio_status: Option<AudioBufferStatusFn>,
    disk_control: Option<DiskControlExtCallback>,
    options: std::collections::HashMap<String, std::ffi::CString>,
    options_dirty: bool,
    declared: std::collections::HashMap<String, Vec<String>>,
    /// Each declared option's description, as the core named it.
    declared_desc: std::collections::HashMap<String, String>,
    /// PokeDaisy's own commands and slot.'s to it, answered for it alone.
    pd: PdHost,
    /// The core ended the game (SHUTDOWN).
    shut_down: bool,
}

/// What PokeDaisy and slot. say to each other (cores/pokedaisy).
#[derive(Default)]
struct PdHost {
    enabled: bool,
    throttle: c_uint,
    hold: bool,
    view: Option<String>,
    menu: bool,
    /// The HUD as it came (ARGB8888) and its box, to tell a change.
    hud_raw: Vec<u32>,
    hud_meta: (bool, (u32, u32), [i32; 4], i32),
    hud_changed: bool,
    /// The core read the finger down since it was put down: a lift waits
    /// for that, so a tap shorter than a frame still reaches it.
    pointer_read: bool,
    pointer_lift: bool,
}

/// PD_ENV_SET_HUD: the HUD kept when it changed. True for PokeDaisy alone,
/// so it draws the HUD in its own picture for any other core's frontend.
unsafe fn pd_set_hud(h: &mut Host, data: *const c_void) -> bool {
    if !h.pd.enabled { return false; }
    if data.is_null() { return true; }
    if (*(data as *const PdHudMessage)).active == PD_ENV_PROBE {
        // PokeDaisy 1.7.0 hands its HUD over only to a host that answers 1.
        (*(data as *mut PdHudMessage)).active = 1;
        return true;
    }
    let m = &*(data as *const PdHudMessage);
    let active = m.active != 0 && !m.pixels.is_null() && (1..=1024).contains(&m.src_w)
        && (1..=1024).contains(&m.src_h) && m.w > 0 && m.h > 0;
    let size = if active { (m.src_w as u32, m.src_h as u32) } else { (0, 0) };
    let pixels: &[u32] = if active {
        std::slice::from_raw_parts(m.pixels, (size.0 * size.1) as usize)
    } else { &[] };
    let meta = (active, size, [m.x, m.y, m.w, m.h], m.pct);
    if meta == h.pd.hud_meta && pixels == &h.pd.hud_raw[..] { return true; }
    h.pd.hud_meta = meta;
    h.pd.hud_raw.clear();
    h.pd.hud_raw.extend_from_slice(pixels);
    h.pd.hud_changed = true;
    true
}

thread_local! {
    static ACTIVE: Cell<*mut Host> = const { Cell::new(ptr::null_mut()) };
}

struct Active<'a>(PhantomData<&'a mut Host>);

impl Active<'_> {
    fn bind(host: &mut Host) -> Active<'_> {
        ACTIVE.with(|a| a.set(host as *mut Host));
        Active(PhantomData)
    }
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.set(ptr::null_mut()));
    }
}

unsafe fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    let p = ACTIVE.with(|a| a.get());
    if p.is_null() {
        return None;
    }
    Some(f(&mut *p))
}

/// A core's warnings and errors, to Android's log as "SlotCore": what a
/// black screen on one handheld says (TdZink's Pocket Block, Siham
/// 2026-11-16). The log call is variadic and stable Rust can't read its
/// arguments, so the message is its format string (`Unsupported mapper %d`),
/// which says enough. Never more than a few lines a second: some cores warn
/// on every frame. Debug and info messages stay quiet, as before.
unsafe extern "C" fn log_core(level: c_uint, fmt: *const c_char) {
    use std::sync::atomic::{AtomicU32, AtomicU64};
    const WARN: c_uint = 2;
    const PER_SECOND: u32 = 8;
    static SECOND: AtomicU64 = AtomicU64::new(0);
    static LINES: AtomicU32 = AtomicU32::new(0);
    if level < WARN || fmt.is_null() { return; }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|t| t.as_secs()).unwrap_or(0);
    if SECOND.swap(now, Ordering::Relaxed) != now { LINES.store(0, Ordering::Relaxed); }
    if LINES.fetch_add(1, Ordering::Relaxed) >= PER_SECOND { return; }
    let text = std::ffi::CStr::from_ptr(fmt).to_string_lossy();
    let text: String = text.trim().chars().take(300).collect();
    if text.is_empty() { return; }
    let line = format!("{} {text}", if level > WARN { "error:" } else { "warning:" });
    #[cfg(target_os = "android")]
    {
        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
        }
        if let Ok(line) = CString::new(line) {
            // 5 = ANDROID_LOG_WARN, 6 = ANDROID_LOG_ERROR.
            __android_log_write(if level > WARN { 6 } else { 5 }, c"SlotCore".as_ptr(), line.as_ptr());
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("SlotCore: {line}");
}

unsafe extern "C" fn set_rumble_state(port: c_uint, effect: c_uint, strength: u16) -> bool {
    with_host(|h| {
        // Speculative input prediction must never change real Android motor
        // state. The host callback can outlive the predicted video frame.
        if h.suppress_speculative_rumble { true }
        else { h.rumble.set(port, effect, strength) }
    }).unwrap_or(false)
}

unsafe extern "C" fn set_sensor_state(port: c_uint, action: c_uint, _rate: c_uint) -> bool {
    port == 0 && with_host(|h| h.sensors.action(action)).unwrap_or(false)
}

unsafe extern "C" fn get_sensor_input(port: c_uint, id: c_uint) -> f32 {
    if port != 0 { return 0.0; }
    with_host(|h| h.sensors.input(id)).unwrap_or(0.0)
}

/// slot.'s own environment call: an HTTP fetch to a file, which the
/// player's own PICO-8 (cores/pico8real) uses for Splore's wget. Not libretro's.
const SLOT_GET_HTTP: c_uint = 0x20000 | 0x5038;
#[repr(C)]
struct SlotHttp {
    get: unsafe extern "C" fn(*const c_char, *const c_char, *const c_char) -> c_int,
}
/// Fetch `url` (POSTing the file at the second path, if any) into the file
/// at the third path; true when it arrived.
pub type HttpHook = fn(&str, Option<&std::path::Path>, &std::path::Path) -> bool;
static HTTP_HOOK: std::sync::OnceLock<HttpHook> = std::sync::OnceLock::new();
/// The frontend's HTTP fetch for cores that ask with SLOT_GET_HTTP.
pub fn set_http_hook(hook: HttpHook) { let _ = HTTP_HOOK.set(hook); }
unsafe extern "C" fn slot_http_get(url: *const c_char, post: *const c_char, out: *const c_char) -> c_int {
    let (Some(hook), false, false) = (HTTP_HOOK.get(), url.is_null(), out.is_null()) else { return -1 };
    let text = |p: *const c_char| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned();
    let post = (!post.is_null()).then(|| std::path::PathBuf::from(text(post)));
    if hook(&text(url), post.as_deref(), std::path::Path::new(&text(out))) { 0 } else { -1 }
}

unsafe extern "C" fn environment(cmd: c_uint, data: *mut c_void) -> bool {
    match cmd {
        SLOT_GET_HTTP => {
            if data.is_null() || HTTP_HOOK.get().is_none() { return false; }
            (data as *mut SlotHttp).write(SlotHttp { get: slot_http_get });
            true
        }
        SET_MEMORY_MAPS => {
            if data.is_null() { return false; }
            let map = &*(data as *const MemoryMap);
            if map.num_descriptors > 1024 ||
               (map.num_descriptors != 0 && map.descriptors.is_null()) { return false; }
            with_host(|h| {
                h.memory = if map.num_descriptors == 0 { Vec::new() }
                    else { std::slice::from_raw_parts(map.descriptors,
                        map.num_descriptors as usize).to_vec() };
            }).is_some()
        }
        PD_ENV_SET_HUD => with_host(|h| pd_set_hud(h, data)).unwrap_or(false),
        SLOT_ENV_VIEW => with_host(|h| {
            if !h.pd.enabled || data.is_null() { return false; }
            let view = std::ffi::CStr::from_ptr(data as *const c_char).to_string_lossy().into_owned();
            // The core's option follows the companion's pick, unflagged:
            // a later options change must not put the old view back.
            if let Ok(value) = CString::new(view.as_str()) {
                h.options.insert("pokedaisy_aspect".to_string(), value);
            }
            h.pd.view = Some(view);
            true
        }).unwrap_or(false),
        SLOT_ENV_MENU => with_host(|h| {
            if !h.pd.enabled || data.is_null() { return false; }
            h.pd.menu = *(data as *const bool);
            true
        }).unwrap_or(false),
        SLOT_ENV_HOLD => with_host(|h| {
            if !h.pd.enabled || data.is_null() { return false; }
            *(data as *mut bool) = h.pd.hold;
            true
        }).unwrap_or(false),
        GET_THROTTLE_STATE => with_host(|h| {
            if !h.pd.enabled || data.is_null() { return false; }
            let state = &mut *(data as *mut ThrottleState);
            state.mode = h.pd.throttle;
            state.rate = if h.pd.throttle == THROTTLE_FAST_FORWARD { 0.0 } else { 60.0 };
            true
        }).unwrap_or(false),
        GET_FASTFORWARDING => with_host(|h| {
            if !h.pd.enabled || data.is_null() { return false; }
            *(data as *mut bool) = h.pd.throttle == THROTTLE_FAST_FORWARD;
            true
        }).unwrap_or(false),
        SHUTDOWN => with_host(|h| h.shut_down = true).is_some(),
        GET_CAN_DUPE => {
            if data.is_null() {
                return false;
            }
            *(data as *mut bool) = true;
            true
        }
        SET_PIXEL_FORMAT => {
            if data.is_null() {
                return false;
            }
            let want = match *(data as *const c_uint) {
                PIXEL_FORMAT_0RGB1555 => PixelFormat::Rgb1555,
                PIXEL_FORMAT_XRGB8888 => PixelFormat::Xrgb8888,
                PIXEL_FORMAT_RGB565 => PixelFormat::Rgb565,
                _ => return false,
            };
            with_host(|h| h.format = want).is_some()
        }
        GET_SYSTEM_DIRECTORY | GET_SAVE_DIRECTORY | GET_CORE_ASSETS_DIRECTORY => {
            if data.is_null() {
                return false;
            }
            with_host(|h| {
                let dir = if cmd == GET_SAVE_DIRECTORY {
                    &h.save_dir
                } else {
                    &h.system_dir
                };
                *(data as *mut *const c_char) = dir.as_ptr();
                true
            })
            .unwrap_or(false)
        }
        GET_LANGUAGE => {
            if data.is_null() {
                return false;
            }
            // RETRO_LANGUAGE_ENGLISH = 0.
            *(data as *mut c_uint) = 0;
            true
        }
        GET_INPUT_BITMASKS | SET_CONTROLLER_INFO | SET_INPUT_DESCRIPTORS => true,
        GET_CORE_OPTIONS_VERSION => {
            if data.is_null() {
                return false;
            }
            *(data as *mut c_uint) = 2;
            true
        }
        SET_CORE_OPTIONS => {
            let defs = data as *const CoreOptionDefinition;
            store_core_options_v1(defs)
        }
        SET_CORE_OPTIONS_INTL => {
            let defs = if data.is_null() {
                ptr::null()
            } else {
                (*(data as *const CoreOptionsIntl)).us as *const CoreOptionDefinition
            };
            store_core_options_v1(defs)
        }
        SET_CORE_OPTIONS_V2 => {
            let defs = if data.is_null() {
                ptr::null()
            } else {
                (*(data as *const CoreOptionsV2)).definitions as *const CoreOptionV2Definition
            };
            store_core_options_v2(defs)
        }
        SET_CORE_OPTIONS_V2_INTL => {
            let defs = if data.is_null() {
                ptr::null()
            } else {
                let us = (*(data as *const CoreOptionsV2Intl)).us;
                if us.is_null() {
                    ptr::null()
                } else {
                    (*us).definitions as *const CoreOptionV2Definition
                }
            };
            store_core_options_v2(defs)
        }
        GET_DISK_CONTROL_INTERFACE_VERSION => {
            if data.is_null() {
                return false;
            }
            *(data as *mut c_uint) = 1;
            true
        }
        SET_DISK_CONTROL_INTERFACE => {
            if data.is_null() {
                return with_host(|h| h.disk_control = None).is_some();
            }
            let cb = ptr::read(data as *const DiskControlCallback);
            with_host(|h| h.disk_control = Some(DiskControlExtCallback::from_legacy(cb))).is_some()
        }
        SET_DISK_CONTROL_EXT_INTERFACE => {
            if data.is_null() {
                return with_host(|h| h.disk_control = None).is_some();
            }
            let cb = ptr::read(data as *const DiskControlExtCallback);
            with_host(|h| h.disk_control = Some(cb)).is_some()
        }
        SET_ROTATION => {
            if data.is_null() {
                return false;
            }
            let steps = (*(data as *const c_uint) % 4) as u8;
            with_host(|h| h.rotation = steps).is_some()
        }
        SET_GEOMETRY => {
            if data.is_null() {
                return false;
            }
            let geometry = &*(data as *const GameGeometry);
            with_host(|h| h.aspect = display_aspect(geometry)).is_some()
        }
        SET_SYSTEM_AV_INFO => {
            if data.is_null() {
                return false;
            }
            let av = &*(data as *const SystemAvInfo);
            with_host(|h| {
                h.aspect = display_aspect(&av.geometry);
                h.timing = Some((av.timing.fps, av.timing.sample_rate));
            }).is_some()
        }
        GET_VARIABLE => {
            if data.is_null() {
                return false;
            }
            let var = &mut *(data as *mut Variable);
            if var.key.is_null() {
                return false;
            }
            let Ok(key) = std::ffi::CStr::from_ptr(var.key).to_str() else {
                return false;
            };
            with_host(|h| match h.options.get(key) {
                Some(value) => {
                    var.value = value.as_ptr();
                    true
                }
                None => {
                    var.value = ptr::null();
                    false
                }
            })
            .unwrap_or(false)
        }
        GET_VARIABLE_UPDATE => {
            if data.is_null() {
                return false;
            }
            with_host(|h| {
                *(data as *mut bool) = h.options_dirty;
                h.options_dirty = false;
                true
            })
            .unwrap_or(false)
        }
        SET_VARIABLES => {
            if data.is_null() {
                return with_host(|h| {
                    h.declared.clear();
                    h.declared_desc.clear();
                })
                .is_some();
            }
            let mut list = std::collections::HashMap::new();
            let mut descs = std::collections::HashMap::new();
            let mut p = data as *const Variable;
            for _ in 0..4096 {
                let var = &*p;
                if var.key.is_null() {
                    break;
                }
                let Ok(key) = std::ffi::CStr::from_ptr(var.key).to_str() else {
                    break;
                };
                if !var.value.is_null() {
                    if let Some((desc, _)) = std::ffi::CStr::from_ptr(var.value).to_str().ok()
                        .and_then(|v| v.split_once(';')) {
                        descs.insert(key.to_string(), desc.trim().to_string());
                    }
                }
                let values = if var.value.is_null() {
                    Vec::new()
                } else {
                    std::ffi::CStr::from_ptr(var.value)
                        .to_str()
                        .ok()
                        .and_then(|v| v.split_once(';'))
                        .map(|(_, values)| {
                            values
                                .trim()
                                .split('|')
                                .map(|s| s.trim().to_string())
                                .collect()
                        })
                        .unwrap_or_default()
                };
                list.insert(key.to_string(), values);
                p = p.add(1);
            }
            with_host(|h| { h.declared = list; h.declared_desc = descs; }).is_some()
        }
        GET_RUMBLE_INTERFACE => {
            if data.is_null() {
                return false;
            }
            with_host(|h| {
                h.asked_for_rumble = true;
                (*(data as *mut RumbleInterface)).set_rumble_state = set_rumble_state;
            })
            .is_some()
        }
        GET_SENSOR_INTERFACE => {
            if data.is_null() {
                return false;
            }
            *(data as *mut SensorInterface) = SensorInterface { set_sensor_state, get_sensor_input };
            true
        }
        GET_LOG_INTERFACE => {
            if data.is_null() {
                return false;
            }
            (*(data as *mut LogCallback)).log = log_core as *const c_void;
            true
        }
        SET_AUDIO_BUFFER_STATUS_CALLBACK => {
            if data.is_null() {
                return with_host(|h| h.audio_status = None).is_some();
            }
            let cb = std::ptr::read(data as *const AudioBufferStatusCallback);
            with_host(|h| h.audio_status = cb.callback).is_some()
        }
        SET_NETPACKET_INTERFACE => {
            if data.is_null() {
                return with_host(|h| h.netpacket = None).is_some();
            }
            with_host(|h| {
                h.netpacket = Some(std::ptr::read(data as *const NetpacketCallback));
            })
            .is_some()
        }
        _ => false,
    }
}

unsafe fn parse_option_values(values: &[CoreOptionValue; NUM_CORE_OPTION_VALUES_MAX]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in values {
        if entry.value.is_null() {
            break;
        }
        if let Ok(value) = std::ffi::CStr::from_ptr(entry.value).to_str() {
            out.push(value.to_string());
        }
    }
    out
}

unsafe fn store_core_options_from<T>(
    defs: *const T,
    mut extract: impl FnMut(&T) -> Option<(&str, Option<&str>, &[CoreOptionValue; NUM_CORE_OPTION_VALUES_MAX])>,
) -> bool {
    if defs.is_null() {
        return with_host(|h| {
            h.declared.clear();
            h.declared_desc.clear();
        })
        .is_some();
    }
    let mut list = std::collections::HashMap::new();
    let mut descs = std::collections::HashMap::new();
    let mut p = defs;
    for _ in 0..4096 {
        let Some((key, desc, values)) = extract(&*p) else {
            break;
        };
        if let Some(d) = desc {
            descs.insert(key.to_string(), d.trim().to_string());
        }
        list.insert(key.to_string(), parse_option_values(values));
        p = p.add(1);
    }
    with_host(|h| {
        h.declared = list;
        h.declared_desc = descs;
    })
    .is_some()
}

unsafe fn store_core_options_v1(defs: *const CoreOptionDefinition) -> bool {
    store_core_options_from(defs, |def| {
        if def.key.is_null() {
            return None;
        }
        let key = std::ffi::CStr::from_ptr(def.key).to_str().ok()?;
        let desc = (!def.desc.is_null())
            .then(|| std::ffi::CStr::from_ptr(def.desc).to_str().ok())
            .flatten();
        Some((key, desc, &def.values))
    })
}

unsafe fn store_core_options_v2(defs: *const CoreOptionV2Definition) -> bool {
    store_core_options_from(defs, |def| {
        if def.key.is_null() {
            return None;
        }
        let key = std::ffi::CStr::from_ptr(def.key).to_str().ok()?;
        let desc_ptr = if !def.desc.is_null() {
            def.desc
        } else {
            def.desc_categorized
        };
        let desc = (!desc_ptr.is_null())
            .then(|| std::ffi::CStr::from_ptr(desc_ptr).to_str().ok())
            .flatten();
        Some((key, desc, &def.values))
    })
}

fn host_disc_count(host: &Host) -> usize {
    host.disk_control
        .as_ref()
        .and_then(|cb| cb.get_num_images)
        .map_or(0, |get_num| unsafe { get_num() as usize })
}

fn host_disc_index(host: &Host) -> usize {
    host.disk_control
        .as_ref()
        .and_then(|cb| cb.get_image_index)
        .map_or(0, |get_index| unsafe { get_index() as usize })
}

fn host_disc_label(host: &Host, index: usize) -> Option<String> {
    let get_label = host.disk_control.as_ref()?.get_image_label?;
    let mut buf = [0u8; 512];
    let ok = unsafe { get_label(index as c_uint, buf.as_mut_ptr() as *mut c_char, buf.len()) };
    if !ok {
        return None;
    }
    if let Some(last) = buf.last_mut() {
        *last = 0;
    }
    let text = std::ffi::CStr::from_bytes_until_nul(&buf)
        .ok()?
        .to_str()
        .ok()?
        .trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn host_swap_disc(host: &mut Host, index: usize) -> Result<(), CoreError> {
    let Some(cb) = host.disk_control else {
        return Err(CoreError::Unsupported("core has no disc tray".into()));
    };
    let Some(set_eject) = cb.set_eject_state else {
        return Err(CoreError::Unsupported("core cannot open disc tray".into()));
    };
    let Some(set_index) = cb.set_image_index else {
        return Err(CoreError::Unsupported("core cannot select disc".into()));
    };
    if let Some(get_num) = cb.get_num_images {
        let count = unsafe { get_num() as usize };
        if index >= count {
            return Err(CoreError::State(format!(
                "disc index {index} out of range (0..{count})"
            )));
        }
    }
    let _active = Active::bind(host);
    let already_open = cb.get_eject_state.is_some_and(|get| unsafe { get() });
    if !already_open && !unsafe { set_eject(true) } {
        return Err(CoreError::State("failed to open disc tray".into()));
    }
    if !unsafe { set_index(index as c_uint) } {
        let _ = unsafe { set_eject(false) };
        return Err(CoreError::State(format!(
            "failed to select disc {}",
            index + 1
        )));
    }
    if !unsafe { set_eject(false) } {
        return Err(CoreError::State("failed to close disc tray".into()));
    }
    Ok(())
}

// gpSP 5819380c deliberately sets poll=NULL. In libretro's ABI it is an
// OPTIONAL host poll callback; start/receive/stop are what actual games need.
fn netpacket_ready(cb: &NetpacketCallback) -> bool {
    cb.start.is_some() && cb.receive.is_some() && cb.stop.is_some()
}

unsafe extern "C" fn netpacket_send(
    _flags: c_int,
    buf: *const c_void,
    len: usize,
    _client_id: u16,
) {
    if buf.is_null() || len == 0 {
        return;
    }
    let bytes = std::slice::from_raw_parts(buf as *const u8, len).to_vec();
    with_host(|h| h.net.push_outbound(bytes));
}

unsafe extern "C" fn netpacket_poll_receive() {
    let Some((receive, net, client_id)) = with_host(|h| {
        let receive = h.netpacket.as_ref().and_then(|cb| cb.receive)?;
        let client_id = h.net_peer?;
        Some((receive, h.net.clone(), client_id))
    })
    .flatten() else {
        return;
    };
    if !net.is_active() {
        return;
    }
    while let Some(packet) = net.take_inbound() {
        receive(packet.as_ptr() as *const c_void, packet.len(), client_id);
    }
}

unsafe fn begin_link(client_id: u16) -> bool {
    let Some(start) = with_host(|h| h.netpacket.as_ref().and_then(|cb| cb.start)).flatten() else {
        return false;
    };
    start(client_id, netpacket_send, netpacket_poll_receive);

    let peer = 1u16.wrapping_sub(client_id);
    let connected = with_host(|h| {
        h.net_peer = Some(peer);
        h.netpacket.as_ref().and_then(|cb| cb.connected)
    }).flatten();
    // gpSP returns false if the actual serial mode cannot accept a peer.
    // Calling 'disconnected' here would decrement its client counter even
    // though connected never incremented it; stop directly instead.
    if connected.is_some_and(|callback| !callback(peer)) {
        let stop = with_host(|h| {
            h.net_peer = None;
            h.net.set_active(false);
            h.net.clear();
            h.netpacket.as_ref().and_then(|cb| cb.stop)
        }).flatten();
        if let Some(stop) = stop { stop(); }
        return false;
    }
    with_host(|h| h.net.set_active(true));
    true
}

unsafe fn halt_link() {
    let Some((stop, peer, disconnected)) = with_host(|h| {
        let stop = h.netpacket.as_ref().and_then(|cb| cb.stop);
        let peer = h.net_peer.take();
        let disconnected = h.netpacket.as_ref().and_then(|cb| cb.disconnected);
        (stop, peer, disconnected)
    }) else {
        return;
    };
    if let (Some(peer), Some(disconnected)) = (peer, disconnected) {
        disconnected(peer);
    }
    if let Some(stop) = stop {
        stop();
    }
}

unsafe fn drain_link() {
    let Some((receive, poll, net, client_id)) = with_host(|h| {
        let cb = h.netpacket.as_ref()?;
        let client_id = h.net_peer?;
        Some((cb.receive, cb.poll, h.net.clone(), client_id))
    })
    .flatten() else {
        return;
    };
    if !net.is_active() {
        return;
    }
    if let Some(receive) = receive {
        while let Some(packet) = net.take_inbound() {
            receive(packet.as_ptr() as *const c_void, packet.len(), client_id);
        }
    }
    if let Some(poll) = poll {
        poll();
    }
}

unsafe fn report_audio_status(skip: bool) {
    let Some(status) = with_host(|h| h.audio_status).flatten() else {
        return;
    };
    status(true, if skip { 0 } else { 100 }, skip);
}

// Copy libretro's default 16-bit 0RGB1555 pixels into Slot's
// blue/green/red/unused 32-bit framebuffer, preserving the row pitch.
unsafe fn copy_rgb1555(src: *const u8, dst: &mut [u8]) {
    for (x, out) in dst.chunks_exact_mut(4).enumerate() {
        let pixel = unsafe { ptr::read_unaligned((src as *const u16).add(x)) };
        let red = ((pixel >> 10) & 31) as u8;
        let green = ((pixel >> 5) & 31) as u8;
        let blue = (pixel & 31) as u8;
        out[0] = (blue << 3) | (blue >> 2);
        out[1] = (green << 3) | (green >> 2);
        out[2] = (red << 3) | (red >> 2);
        out[3] = 0;
    }
}

unsafe extern "C" fn video_refresh(
    data: *const c_void,
    width: c_uint,
    height: c_uint,
    pitch: usize,
) {
    if data.is_null() {
        return;
    }
    with_host(|h| {
        if h.native {
            copy_native_frame(h, data, width, height, pitch);
            return;
        }
        let cols = width.min(GBA_W) as usize;
        let rows = height.min(GBA_H) as usize;
        let ox = (GBA_W as usize - cols) / 2;
        let oy = (GBA_H as usize - rows) / 2;
        if cols != GBA_W as usize || rows != GBA_H as usize {
            h.video.fill(0);
        }
        for y in 0..rows {
            let src = (data as *const u8).add(y * pitch);
            let row = ((y + oy) * GBA_W as usize + ox) * 4;
            match h.format {
                PixelFormat::Rgb1555 => {
                    copy_rgb1555(src, &mut h.video[row..row + cols * 4]);
                }
                PixelFormat::Xrgb8888 => {
                    ptr::copy_nonoverlapping(src, h.video.as_mut_ptr().add(row), cols * 4);
                }
                PixelFormat::Rgb565 => {
                    for x in 0..cols {
                        let p = ptr::read_unaligned((src as *const u16).add(x));
                        let r = ((p >> 11) & 0x1f) as u8;
                        let g = ((p >> 5) & 0x3f) as u8;
                        let b = (p & 0x1f) as u8;
                        let o = row + x * 4;
                        h.video[o] = (b << 3) | (b >> 2);
                        h.video[o + 1] = (g << 2) | (g >> 4);
                        h.video[o + 2] = (r << 3) | (r >> 2);
                        h.video[o + 3] = 0;
                    }
                }
            }
        }
    });
}

/// libretro's aspect_ratio, or the frame's own shape when it gives none.
fn display_aspect(geometry: &GameGeometry) -> f32 {
    if geometry.aspect_ratio > 0.0 {
        geometry.aspect_ratio
    } else if geometry.base_height > 0 {
        geometry.base_width as f32 / geometry.base_height as f32
    } else {
        0.0
    }
}

/// A home console frame at its own size, packed as XRGB8888 rows.
unsafe fn copy_native_frame(h: &mut Host, data: *const c_void, width: c_uint, height: c_uint,
    pitch: usize)
{
    let cols = width.min(NATIVE_MAX) as usize;
    let rows = height.min(NATIVE_MAX) as usize;
    if cols == 0 || rows == 0 {
        return;
    }
    h.frame = (cols as u32, rows as u32);
    let need = cols * rows * 4;
    if h.video.len() != need {
        h.video.clear();
        h.video.reserve(need);
        // SAFETY: Every match arm below overwrites all cols*rows*4 bytes.
        h.video.set_len(need);
    }
    for y in 0..rows {
        let src = (data as *const u8).add(y * pitch);
        let row = y * cols * 4;
        match h.format {
            PixelFormat::Rgb1555 => {
                copy_rgb1555(src, &mut h.video[row..row + cols * 4]);
            }
            PixelFormat::Xrgb8888 => {
                ptr::copy_nonoverlapping(src, h.video.as_mut_ptr().add(row), cols * 4);
            }
            PixelFormat::Rgb565 => {
                let out = &mut h.video[row..row + cols * 4];
                for (x, o) in out.chunks_exact_mut(4).enumerate() {
                    let p = ptr::read_unaligned((src as *const u16).add(x));
                    let r = ((p >> 11) & 0x1f) as u8;
                    let g = ((p >> 5) & 0x3f) as u8;
                    let b = (p & 0x1f) as u8;
                    o[0] = (b << 3) | (b >> 2);
                    o[1] = (g << 2) | (g >> 4);
                    o[2] = (r << 3) | (r >> 2);
                    o[3] = 0;
                }
            }
        }
    }
    if h.rotation != 0 {
        turn_frame(h, cols, rows);
    }
}

/// Turns the packed frame `h.video` (cols x rows) by `h.rotation` 90° steps
/// counter-clockwise, as RetroArch does for SET_ROTATION.
fn turn_frame(h: &mut Host, cols: usize, rows: usize) {
    std::mem::swap(&mut h.video, &mut h.unturned);
    h.video.resize(cols * rows * 4, 0);
    let (out_w, out_h) = if h.rotation % 2 == 1 { (rows, cols) } else { (cols, rows) };
    for y in 0..rows {
        for x in 0..cols {
            let (nx, ny) = match h.rotation {
                1 => (y, cols - 1 - x),
                2 => (cols - 1 - x, rows - 1 - y),
                _ => (rows - 1 - y, x),
            };
            let from = (y * cols + x) * 4;
            let to = (ny * out_w + nx) * 4;
            h.video[to..to + 4].copy_from_slice(&h.unturned[from..from + 4]);
        }
    }
    h.frame = (out_w as u32, out_h as u32);
}

// F9: return the last committed PCM Vec to libretro for the next frame.
// A frame typically contains only ~1–2 KiB of PCM. mem::take() alone forces
// a new heap allocation on every 59.7Hz callback; this reuses that capacity
// without changing PCM content, ordering, sample rate, FF or AudioTrack.
fn recycle_committed_pcm(destination: &mut Vec<i16>, mut buffer: Vec<i16>) {
    // Never override audio that arrived from a native callback after take.
    if !destination.is_empty() { return; }
    // Do not retain an unexpectedly large audio burst forever. Normal GBA
    // PCM buffers are far below 32,768 shorts (64 KiB).
    if buffer.capacity() > 32_768 { return; }
    buffer.clear();
    if buffer.capacity() > destination.capacity() {
        *destination = buffer;
    }
}

unsafe extern "C" fn audio_sample(left: i16, right: i16) {
    with_host(|h| h.audio.extend_from_slice(&[left, right]));
}

unsafe extern "C" fn audio_batch(data: *const i16, frames: usize) -> usize {
    if !data.is_null() {
        with_host(|h| {
            h.audio
                .extend_from_slice(std::slice::from_raw_parts(data, frames * 2))
        });
    }
    frames
}

unsafe extern "C" fn input_poll() {}

unsafe extern "C" fn input_state(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
    // Low byte is the base libretro device; upper bits carry core subclasses
    // (e.g. SwanStation DualShock 261, PCSX ReARMed DualShock 517).
    let base_device = device & 0xff;
    if base_device == DEVICE_POINTER {
        if port != 0 { return 0; }
        return with_host(|h| {
            let (x, y, pressed) = h.pointer;
            if id == POINTER_PRESSED && pressed { h.pd.pointer_read = true; }
            match id {
                POINTER_X => x,
                POINTER_Y => y,
                POINTER_PRESSED => i16::from(pressed),
                _ => 0,
            }
        }).unwrap_or(0);
    }
    with_host(|h| {
        let Some(&input) = h.inputs.get(port as usize) else {
            return 0;
        };
        match (base_device, index) {
            (DEVICE_JOYPAD, _) => match id {
                JOYPAD_MASK => input as i16,
                _ if id < 16 => ((input >> id) & 1) as i16,
                _ => 0,
            },
            (DEVICE_ANALOG, DEVICE_INDEX_ANALOG_BUTTON) if id < 16 => {
                if (input >> id) & 1 != 0 { i16::MAX } else { 0 }
            }
            (DEVICE_ANALOG, 0 | 1) if id < 2 => {
                h.sticks[port as usize][(index * 2 + id) as usize]
            }
            _ => 0,
        }
    })
    .unwrap_or(0)
}

// Frontend-private per-core audio sidecar ABI. Ordinary .state files remain
// unchanged: this memory exists only between speculative save and restore.
type AudioSidecarFn = unsafe extern "C" fn(*mut c_void, usize, bool) -> bool;
type AudioSidecarSizeFn = unsafe extern "C" fn() -> usize;
// F5: KPA mGBA read-only active battery snapshot, independent of its
// possibly stale libretro RETRO_MEMORY_SAVE_RAM mirror after unserialize.
type ActiveBatteryFn = unsafe extern "C" fn(*mut c_void, usize, *mut usize) -> bool;
type GpspBackendFn = unsafe extern "C" fn() -> c_int;
// KPA mGBA: the solar sensor's light, 0..=255 (scripts/patch-mgba-sun.py).
type SetSunFn = unsafe extern "C" fn(c_int);
type MgbaGbLinkFaultFn = unsafe extern "C" fn() -> u32;
struct AudioSidecar {
    transfer: AudioSidecarFn,
    snapshot: Vec<u8>,
    captured: bool,
}

/// FinalBurn Neo's cheats are core options named so, one per cheat.
pub const OPTION_CHEAT_PREFIX: &str = "fbneo-cheat-";
/// A cheat code that sets a core option: "option:<key>=<value>".
pub const OPTION_CHEAT: &str = "option:";

/// "[Cheat][mslug] Infinite Lives" -> "Infinite Lives".
fn option_cheat_name(desc: &str) -> String {
    let mut rest = desc.trim();
    while let Some(after) = rest.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(_, a)| a) {
        rest = after.trim_start();
    }
    if rest.is_empty() { desc.trim().to_owned() } else { rest.to_owned() }
}

/// "fbneo-cheat-12-mslug-..." -> 12.
fn option_cheat_number(key: &str) -> u32 {
    key.strip_prefix(OPTION_CHEAT_PREFIX)
        .and_then(|rest| rest.split('-').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(u32::MAX)
}

pub struct LibretroCore {
    api: Api,
    is_gpsp: bool,
    is_swanstation: bool,
    is_pcsx_rearmed: bool,
    gpsp_audio: Option<AudioSidecar>,
    gpsp_backend: Option<GpspBackendFn>,
    gpsp_last_backend: i32,
    gpsp_backend_check_frames: u16,
    is_mgba: bool,
    mgba_audio_exports: Option<(AudioSidecarSizeFn, AudioSidecarFn)>,
    mgba_audio: Option<AudioSidecar>,
    mgba_active_battery: Option<ActiveBatteryFn>,
    mgba_set_sun: Option<SetSunFn>,
    mgba_gb_link_fault: Option<MgbaGbLinkFaultFn>,
    // mGBA's retro_serialize_size() serializes the whole core internally;
    // skip this duplicate work on stable-sized speculative snapshots.
    mgba_runahead_size_age: u16,
    host: Box<Host>,
    rom: Vec<u8>,
    rom_path: Option<CString>,
    av: AvInfo,
    loaded: bool,
    secondary: bool,
    _lib: Library,
}

fn cdir(path: &Path) -> Result<CString, CoreError> {
    CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| CoreError::Load(format!("{} contains a nul", path.display())))
}

impl LibretroCore {
    pub fn open(dylib: &Path) -> Result<Self, CoreError> {
        let dir = dylib.parent().unwrap_or(Path::new(".")).to_path_buf();
        Self::open_with(dylib, &dir, &dir)
    }

    pub fn open_with(dylib: &Path, system_dir: &Path, save_dir: &Path) -> Result<Self, CoreError> {
        Self::open_with_options(dylib, system_dir, save_dir, &[])
    }

    /// Open with options the core can already read in retro_init, as
    /// RetroArch's are: Gambatte reads gambatte_gb_bootloader only there.
    pub fn open_with_options(dylib: &Path, system_dir: &Path, save_dir: &Path,
        options: &[(String, String)]) -> Result<Self, CoreError>
    {
        if LIVE.swap(true, Ordering::SeqCst) {
            return Err(CoreError::Unsupported("a core is already open".into()));
        }
        Self::open_inner(dylib, system_dir, save_dir, options)
            .inspect_err(|_| LIVE.store(false, Ordering::SeqCst))
    }

    /// Open the Run-Ahead prediction instance. `dylib` must be a private
    /// copy of the primary core file: the dynamic linker would otherwise
    /// hand back the primary's library and both would share core globals.
    /// Callers verify that with [`LibretroCore::instance_id`].
    pub fn open_secondary(dylib: &Path, system_dir: &Path, save_dir: &Path,
        options: &[(String, String)]) -> Result<Self, CoreError>
    {
        if SECONDARY_LIVE.swap(true, Ordering::SeqCst) {
            return Err(CoreError::Unsupported("a secondary core is already open".into()));
        }
        Self::open_inner(dylib, system_dir, save_dir, options)
            .map(|mut core| { core.secondary = true; core })
            .inspect_err(|_| SECONDARY_LIVE.store(false, Ordering::SeqCst))
    }

    /// Address of this library's `retro_run`. Two cores with the same id
    /// share one loaded library (and its globals), so they are not
    /// independent instances.
    pub fn instance_id(&self) -> usize {
        self.api.run as usize
    }

    fn try_init_mgba_audio(&mut self) {
        if self.mgba_audio.is_some() || !self.loaded {
            return;
        }
        // mGBA may defer its audio queue allocation until the first
        // retro_run(); retry on the real frame path before enabling run-ahead.
        self.mgba_audio = self.mgba_audio_exports.and_then(|(size_fn, transfer)| {
            let size = unsafe { size_fn() };
            if (4..=1024 * 1024).contains(&size) {
                Some(AudioSidecar {
                    transfer,
                    snapshot: vec![0; size],
                    captured: false,
                })
            } else { None }
        });
    }

    /// Keep each frame at the size the core produced, instead of centring
    /// it in the Game Boy Advance canvas. Set before the game loads.
    pub fn set_native_video(&mut self, native: bool) {
        self.host.native = native;
        if !native {
            self.host.frame = (GBA_W, GBA_H);
            self.host.video = vec![0; VIDEO_BYTES];
        }
    }

    pub fn native_video(&self) -> bool {
        self.host.native
    }

    pub fn asked_for_rumble(&self) -> bool {
        self.host.asked_for_rumble
    }

    pub fn set_option(&mut self, key: &str, value: &str) {
        if !self.host.declared.is_empty() {
            match self.host.declared.get(key) {
                None => eprintln!("slot-retro: core declares no option {key:?}, setting it anyway"),
                Some(values) if !values.is_empty() && !values.iter().any(|v| v == value) => {
                    eprintln!("slot-retro: core declares {key:?} as {values:?}, not {value:?}")
                }
                Some(_) => {}
            }
        }
        let Ok(value) = CString::new(value) else {
            return;
        };
        self.host.options.insert(key.to_string(), value);
        self.host.options_dirty = true;
    }

    pub fn options(&self) -> Vec<(String, String)> {
        self.host
            .options
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.to_str().ok()?.to_string())))
            .collect()
    }

    pub fn declared_desc(&self, key: &str) -> Option<&str> {
        self.host.declared_desc.get(key).map(String::as_str)
    }

    pub fn option(&self, key: &str) -> Option<String> {
        self.host
            .options
            .get(key)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
    }

    fn open_inner(dylib: &Path, system_dir: &Path, save_dir: &Path,
        options: &[(String, String)]) -> Result<Self, CoreError>
    {
        let lib = unsafe { Library::new(dylib) }.map_err(|e| CoreError::Load(e.to_string()))?;
        let api = unsafe { Api::load(&lib) }?;
        let name = dylib.file_name().and_then(|name| name.to_str());
        let is_gpsp = name == Some("libgpsp_libretro.so");
        let is_mgba = name == Some("libmgba_libretro.so");
        let is_pokedaisy = name == Some("libpokedaisy_libretro.so");
        let is_swanstation = name.is_some_and(|n| n.contains("swanstation"));
        let is_pcsx_rearmed = name.is_some_and(|n| n.contains("pcsx_rearmed"));
        // mGBA sizes its audio ring after a ROM is loaded. Resolve its
        // private exports now, but allocate only after core.load_game().
        let mgba_audio_exports = if is_mgba {
            let size = unsafe { lib.get::<AudioSidecarSizeFn>(b"slot_mgba_audio_sidecar_size\0") };
            let transfer = unsafe { lib.get::<AudioSidecarFn>(b"slot_mgba_audio_sidecar\0") };
            match (size, transfer) {
                (Ok(size), Ok(transfer)) => Some((*size, *transfer)),
                _ => None,
            }
        } else { None };
        let mgba_active_battery = if is_mgba {
            unsafe { lib.get::<ActiveBatteryFn>(b"slot_mgba_clone_active_save_ram\0") }
                .ok().map(|v| *v)
        } else { None };
        let mgba_set_sun = if is_mgba {
            unsafe { lib.get::<SetSunFn>(b"slot_mgba_set_sun\0") }.ok().map(|v| *v)
        } else { None };
        let mgba_gb_link_fault = if is_mgba {
            unsafe { lib.get::<MgbaGbLinkFaultFn>(b"slot_mgba_gb_link_fault\0") }
                .ok().map(|v| *v)
        } else { None };
        let gpsp_backend = if is_gpsp {
            unsafe { lib.get::<GpspBackendFn>(b"slot_gpsp_backend_is_interpreter\0") }
                .ok().map(|v| *v)
        } else { None };
        // An unpatched/foreign gpSP must not run speculative frames: core
        // savestates intentionally omit its audio mixer ring.
        let gpsp_audio = if is_gpsp {
            let size_fn = unsafe {
                lib.get::<AudioSidecarSizeFn>(b"slot_gpsp_audio_sidecar_size\0")
            };
            let transfer = unsafe {
                lib.get::<AudioSidecarFn>(b"slot_gpsp_audio_sidecar\0")
            };
            match (size_fn, transfer) {
                (Ok(size_fn), Ok(transfer)) => {
                    let size = unsafe { (*size_fn)() };
                    if (4..=512 * 1024).contains(&size) {
                        Some(AudioSidecar {
                            transfer: *transfer,
                            snapshot: vec![0; size],
                            captured: false,
                        })
                    } else { None }
                }
                _ => None,
            }
        } else { None };
        let version = unsafe { (api.api_version)() };
        if version != API_VERSION {
            return Err(CoreError::Unsupported(format!("libretro api {version}")));
        }
        let mut host = Box::new(Host {
            video: vec![0; VIDEO_BYTES],
            native: false,
            frame: (GBA_W, GBA_H),
            aspect: 0.0,
            rotation: 0,
            unturned: Vec::new(),
            timing: None,
            format: PixelFormat::default(),
            audio: Vec::new(),
            inputs: [0; 2],
            sticks: [[0; 4]; 2],
            port2: 0,
            pointer: (0, 0, false),
            shut_down: false,
            memory: Vec::new(),
            system_dir: cdir(system_dir)?,
            save_dir: cdir(save_dir)?,
            rumble: Rumble::default(),
            asked_for_rumble: false,
            suppress_speculative_rumble: false,
            sensors: sensors::Enabled::default(),
            netpacket: None,
            net: Link::default(),
            net_peer: None,
            audio_status: None,
            disk_control: None,
            options: options.iter()
                .filter_map(|(k, v)| Some((k.clone(), CString::new(v.as_str()).ok()?)))
                .collect(),
            options_dirty: false,
            declared: std::collections::HashMap::new(),
            declared_desc: std::collections::HashMap::new(),
            pd: PdHost { enabled: is_pokedaisy, ..PdHost::default() },
        });
        unsafe {
            let _a = Active::bind(&mut host);
            (api.set_environment)(environment);
            (api.set_video_refresh)(video_refresh);
            (api.set_audio_sample)(audio_sample);
            (api.set_audio_sample_batch)(audio_batch);
            (api.set_input_poll)(input_poll);
            (api.set_input_state)(input_state);
            (api.init)();
        }
        Ok(LibretroCore {
            api,
            is_gpsp,
            is_swanstation,
            is_pcsx_rearmed,
            gpsp_audio,
            gpsp_backend,
            gpsp_last_backend: -1,
            gpsp_backend_check_frames: 0,
            is_mgba,
            mgba_audio_exports,
            mgba_audio: None,
            mgba_active_battery,
            mgba_set_sun,
            mgba_gb_link_fault,
            mgba_runahead_size_age: 0,
            host,
            rom: Vec::new(),
            rom_path: None,
            av: AvInfo {
                fps: 0.0,
                sample_rate: 0.0,
            },
            loaded: false,
            secondary: false,
            _lib: lib,
        })
    }

    fn unload(&mut self) {
        if !self.loaded {
            return;
        }
        {
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.unload_game)() };
        }
        // This snapshot belongs to the currently loaded ROM and must never
        // be reused when another ROM allocates a different audio queue.
        self.mgba_audio = None;
        self.mgba_runahead_size_age = 0;
        self.host.sensors.release();
        // Release the borrowed descriptor pointers only after libretro
        // returns and Active drops its exclusive Host borrow.
        self.host.memory.clear();
        self.loaded = false;
    }
}

impl Drop for LibretroCore {
    fn drop(&mut self) {
        self.unload();
        unsafe {
            let _a = Active::bind(&mut self.host);
            (self.api.deinit)();
        }
        if self.secondary {
            SECONDARY_LIVE.store(false, Ordering::SeqCst);
        } else {
            LIVE.store(false, Ordering::SeqCst);
        }
    }
}

// rcheevos' GBA address space is IWRAM, EWRAM, SRAM in that order.
// libretro does not require a single descriptor per region: gpSP can expose
// EWRAM as eight 32-KiB windows, with nonzero backing-buffer offsets.
// Assemble only the *contiguous prefix* of each region. The C evaluator's
// valid[] bounds then reject any absent pages instead of reading stale RAM.
fn copy_gba_achievement_map(descriptors: &[MemoryDescriptor], ram: &mut [u8]) -> [usize; 3] {
    if ram.len() < 0x58000 {
        return [0; 3];
    }
    let mut valid = [0; 3];
    for (region, (start, destination, size)) in [
        (0x03000000usize, 0usize, 0x8000usize),
        (0x02000000, 0x8000, 0x40000),
        (0x0e000000, 0x48000, 0x10000),
    ].into_iter().enumerate() {
        let mut copied = 0usize;
        while copied < size {
            let address = start + copied;
            let Some(desc) = descriptors.iter().find(|desc| {
                !desc.ptr.is_null()
                    && desc.disconnect == 0
                    && desc.start <= address
                    && desc.start.checked_add(desc.len).is_some_and(|end| address < end)
            }) else { break };
            let delta = address - desc.start;
            let bytes = (desc.len - delta).min(size - copied);
            let Some(source) = desc.offset.checked_add(delta) else { break };
            // Pointer arithmetic must not wrap; descriptor pointers themselves
            // remain borrowed from the trusted libretro core until unload.
            if source.checked_add(bytes).is_none_or(|end| end > isize::MAX as usize) {
                break;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(
                    (desc.ptr as *const u8).add(source),
                    ram[destination + copied..].as_mut_ptr(),
                    bytes,
                );
            }
            copied += bytes;
        }
        valid[region] = copied;
    }
    valid
}

/// mGBA's GB/GBC libretro memory descriptors use actual GB CPU addresses:
/// ROM 0000-7fff, VRAM 8000-9fff, battery A000-bfff, WRAM C000-dfff,
/// IO ff00-ff7f and HRAM ff80-ffff. GBC extended banks occupy 10000+.
/// Assemble the address space without inventing values for unmapped windows.
fn copy_gb_achievement_map(
    descriptors: &[MemoryDescriptor], ram: &mut [u8], coverage: &mut [u8],
) -> usize {
    const LIMIT: usize = 0x17000;
    if ram.len() < LIMIT || coverage.len() < LIMIT { return 0; }
    coverage[..LIMIT].fill(0);
    let mut filled = 0usize;
    for desc in descriptors {
        if desc.ptr.is_null() || desc.disconnect != 0 { continue; }
        let start = desc.start;
        if start >= LIMIT { continue; }
        let len = desc.len.min(LIMIT - start);
        if len == 0 { continue; }
        if desc.offset.checked_add(len).is_none_or(|end| end > isize::MAX as usize) {
            continue;
        }
        // mGBA descriptors can carry select masks for OAM/HRAM. These
        // windows still expose a contiguous, explicitly sized span.
        unsafe {
            std::ptr::copy_nonoverlapping(
                (desc.ptr as *const u8).add(desc.offset),
                ram[start..start + len].as_mut_ptr(), len,
            );
        }
        for flag in &mut coverage[start..start + len] {
            if *flag == 0 { filled += 1; }
            *flag = 1;
        }
    }
    filled
}

/// Where RetroAchievements reads the home consoles and the 3.0 handhelds
/// (rcheevos console maps): the work RAM from 0 and the cart's battery RAM
/// after it. NES: 2 KiB RAM mirrored up to 0x2000, cart RAM at 0x6000.
/// SNES: 128 KiB WRAM, cart RAM at 0x20000. Mega Drive: 64 KiB 68000 RAM,
/// cart RAM at 0x10000.
struct HomeMap {
    ram: usize,
    mirror_to: usize,
    save_at: usize,
    save_max: usize,
    /// The work RAM's address on the console bus, for cores that only
    /// describe it through a memory map.
    bus: usize,
    /// RetroAchievements reads this RAM in 16-bit words of the host's byte
    /// order (Arcade: as FinalBurn Neo keeps it). A core that keeps it in
    /// the console's own order and says so (RETRO_MEMDESC_BIGENDIAN:
    /// Geolith) has each word's two bytes swapped, as RetroArch does.
    host_words: bool,
}

/// libretro.h: RETRO_MEMDESC_BIGENDIAN.
const MEMDESC_BIGENDIAN: u64 = 1 << 1;

fn home_map(console: u32) -> Option<HomeMap> {
    match console {
        7 => Some(HomeMap { ram: 0x800, mirror_to: 0x2000, save_at: 0x6000, save_max: 0x2000, bus: 0, host_words: false }),
        3 => Some(HomeMap { ram: 0x20000, mirror_to: 0x20000, save_at: 0x20000, save_max: 0x20000, bus: 0x7e0000, host_words: false }),
        1 => Some(HomeMap { ram: 0x10000, mirror_to: 0x10000, save_at: 0x10000, save_max: 0x10000, bus: 0xff0000, host_words: false }),
        // Master System and Game Gear: 8 KiB RAM, cart RAM at 0x2000 (32 KiB).
        11 | 15 => Some(HomeMap { ram: 0x2000, mirror_to: 0x2000, save_at: 0x2000, save_max: 0x8000, bus: 0xc000, host_words: false }),
        // Neo Geo Pocket: 16 KiB RAM (0x4000 on the bus), nothing after.
        14 => Some(HomeMap { ram: 0x4000, mirror_to: 0x4000, save_at: 0x4000, save_max: 0, bus: 0x4000, host_words: false }),
        // Lynx: its 64 KiB RAM.
        13 => Some(HomeMap { ram: 0x10000, mirror_to: 0x10000, save_at: 0x10000, save_max: 0, bus: 0, host_words: false }),
        // Pokemon mini: 8 KiB, as RetroArch lays PokeMini's RAM.
        24 => Some(HomeMap { ram: 0x2000, mirror_to: 0x2000, save_at: 0x2000, save_max: 0, bus: 0, host_words: false }),
        // WonderSwan: 64 KiB RAM, cart RAM at 0x10000 (as far as the
        // 256 KiB window reaches: 192 KiB).
        53 => Some(HomeMap { ram: 0x10000, mirror_to: 0x10000, save_at: 0x10000, save_max: 0x30000, bus: 0, host_words: false }),
        // PC Engine HuCards: 8 KiB RAM (bank 0xf8 on the bus), nothing after.
        8 => Some(HomeMap { ram: 0x2000, mirror_to: 0x2000, save_at: 0x2000, save_max: 0, bus: 0x1f0000, host_words: false }),
        // Arcade (FinalBurn Neo's Neo Geo): its 64 KiB 68000 RAM, as the
        // core hands it to RetroArch.
        27 => Some(HomeMap { ram: 0x10000, mirror_to: 0x10000, save_at: 0x10000, save_max: 0, bus: 0, host_words: true }),
        // PlayStation 1: 2 MiB main RAM at address 0.
        12 => Some(HomeMap { ram: 0x200000, mirror_to: 0x200000, save_at: 0x200000, save_max: 0, bus: 0, host_words: false }),
        _ => None,
    }
}

/// Each 16-bit word's two bytes swapped (big-endian RAM read as the host's).
fn swap_words(ram: &mut [u8]) {
    for pair in ram.chunks_exact_mut(2) { pair.swap(0, 1); }
}

/// Copy `len` bytes to `at`, marking them as mapped. Returns newly covered bytes.
fn cover(src: *const u8, len: usize, at: usize, ram: &mut [u8], coverage: &mut [u8]) -> usize {
    let end = (at + len).min(ram.len()).min(coverage.len());
    if src.is_null() || end <= at { return 0; }
    unsafe { std::ptr::copy_nonoverlapping(src, ram[at..end].as_mut_ptr(), end - at); }
    let mut filled = 0;
    for flag in &mut coverage[at..end] {
        if *flag == 0 { filled += 1; }
        *flag = 1;
    }
    filled
}

#[allow(clippy::too_many_arguments)]
fn copy_home_map(
    map: &HomeMap,
    descriptors: &[MemoryDescriptor],
    mut source: *const u8,
    mut size: usize,
    save: *const u8,
    save_len: usize,
    ram: &mut [u8],
    coverage: &mut [u8],
) -> usize {
    let limit = map.save_at + map.save_max;
    let flat_ram_only = map.save_max == 0 && map.mirror_to == map.ram && map.save_at == map.ram;
    if ram.len() < limit || (!flat_ram_only && coverage.len() < limit) {
        return 0;
    }
    if source.is_null() || size == 0 {
        // bsnes and others may only describe the work RAM in a memory map.
        if let Some(desc) = descriptors
            .iter()
            .find(|d| !d.ptr.is_null() && d.start == map.bus && d.len >= map.ram)
        {
            source = unsafe { (desc.ptr as *const u8).add(desc.offset) };
            size = map.ram;
        }
    }
    if source.is_null() || size == 0 {
        if coverage.len() >= limit {
            coverage[..limit].fill(0);
        }
        return 0;
    }
    let size = size.min(map.ram);
    // Fast path for unmirrored RAM-only maps (e.g. PS1's 2 MiB main RAM):
    // single memcpy, optional word-swap, and skip coverage when empty (PS1
    // flat-RAM shortcut in slot-achievements/src/runtime.c) or already set.
    if flat_ram_only {
        unsafe { std::ptr::copy_nonoverlapping(source, ram.as_mut_ptr(), size); }
        if map.host_words {
            let big = descriptors.iter().any(|d| {
                d.flags & MEMDESC_BIGENDIAN != 0
                    && !d.ptr.is_null()
                    && unsafe { (d.ptr as *const u8).add(d.offset) } == source
            });
            if big {
                swap_words(&mut ram[..size]);
            }
        }
        if coverage.is_empty() {
            return size;
        }
        if coverage.len() < limit {
            return 0;
        }
        if size == limit && limit > 0 && coverage[0] == 1 && coverage[limit - 1] == 1 {
            return size;
        }
        coverage[..size].fill(1);
        coverage[size..limit].fill(0);
        return size;
    }
    coverage[..limit].fill(0);
    let mut filled = 0;
    let mut at = 0;
    while at < map.mirror_to {
        filled += cover(source, size, at, ram, coverage);
        at += map.ram;
    }
    let big = descriptors.iter().any(|d| {
        d.flags & MEMDESC_BIGENDIAN != 0
            && !d.ptr.is_null()
            && unsafe { (d.ptr as *const u8).add(d.offset) } == source
    });
    if map.host_words && big {
        let end = map.mirror_to.min(ram.len());
        swap_words(&mut ram[..end]);
    }
    let save_size = save_len.min(map.save_max);
    if save_size > 0 {
        filled += cover(save, save_size, map.save_at, ram, coverage);
    }
    filled
}

fn home_map_valid_len(filled: usize, coverage: &[u8]) -> usize {
    if coverage.is_empty() || coverage.first() == Some(&1) {
        filled
    } else {
        0
    }
}

impl LibretroCore {
    fn copy_home_achievement_map(&self, map: &HomeMap, ram: &mut [u8], coverage: &mut [u8]) -> usize {
        let source = unsafe { (self.api.get_memory_data)(MEMORY_SYSTEM_RAM) } as *const u8;
        let size = unsafe { (self.api.get_memory_size)(MEMORY_SYSTEM_RAM) };
        let save = unsafe { (self.api.get_memory_data)(MEMORY_SAVE_RAM) } as *const u8;
        let save_size = unsafe { (self.api.get_memory_size)(MEMORY_SAVE_RAM) };
        copy_home_map(map, &self.host.memory, source, size, save, save_size, ram, coverage)
    }
}

fn core_needs_fullpath(get_system_info: Option<unsafe extern "C" fn(*mut SystemInfo)>) -> bool {
    get_system_info.is_some_and(|info| {
        let mut out = SystemInfo {
            library_name: ptr::null(),
            library_version: ptr::null(),
            valid_extensions: ptr::null(),
            need_fullpath: false,
            block_extract: false,
        };
        unsafe { info(&mut out) };
        out.need_fullpath
    })
}

fn read_rom_for_load(
    rom: &Path,
    get_system_info: Option<unsafe extern "C" fn(*mut SystemInfo)>,
) -> Result<Vec<u8>, CoreError> {
    if core_needs_fullpath(get_system_info) {
        Ok(Vec::new())
    } else {
        Ok(std::fs::read(rom)?)
    }
}

impl RetroCore for LibretroCore {
    fn achievement_memory_for_console(
        &self, ram: &mut [u8], coverage: &mut [u8], console: u32
    ) -> [usize; 3] {
        if !self.loaded { return [0; 3]; }
        if console == 4 || console == 6 {
            let filled = copy_gb_achievement_map(&self.host.memory, ram, coverage);
            // An actual mapped WRAM window is required, not merely ROM/VRAM.
            return [if filled > 0 && coverage.get(0xc000) == Some(&1) { filled } else { 0 }, 0, 0];
        }
        if let Some(map) = home_map(console) {
            // Valid only with the work RAM itself mapped at address 0.
            // PSX passes an empty coverage slice (flat 2 MiB RAM in runtime.c).
            let filled = self.copy_home_achievement_map(&map, ram, coverage);
            return [home_map_valid_len(filled, coverage), 0, 0];
        }
        self.achievement_memory(ram)
    }

    fn achievement_memory(&self, ram: &mut [u8]) -> [usize; 3] {
        if ram.len() < 0x58000 || !self.loaded {
            return [0; 3];
        }
        let mut valid = copy_gba_achievement_map(&self.host.memory, ram);
        // Some cores expose save memory only through RETRO_MEMORY_SAVE_RAM.
        // Prefer this complete region when the descriptor map is incomplete.
        if valid[2] < 0x10000 {
            let source = unsafe { (self.api.get_memory_data)(MEMORY_SAVE_RAM) };
            let bytes = unsafe { (self.api.get_memory_size)(MEMORY_SAVE_RAM) }.min(0x10000);
            if !source.is_null() && bytes > valid[2] {
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        source as *const u8, ram[0x48000..].as_mut_ptr(), bytes,
                    );
                }
                valid[2] = bytes;
            }
        }
        valid
    }
    fn set_option(&mut self, key: &str, value: &str) {
        LibretroCore::set_option(self, key, value);
    }
    fn option_cheats(&self) -> Vec<(String, String, Vec<String>)> {
        let mut cheats: Vec<(String, String, Vec<String>)> = self.host.declared.iter()
            .filter(|(key, values)| key.starts_with(OPTION_CHEAT_PREFIX) && values.len() > 1)
            .map(|(key, values)| {
                let desc = self.host.declared_desc.get(key).map(String::as_str).unwrap_or(key);
                (key.clone(), option_cheat_name(desc), values.clone())
            })
            .collect();
        // In the file's order: the key carries the cheat's number.
        cheats.sort_by_key(|(key, _, _)| option_cheat_number(key));
        cheats
    }
    fn set_cheats(&mut self, codes: &[String]) {
        if !self.loaded { return; }
        // A core whose cheats are its own options (FinalBurn Neo): every
        // one back to its default, then those turned on to their value.
        let option_keys: Vec<String> = self.host.declared.keys()
            .filter(|key| key.starts_with(OPTION_CHEAT_PREFIX)).cloned().collect();
        if !option_keys.is_empty() {
            for key in &option_keys {
                if let Some(default) = self.host.declared.get(key).and_then(|v| v.first()).cloned() {
                    self.set_option(key, &default);
                }
            }
            for code in codes {
                if let Some((key, value)) = code.strip_prefix(OPTION_CHEAT)
                    .and_then(|rest| rest.split_once('=')) {
                    if option_keys.iter().any(|k| k == key) { self.set_option(key, value); }
                }
            }
        }
        let codes: Vec<&String> = codes.iter().filter(|c| !c.starts_with(OPTION_CHEAT)).collect();
        let (Some(reset), Some(set)) = (self.api.cheat_reset, self.api.cheat_set) else { return };
        unsafe { reset() };
        for (index, code) in codes.iter().enumerate() {
            let Ok(code) = CString::new(code.as_str()) else { continue };
            unsafe { set(index as std::ffi::c_uint, true, code.as_ptr()) };
        }
    }

    fn load(&mut self, rom: &Path) -> Result<(), CoreError> {
        self.unload();
        // Always honor need_fullpath when the core reports it: small .cue/.m3u
        // files and FBNeo archives must be opened by path rather than handed over
        // as raw ROM buffers.
        self.rom = read_rom_for_load(rom, self.api.get_system_info)?;
        self.rom_path = Some(
            CString::new(rom.as_os_str().as_encoded_bytes())
                .map_err(|_| CoreError::Load("rom path contains a nul".into()))?,
        );
        let info = GameInfo {
            path: self.rom_path.as_ref().map_or(ptr::null(), |p| p.as_ptr()),
            data: if self.rom.is_empty() { ptr::null() } else { self.rom.as_ptr() as *const c_void },
            size: self.rom.len(),
            meta: ptr::null(),
        };
        let ok = {
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.load_game)(&info) }
        };
        if !ok {
            self.rom = Vec::new();
            self.rom_path = None;
            return Err(CoreError::Load(format!("core refused {}", rom.display())));
        }
        self.loaded = true;
        self.gpsp_last_backend = -1;
        self.gpsp_backend_check_frames = 0;
        self.mgba_runahead_size_age = 0;
        self.try_init_mgba_audio();
        let mut av = SystemAvInfo::default();
        {
            // Bound like load_game: fake-08 asks for RGB565 from
            // get_system_av_info, and an unbound host dropped that, so its
            // colours were read as 0RGB1555.
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.get_system_av_info)(&mut av) };
        }
        self.av = AvInfo {
            fps: av.timing.fps,
            sample_rate: av.timing.sample_rate,
        };
        self.host.aspect = display_aspect(&av.geometry);
        self.host.timing = None;
        if self.host.native && av.geometry.base_width > 0 && av.geometry.base_height > 0 {
            let (w, h) = (av.geometry.base_width.min(NATIVE_MAX), av.geometry.base_height.min(NATIVE_MAX));
            self.host.frame = (w, h);
            self.host.video = vec![0; (w * h * 4) as usize];
        }
        let native = self.host.native;
        let port0 = if self.is_swanstation {
            DEVICE_PSX_DUALSHOCK
        } else if self.is_pcsx_rearmed {
            DEVICE_PCSX_REARMED_DUALSHOCK
        } else {
            DEVICE_JOYPAD
        };
        unsafe {
            let _a = Active::bind(&mut self.host);
            (self.api.set_controller_port_device)(0, port0);
            // Home console Multiplayer plays the second player on port 2.
            if native { (self.api.set_controller_port_device)(1, DEVICE_JOYPAD); }
        }
        Ok(())
    }

    fn run_frame(&mut self, input: ButtonMask) {
        self.run_frame_linked(input, ButtonMask(self.host.port2));
    }

    fn set_pointer(&mut self, x: i16, y: i16, pressed: bool) {
        let held = self.host.pointer.2;
        if !pressed && held && !self.host.pd.pointer_read {
            // Lifted before the core saw it down: kept down one frame more.
            self.host.pd.pointer_lift = true;
            return;
        }
        if pressed && !held { self.host.pd.pointer_read = false; }
        self.host.pd.pointer_lift = false;
        self.host.pointer = (x, y, pressed);
    }

    fn set_throttle(&mut self, throttle: Throttle) {
        self.host.pd.throttle = match throttle {
            Throttle::Normal => THROTTLE_NONE,
            Throttle::FastForward => THROTTLE_FAST_FORWARD,
            Throttle::Rewinding => THROTTLE_REWINDING,
        };
    }

    fn set_hold(&mut self, hold: bool) {
        self.host.pd.hold = hold;
    }

    fn take_pd_view(&mut self) -> Option<String> {
        self.host.pd.view.take()
    }

    fn pd_menu(&self) -> bool {
        self.host.pd.menu
    }

    fn take_pd_hud(&mut self) -> Option<PdHud> {
        if !std::mem::take(&mut self.host.pd.hud_changed) { return None; }
        let (active, size, area, pct) = self.host.pd.hud_meta;
        let mut rgba = Vec::with_capacity(self.host.pd.hud_raw.len() * 4);
        for p in &self.host.pd.hud_raw {
            rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]);
        }
        Some(PdHud { rgba, size, area, pct, active })
    }

    fn set_port2(&mut self, input: ButtonMask) {
        self.host.port2 = input.0;
    }

    fn set_sticks(&mut self, port: usize, sticks: Sticks) {
        if let Some(slot) = self.host.sticks.get_mut(port) {
            *slot = sticks;
        }
    }

    fn shut_down(&self) -> bool { self.host.shut_down }

    fn link_step_fault(&self) -> bool {
        self.mgba_gb_link_fault.is_some_and(|probe| unsafe { probe() != 0 })
    }

    fn run_frame_linked(&mut self, p1: ButtonMask, p2: ButtonMask) {
        if !self.loaded {
            return;
        }
        self.host.inputs = [p1.0, p2.0];
        {
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.run)() };
        }
        if self.host.pd.pointer_lift && self.host.pd.pointer_read {
            self.host.pointer.2 = false;
            self.host.pd.pointer_lift = false;
        }
        // Read gpSP execution backend only on the first frame and at long
        // intervals thereafter. Changing dynarec/JIT policy is intentionally
        // not allowed here; log transitions for slow-emulation diagnostics.
        if let Some(backend) = self.gpsp_backend {
            self.gpsp_backend_check_frames = self.gpsp_backend_check_frames.wrapping_add(1);
            if self.gpsp_last_backend < 0 || self.gpsp_backend_check_frames >= 300 {
                self.gpsp_backend_check_frames = 0;
                let selected = unsafe { backend() };
                if selected != self.gpsp_last_backend {
                    eprintln!("slot-gpsp: backend={} (read-only)",
                        if selected == 0 { "dynarec" } else { "interpreter" });
                    self.gpsp_last_backend = selected;
                }
            }
        }
        // Retry after deferred initialization; never run an mGBA
        // speculative frame without a correctly sized audio snapshot.
        if self.is_mgba && self.mgba_audio.is_none() {
            self.try_init_mgba_audio();
        }
    }

    fn run_speculative_frame(&mut self, input: ButtonMask) {
        self.host.suppress_speculative_rumble = true;
        self.run_frame(input);
        self.host.suppress_speculative_rumble = false;
    }

    fn set_sun(&mut self, luminance: u8) {
        if let Some(set_sun) = self.mgba_set_sun {
            unsafe { set_sun(c_int::from(luminance)) };
        }
    }

    fn set_frame_skip(&mut self, skip: bool) {
        let _a = Active::bind(&mut self.host);
        unsafe { report_audio_status(skip) };
    }

    fn video_xrgb8888(&self) -> &[u8] {
        &self.host.video
    }

    fn video_size(&self) -> (u32, u32) {
        self.host.frame
    }

    fn display_aspect(&self) -> f32 {
        if self.host.native { self.host.aspect } else { 0.0 }
    }

    fn take_audio(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.host.audio)
    }

    fn recycle_audio(&mut self, audio: Vec<i16>) {
        recycle_committed_pcm(&mut self.host.audio, audio);
    }

    fn discard_audio(&mut self) {
        // Speculative run-ahead audio is intentionally inaudible. Clearing
        // preserves capacity for the next speculative libretro frame.
        self.host.audio.clear();
    }

    fn serialize(&mut self) -> Result<Vec<u8>, CoreError> {
        let mut buf = Vec::new();
        self.serialize_into(&mut buf)?;
        Ok(buf)
    }

    fn serialize_into(&mut self, buf: &mut Vec<u8>) -> Result<(), CoreError> {
        // Unlike gpSP, pinned mGBA's retro_serialize_size() calls
        // mCoreSaveStateNamed() and allocates/writes an entire extra state.
        // Calling it before every retro_serialize() doubles the state-work
        // in Run-Ahead. Only reuse a known nonempty caller-owned buffer;
        // normal save/rewind calls supply an empty Vec and remain unchanged.
        // Revalidate periodically and retry immediately if the state grows.
        let reuse_mgba = self.is_mgba && !buf.is_empty()
            && self.mgba_runahead_size_age < 120;
        let size = if reuse_mgba {
            self.mgba_runahead_size_age += 1;
            buf.len()
        } else {
            self.mgba_runahead_size_age = 0;
            // Pinned mGBA finishes its deferred setup in whichever of
            // retro_run/serialize_size/serialize/unserialize comes first,
            // and that setup publishes SET_MEMORY_MAPS. Without a bound
            // host the map is lost and achievements see no RAM.
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.serialize_size)() }
        };
        if size == 0 {
            return Err(CoreError::State("core reports no state".into()));
        }
        buf.resize(size, 0);
        let mut ok = {
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.serialize)(buf.as_mut_ptr() as *mut c_void, size) }
        };
        if !ok && reuse_mgba {
            // A newly required save-data/RTC section may increase size.
            // Never continue Run-Ahead with a truncated libretro state.
            let fresh = {
                let _a = Active::bind(&mut self.host);
                unsafe { (self.api.serialize_size)() }
            };
            if fresh == 0 {
                return Err(CoreError::State("core reports no state".into()));
            }
            self.mgba_runahead_size_age = 0;
            buf.resize(fresh, 0);
            ok = {
                let _a = Active::bind(&mut self.host);
                unsafe { (self.api.serialize)(buf.as_mut_ptr() as *mut c_void, fresh) }
            };
        }
        if ok { Ok(()) } else { Err(CoreError::State("serialize refused".into())) }
    }

    fn unserialize(&mut self, data: &[u8]) -> Result<(), CoreError> {
        if data.is_empty() {
            return Err(CoreError::State("empty state".into()));
        }
        let ok = {
            let _a = Active::bind(&mut self.host);
            unsafe { (self.api.unserialize)(data.as_ptr() as *const c_void, data.len()) }
        };
        if ok {
            Ok(())
        } else {
            Err(CoreError::State("unserialize refused".into()))
        }
    }

    fn speculative_audio_supported(&self) -> bool {
        (!self.is_gpsp || self.gpsp_audio.is_some())
            && (!self.is_mgba || self.mgba_audio.is_some())
    }

    fn capture_speculative_audio(&mut self) -> Result<(), CoreError> {
        let state = if self.is_gpsp {
            self.gpsp_audio.as_mut()
        } else if self.is_mgba {
            self.mgba_audio.as_mut()
        } else {
            return Ok(());
        }.ok_or_else(|| {
            CoreError::Unsupported("core has no safe speculative audio snapshot".into())
        })?;
        state.captured = false;
        let ok = unsafe {
            (state.transfer)(state.snapshot.as_mut_ptr().cast(),
                state.snapshot.len(), false)
        };
        if !ok { return Err(CoreError::State("core audio capture failed".into())); }
        state.captured = true;
        Ok(())
    }

    fn restore_speculative_audio(&mut self) -> Result<(), CoreError> {
        let state = if self.is_gpsp {
            self.gpsp_audio.as_mut()
        } else if self.is_mgba {
            self.mgba_audio.as_mut()
        } else {
            return Ok(());
        }.ok_or_else(|| {
            CoreError::Unsupported("core has no safe speculative audio snapshot".into())
        })?;
        if !state.captured {
            return Err(CoreError::State("missing speculative audio snapshot".into()));
        }
        state.captured = false;
        let ok = unsafe {
            (state.transfer)(state.snapshot.as_mut_ptr().cast(),
                state.snapshot.len(), true)
        };
        if ok { Ok(()) } else { Err(CoreError::State("core audio restore failed".into())) }
    }

    fn capture_audio_sidecar(&mut self, out: &mut Vec<u8>) -> Result<bool, CoreError> {
        out.clear();
        // gpSP only: its ring is zeroed by every load. mGBA's sidecar is
        // left to its own Run-Ahead use (its states keep its sound).
        let Some(state) = self.gpsp_audio.as_ref().filter(|_| self.is_gpsp) else { return Ok(false) };
        out.resize(state.snapshot.len(), 0);
        let ok = unsafe { (state.transfer)(out.as_mut_ptr().cast(), out.len(), false) };
        if ok { Ok(true) } else {
            out.clear();
            Err(CoreError::State("core audio capture failed".into()))
        }
    }

    fn restore_audio_sidecar(&mut self, from: &[u8]) -> Result<(), CoreError> {
        if from.is_empty() { return Ok(()); }
        let Some(state) = self.gpsp_audio.as_ref().filter(|_| self.is_gpsp) else {
            return Err(CoreError::Unsupported("core has no audio sidecar".into()));
        };
        if from.len() != state.snapshot.len() {
            return Err(CoreError::State("audio sidecar of another size".into()));
        }
        // restore=true only reads the buffer.
        let ok = unsafe { (state.transfer)(from.as_ptr() as *mut c_void, from.len(), true) };
        if ok { Ok(()) } else { Err(CoreError::State("core audio restore failed".into())) }
    }

    fn save_ram(&self) -> Option<Vec<u8>> {
        let data = unsafe { (self.api.get_memory_data)(MEMORY_SAVE_RAM) };
        let len = unsafe { (self.api.get_memory_size)(MEMORY_SAVE_RAM) };
        if data.is_null() || len == 0 {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(data as *const u8, len) }.to_vec())
    }

    fn save_ram_verified(&self) -> Result<Option<Vec<u8>>, CoreError> {
        if !self.is_mgba {
            return Ok(self.save_ram());
        }
        // Do not silently export a stale libretro mirror if a production
        // mGBA build lacks our verified active-savedata accessor.
        let clone = self.mgba_active_battery.ok_or_else(|| {
            CoreError::Unsupported("mGBA active SRAM snapshot ABI missing".into())
        })?;
        const MAX_GBA_BATTERY: usize = 128 * 1024;
        let mut bytes = vec![0u8; MAX_GBA_BATTERY];
        let mut written = 0usize;
        let ok = unsafe {
            clone(bytes.as_mut_ptr().cast(), bytes.len(), &mut written)
        };
        if !ok {
            return Err(CoreError::State("mGBA active SRAM copy failed; existing save preserved".into()));
        }
        if written == usize::MAX {
            // A GB/GBC ROM uses a different backend: keep its libretro
            // SRAM/RTC pointer and formats completely unchanged.
            return Ok(self.save_ram());
        }
        if written > MAX_GBA_BATTERY {
            return Err(CoreError::State("mGBA active SRAM exceeds 128 KiB".into()));
        }
        if written == 0 { return Ok(None); }
        bytes.truncate(written);
        Ok(Some(bytes))
    }

    fn load_save_ram(&mut self, data: &[u8]) -> Result<(), CoreError> {
        let dst = unsafe { (self.api.get_memory_data)(MEMORY_SAVE_RAM) };
        let len = unsafe { (self.api.get_memory_size)(MEMORY_SAVE_RAM) };
        if dst.is_null() || len == 0 {
            return Err(CoreError::Unsupported("core exposes no save ram".into()));
        }
        let n = len.min(data.len());
        unsafe { ptr::copy_nonoverlapping(data.as_ptr(), dst as *mut u8, n) };
        Ok(())
    }

    fn save_rtc(&self) -> Option<Vec<u8>> {
        let data = unsafe { (self.api.get_memory_data)(MEMORY_RTC) };
        let len = unsafe { (self.api.get_memory_size)(MEMORY_RTC) };
        if data.is_null() || len == 0 || len > 4096 { return None; }
        Some(unsafe { std::slice::from_raw_parts(data as *const u8, len) }.to_vec())
    }

    fn load_rtc(&mut self, data: &[u8]) -> Result<(), CoreError> {
        let dst = unsafe { (self.api.get_memory_data)(MEMORY_RTC) };
        let len = unsafe { (self.api.get_memory_size)(MEMORY_RTC) };
        if dst.is_null() || len == 0 {
            return Err(CoreError::Unsupported("core exposes no RTC".into()));
        }
        if len != data.len() || len > 4096 {
            return Err(CoreError::State(format!(
                "RTC length mismatch: core expects {len}, file has {}", data.len()
            )));
        }
        unsafe { ptr::copy_nonoverlapping(data.as_ptr(), dst as *mut u8, len) };
        Ok(())
    }

    fn av_info(&self) -> AvInfo {
        match self.host.timing {
            Some((fps, sample_rate)) if fps > 0.0 && sample_rate > 0.0 => AvInfo { fps, sample_rate },
            _ => self.av,
        }
    }

    fn rumble(&self) -> Rumble {
        self.host.rumble.clone()
    }

    fn net(&self) -> Link {
        self.host.net.clone()
    }

    fn supports_netpacket(&self) -> bool {
        self.host.netpacket.as_ref().is_some_and(netpacket_ready)
    }

    fn start_link(&mut self, client_id: u16) {
        let _a = Active::bind(&mut self.host);
        let _ = unsafe { begin_link(client_id) };
    }

    fn try_start_link(&mut self, client_id: u16) -> bool {
        let _a = Active::bind(&mut self.host);
        unsafe { begin_link(client_id) }
    }

    fn pump_link(&mut self) {
        let _a = Active::bind(&mut self.host);
        unsafe { drain_link() };
    }

    fn stop_link(&mut self) {
        let _a = Active::bind(&mut self.host);
        unsafe { halt_link() };
    }

    fn disc_count(&self) -> usize {
        if !self.loaded {
            return 0;
        }
        host_disc_count(&self.host)
    }

    fn disc_index(&self) -> usize {
        if !self.loaded {
            return 0;
        }
        host_disc_index(&self.host)
    }

    fn disc_label(&self, index: usize) -> Option<String> {
        if !self.loaded {
            return None;
        }
        host_disc_label(&self.host, index)
    }

    fn swap_disc(&mut self, index: usize) -> Result<(), CoreError> {
        if !self.loaded {
            return Err(CoreError::State("no game loaded".into()));
        }
        host_swap_disc(&mut self.host, index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::CStr;

    #[test]
    fn final_burn_neo_cheat_options_read_as_cheats() {
        assert_eq!(option_cheat_name("[Cheat][mslug] Infinite Time"), "Infinite Time");
        assert_eq!(option_cheat_name("Infinite Time"), "Infinite Time");
        assert_eq!(option_cheat_number("fbneo-cheat-12-mslug-Infinite_Time"), 12);
        assert_eq!(option_cheat_number("fbneo-cheat-x"), u32::MAX);
    }

    fn host_with(options: HashMap<String, CString>, options_dirty: bool) -> Box<Host> {
        Box::new(Host {
            video: vec![0; VIDEO_BYTES],
            native: false,
            frame: (GBA_W, GBA_H),
            aspect: 0.0,
            rotation: 0,
            unturned: Vec::new(),
            timing: None,
            format: PixelFormat::Xrgb8888,
            audio: Vec::new(),
            inputs: [0; 2],
            sticks: [[0; 4]; 2],
            port2: 0,
            pointer: (0, 0, false),
            shut_down: false,
            memory: Vec::new(),
            system_dir: CString::new(".").unwrap(),
            save_dir: CString::new(".").unwrap(),
            rumble: Rumble::default(),
            asked_for_rumble: false,
            suppress_speculative_rumble: false,
            sensors: sensors::Enabled::default(),
            netpacket: None,
            net: Link::default(),
            net_peer: None,
            audio_status: None,
            disk_control: None,
            options,
            options_dirty,
            declared: HashMap::new(),
            declared_desc: HashMap::new(),
            pd: PdHost::default(),
        })
    }

    #[test]
    fn speculative_rumble_callback_never_leaks_to_real_host_motor() {
        let mut host = host_with(HashMap::new(), false);
        // Rumble is Arc-backed, just like the handle MainActivity polls.
        let motor = host.rumble.clone();
        assert_eq!(motor.strength(), 0);
        host.suppress_speculative_rumble = true;
        {
            let _guard = Active::bind(&mut host);
            assert!(unsafe { set_rumble_state(0, RUMBLE_STRONG, u16::MAX) });
        }
        assert_eq!(motor.strength(), 0,
            "a predicted rumble must not survive libretro rollback");
        host.suppress_speculative_rumble = false;
        {
            let _guard = Active::bind(&mut host);
            assert!(unsafe { set_rumble_state(0, RUMBLE_STRONG, 1234) });
        }
        assert_eq!(motor.strength(), 1234);
    }

    #[test]
    fn pcm_capacity_is_reused_without_replaying_samples() {
        let mut destination = Vec::<i16>::new();
        let mut frame = Vec::with_capacity(4096);
        frame.extend_from_slice(&[12, -12, 54, -54]);
        let ptr = frame.as_ptr();
        recycle_committed_pcm(&mut destination, frame);
        assert!(destination.is_empty());
        assert_eq!(destination.as_ptr(), ptr);
        assert!(destination.capacity() >= 4096);
        // Speculative or late audio must not be overwritten by recycling.
        destination.extend_from_slice(&[42, -42]);
        recycle_committed_pcm(&mut destination, vec![10, 20, 30]);
        assert_eq!(destination, vec![42, -42]);
    }

    #[test]
    fn oversized_pcm_allocation_is_not_cached() {
        let mut destination = Vec::<i16>::new();
        recycle_committed_pcm(&mut destination, Vec::with_capacity(32_769));
        assert_eq!(destination.capacity(), 0);
    }

    fn declaration(key: &str, value: &str) -> (Variable, CString, CString) {
        let key = CString::new(key).unwrap();
        let value = CString::new(value).unwrap();
        let var = Variable {
            key: key.as_ptr(),
            value: value.as_ptr(),
        };
        (var, key, value)
    }

    fn end_of_list() -> Variable {
        Variable {
            key: ptr::null(),
            value: ptr::null(),
        }
    }

    fn test_ra_descriptor(memory: &mut [u8], start: usize, offset: usize, len: usize) -> MemoryDescriptor {
        MemoryDescriptor {
            flags: 0,
            ptr: memory.as_mut_ptr().cast(),
            offset,
            start,
            select: 0,
            disconnect: 0,
            len,
            addrspace: ptr::null(),
        }
    }

    #[test]
    fn gb_and_gbc_memory_descriptor_windows_respect_validity_and_extended_wram() {
        let mut wram = vec![0x15u8; 0x8000];
        let mut hram = vec![0x87u8; 0x80];
        let mut oam = vec![0x55u8; 0xa0];
        let mut regions = vec![
            test_ra_descriptor(&mut wram, 0xc000, 0, 0x1000),
            test_ra_descriptor(&mut wram, 0xd000, 0x1000, 0x1000),
            test_ra_descriptor(&mut wram, 0x10000, 0x2000, 0x6000),
            test_ra_descriptor(&mut hram, 0xff80, 0, 0x7f),
            test_ra_descriptor(&mut oam, 0xfe00, 0, 0xa0),
        ];
        regions[3].select = 0xFFFFFF80;
        let mut ram = vec![0xCC; 0x58000];
        let mut coverage = vec![0; 0x17000];
        assert!(copy_gb_achievement_map(&regions, &mut ram, &mut coverage) > 0);
        assert_eq!(ram[0xc000], 0x15);
        assert_eq!(ram[0x10000], 0x15);
        assert_eq!(ram[0xff80], 0x87);
        assert_eq!(coverage[0xc000], 1);
        assert_eq!(coverage[0xe000], 0, "echo RAM must never imply valid gameplay RAM");
        assert_eq!(coverage[0xff7f], 0);
        assert_eq!(coverage[0xff80], 1);
        assert_eq!(coverage[0x16fff], 0);
    }

    #[test]
    fn ra_gba_mgba_full_memory_regions_are_copied_in_ra_order() {
        let mut iwram = vec![0x11u8; 0x8000];
        let mut ewram = vec![0x22u8; 0x40000];
        let mut sram = vec![0x33u8; 0x10000];
        let mut map = vec![
            test_ra_descriptor(&mut iwram, 0x03000000, 0, 0x8000),
            test_ra_descriptor(&mut ewram, 0x02000000, 0, 0x40000),
            test_ra_descriptor(&mut sram, 0x0e000000, 0, 0x10000),
        ];
        map[0].select = 0xFF000000; // Real mGBA uses a region selection mask.
        map[1].select = 0xFF000000;
        let mut ram = vec![0xEE; 0x58000];
        assert_eq!(copy_gba_achievement_map(&map, &mut ram), [0x8000, 0x40000, 0x10000]);
        assert!(ram[..0x8000].iter().all(|b| *b == 0x11));
        assert!(ram[0x8000..0x48000].iter().all(|b| *b == 0x22));
        assert!(ram[0x48000..].iter().all(|b| *b == 0x33));
    }

    #[test]
    fn ra_gba_gpsp_split_ewram_uses_every_descriptor_and_its_offset() {
        let mut iwram = vec![0u8; 0x10000];
        iwram[0x8000..].fill(0x99);
        let mut ewram = vec![0u8; 0x80000];
        let mut map = vec![test_ra_descriptor(&mut iwram, 0x03000000, 0x8000, 0x8000)];
        // gpSP-style EWRAM: 8 descriptors, each 0x8000 bytes, with
        // backing offsets 0x8000, 0x18000, ..., 0x78000.
        for index in 0..8 {
            let offset = 0x8000 + index * 0x10000;
            ewram[offset..offset + 0x8000].fill(0x40 + index as u8);
            map.push(test_ra_descriptor(
                &mut ewram, 0x02000000 + index * 0x8000, offset, 0x8000,
            ));
        }
        let mut ram = vec![0xEE; 0x58000];
        let valid = copy_gba_achievement_map(&map, &mut ram);
        assert_eq!(valid, [0x8000, 0x40000, 0]);
        assert_eq!(ram[0], 0x99);
        for index in 0..8 {
            let begin = 0x8000 + index * 0x8000;
            assert!(ram[begin..begin + 0x8000].iter().all(|b| *b == 0x40 + index as u8));
        }
    }

    #[test]
    fn ra_gba_missing_page_stops_at_contiguous_prefix_and_rejects_bad_offsets() {
        let mut ewram = vec![0x37u8; 0x10000];
        let first = test_ra_descriptor(&mut ewram, 0x02000000, 0, 0x8000);
        let third = test_ra_descriptor(&mut ewram, 0x02010000, 0x8000, 0x8000);
        let mut ram = vec![0xEE; 0x58000];
        let valid = copy_gba_achievement_map(&[first, third], &mut ram);
        assert_eq!(valid, [0, 0x8000, 0]);
        assert_eq!(ram[0x8000 + 0x8000], 0xEE);
        let malformed = test_ra_descriptor(&mut ewram, 0x03000000, usize::MAX - 2, 0x8000);
        assert_eq!(copy_gba_achievement_map(&[malformed], &mut ram), [0, 0, 0]);
    }

    #[test]
    fn arcade_ram_in_big_endian_words_reads_as_finalburn_neo_keeps_it() {
        let mut ram = [0x12, 0x34, 0x56, 0x78];
        swap_words(&mut ram);
        assert_eq!(ram, [0x34, 0x12, 0x78, 0x56]);
        assert!(home_map(27).unwrap().host_words && !home_map(1).unwrap().host_words);
    }

    #[test]
    fn every_home_map_fits_the_achievement_window() {
        for console in [1, 3, 7, 8, 11, 13, 14, 15, 24, 27, 53] {
            let map = home_map(console).expect("mapped console");
            assert!(map.ram <= map.mirror_to && map.mirror_to <= map.save_at, "{console}");
            assert!(map.save_at + map.save_max <= 0x40000, "{console}");
        }
        assert!(home_map(5).is_none() && home_map(4).is_none());
    }

    #[test]
    fn ra_memory_maps_are_copied_and_cleared_without_leaking_emulator_pointers() {
        let mut host = host_with(HashMap::new(), false);
        let mut iwram = vec![0x37u8; 0x8000];
        let desc = MemoryDescriptor {
            flags: 0,
            ptr: iwram.as_mut_ptr().cast(),
            offset: 0,
            start: 0x03000000,
            select: 0,
            disconnect: 0,
            len: iwram.len(),
            addrspace: ptr::null(),
        };
        let map = MemoryMap {
            descriptors: &desc,
            num_descriptors: 1,
        };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(SET_MEMORY_MAPS,
                (&map as *const MemoryMap).cast_mut().cast()) });
        }
        assert_eq!(host.memory.len(), 1);
        assert_eq!(host.memory[0].start, 0x03000000);
        assert_eq!(host.memory[0].len, 0x8000);
        // Core may replace its descriptors at runtime.
        let empty = MemoryMap {
            descriptors: ptr::null(),
            num_descriptors: 0,
        };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(SET_MEMORY_MAPS,
                (&empty as *const MemoryMap).cast_mut().cast()) });
        }
        assert!(host.memory.is_empty());
    }

    #[test]
    fn ra_memory_maps_reject_invalid_and_unbounded_descriptor_arrays() {
        let mut host = host_with(HashMap::new(), false);
        let malformed = MemoryMap {
            descriptors: ptr::null(),
            num_descriptors: 1,
        };
        let enormous = MemoryMap {
            descriptors: ptr::null(),
            num_descriptors: 1025,
        };
        {
            let _active = Active::bind(&mut host);
            assert!(!unsafe { environment(SET_MEMORY_MAPS,
                (&malformed as *const MemoryMap).cast_mut().cast()) });
            assert!(!unsafe { environment(SET_MEMORY_MAPS,
                (&enormous as *const MemoryMap).cast_mut().cast()) });
        }
        assert!(host.memory.is_empty());
    }

    #[test]
    fn pokedaisy_alone_gets_its_hud_drawn_by_slot() {
        let mut other = host_with(HashMap::new(), false);
        let probe = PdHudMessage { pixels: ptr::null(), src_w: 0, src_h: 0, x: 0, y: 0, w: 0, h: 0, pct: 0, active: 0 };
        {
            let _active = Active::bind(&mut other);
            assert!(!unsafe { environment(PD_ENV_SET_HUD, &probe as *const _ as *mut c_void) },
                "another core keeps its HUD in its picture");
        }
        let mut host = host_with(HashMap::new(), false);
        host.pd.enabled = true;
        let pixels = [0x80ff0000u32, 0x0000ff00, 0xff0000ff, 0x00000000];
        let hud = PdHudMessage { pixels: pixels.as_ptr(), src_w: 2, src_h: 2, x: 0, y: 0, w: 240, h: 160, pct: 50, active: 1 };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(PD_ENV_SET_HUD, &probe as *const _ as *mut c_void) });
            assert!(unsafe { environment(PD_ENV_SET_HUD, &hud as *const _ as *mut c_void) });
        }
        assert!(host.pd.hud_changed);
        host.pd.hud_changed = false;
        {
            let _active = Active::bind(&mut host);
            unsafe { environment(PD_ENV_SET_HUD, &hud as *const _ as *mut c_void) };
        }
        assert!(!host.pd.hud_changed, "the same HUD again is no change");
        assert_eq!(host.pd.hud_meta, (true, (2, 2), [0, 0, 240, 160], 50));
    }

    #[test]
    fn pokedaisy_asks_whether_slot_draws_its_hud() {
        let blank = || PdHudMessage { pixels: ptr::null(), src_w: 0, src_h: 0, x: 0, y: 0, w: 0, h: 0, pct: 0,
            active: PD_ENV_PROBE };
        let mut other = host_with(HashMap::new(), false);
        let mut probe = blank();
        {
            let _active = Active::bind(&mut other);
            assert!(!unsafe { environment(PD_ENV_SET_HUD, &mut probe as *mut _ as *mut c_void) });
        }
        assert_eq!(probe.active, PD_ENV_PROBE, "another core gets no answer");
        let mut host = host_with(HashMap::new(), false);
        host.pd.enabled = true;
        let mut probe = blank();
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(PD_ENV_SET_HUD, &mut probe as *mut _ as *mut c_void) });
        }
        assert_eq!(probe.active, 1, "slot. says it draws PokeDaisy's HUD");
        assert!(!host.pd.hud_changed, "the question is not a HUD");
    }

    #[test]
    fn pokedaisy_tells_its_view_and_slot_keeps_it_as_the_option() {
        let mut host = host_with(HashMap::new(), false);
        host.pd.enabled = true;
        let view = CString::new("zoom2").unwrap();
        let mut held = true;
        host.pd.hold = true;
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(SLOT_ENV_VIEW, view.as_ptr() as *mut c_void) });
            let mut asked = false;
            assert!(unsafe { environment(SLOT_ENV_HOLD, &mut asked as *mut bool as *mut c_void) });
            held = held && asked;
        }
        assert!(held);
        assert_eq!(host.pd.view.as_deref(), Some("zoom2"));
        assert_eq!(host.options.get("pokedaisy_aspect").and_then(|v| v.to_str().ok()), Some("zoom2"));
        assert!(!host.options_dirty, "the core knows its own pick");
    }

    #[test]
    fn set_variables_records_what_the_core_declared() {
        let mut host = host_with(HashMap::new(), false);
        let (a, _ak, _av) = declaration("mgba_sgb_borders", "Use Super Game Boy Borders; ON|OFF");
        let (b, _bk, _bv) =
            declaration("mgba_gb_colors_preset", "Game Boy Palette Preset; 0|1|2|3");
        let list = [a, b, end_of_list()];
        let ok = {
            let _active = Active::bind(&mut host);
            unsafe { environment(SET_VARIABLES, list.as_ptr() as *mut c_void) }
        };

        assert!(ok);
        assert_eq!(
            host.declared.get("mgba_sgb_borders").map(Vec::as_slice),
            Some(["ON".to_string(), "OFF".to_string()].as_slice())
        );
        assert_eq!(
            host.declared
                .get("mgba_gb_colors_preset")
                .map(Vec::as_slice),
            Some(["0", "1", "2", "3"].map(str::to_string).as_slice())
        );
        assert_eq!(
            host.declared.len(),
            2,
            "the walk ran past the terminator and read whatever was after it"
        );
        assert!(
            !host.declared.contains_key("mgba_sgb_border"),
            "a key the core never declared came back declared"
        );
    }

    #[test]
    fn set_variables_with_no_list_declares_nothing() {
        let mut host = host_with(HashMap::new(), false);
        host.declared
            .insert("stale".to_string(), vec!["x".to_string()]);

        let ok = {
            let _active = Active::bind(&mut host);
            unsafe { environment(SET_VARIABLES, ptr::null_mut()) }
        };

        assert!(ok);
        assert!(host.declared.is_empty(), "a stale declaration survived");
    }

    #[test]
    fn get_variable_writes_the_options_pointer_for_the_core_to_read() {
        let mut options = HashMap::new();
        options.insert("gpsp_serial".to_string(), CString::new("rfu").unwrap());
        let mut host = host_with(options, false);
        let _active = Active::bind(&mut host);

        let key = CString::new("gpsp_serial").unwrap();
        let mut var = Variable {
            key: key.as_ptr(),
            value: ptr::null(),
        };
        let ok = unsafe { environment(GET_VARIABLE, &mut var as *mut Variable as *mut c_void) };

        assert!(ok);
        let value = unsafe { CStr::from_ptr(var.value) };
        assert_eq!(value.to_str().unwrap(), "rfu");
    }

    #[test]
    fn get_variable_reports_false_for_an_unknown_key() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);

        let key = CString::new("nope").unwrap();
        let mut var = Variable {
            key: key.as_ptr(),
            value: ptr::null(),
        };
        let ok = unsafe { environment(GET_VARIABLE, &mut var as *mut Variable as *mut c_void) };

        assert!(!ok);
        assert!(var.value.is_null());
    }

    #[test]
    fn get_variable_update_reports_and_clears_the_dirty_flag() {
        let mut host = host_with(HashMap::new(), true);
        let _active = Active::bind(&mut host);

        let mut dirty = false;
        let ok =
            unsafe { environment(GET_VARIABLE_UPDATE, &mut dirty as *mut bool as *mut c_void) };
        assert!(ok);
        assert!(dirty, "first call must report the pending change");

        let mut dirty_again = true;
        let ok = unsafe {
            environment(
                GET_VARIABLE_UPDATE,
                &mut dirty_again as *mut bool as *mut c_void,
            )
        };
        assert!(ok);
        assert!(!dirty_again, "flag must be cleared after being read once");
    }

    #[test]
    fn get_variable_refuses_a_null_key() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);

        let mut var = Variable {
            key: ptr::null(),
            value: ptr::null(),
        };
        let ok = unsafe { environment(GET_VARIABLE, &mut var as *mut Variable as *mut c_void) };
        assert!(!ok);
    }

    thread_local! {
        static TEST_AUDIO_STATUS: RefCell<Vec<(bool, c_uint, bool)>> =
            const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn test_audio_status(active: bool, occupancy: c_uint, underrun: bool) {
        TEST_AUDIO_STATUS.with(|r| r.borrow_mut().push((active, occupancy, underrun)));
    }

    #[test]
    fn set_audio_buffer_status_callback_stores_what_the_core_hands_over() {
        let mut host = host_with(HashMap::new(), false);
        let mut cb = AudioBufferStatusCallback {
            callback: Some(test_audio_status),
        };
        let ok = {
            let _active = Active::bind(&mut host);
            unsafe {
                environment(
                    SET_AUDIO_BUFFER_STATUS_CALLBACK,
                    &mut cb as *mut AudioBufferStatusCallback as *mut c_void,
                )
            }
        };

        assert!(ok, "refusing this turns the cores' frameskip off entirely");
        assert!(host.audio_status.is_some(), "the callback was never stored");
    }

    #[test]
    fn set_audio_buffer_status_callback_null_withdraws_it() {
        let mut host = host_with(HashMap::new(), false);
        host.audio_status = Some(test_audio_status);
        let ok = {
            let _active = Active::bind(&mut host);
            unsafe { environment(SET_AUDIO_BUFFER_STATUS_CALLBACK, ptr::null_mut()) }
        };

        assert!(ok, "withdrawing is a legal call and must be answered true");
        assert!(host.audio_status.is_none());
    }

    #[test]
    fn set_frame_skip_tells_the_core_to_skip_by_reporting_an_underrun() {
        TEST_AUDIO_STATUS.with(|r| r.borrow_mut().clear());
        let mut host = host_with(HashMap::new(), false);
        host.audio_status = Some(test_audio_status);
        {
            let _active = Active::bind(&mut host);
            unsafe {
                report_audio_status(true);
                report_audio_status(false);
            }
        }

        TEST_AUDIO_STATUS.with(|r| {
            assert_eq!(
                r.borrow().as_slice(),
                &[(true, 0, true), (true, 100, false)],
                "the skip and the draw did not read as an underrun and a healthy buffer"
            );
        });
    }

    #[test]
    fn set_frame_skip_is_a_noop_when_the_core_registered_no_callback() {
        TEST_AUDIO_STATUS.with(|r| r.borrow_mut().clear());
        let mut host = host_with(HashMap::new(), false);
        {
            let _active = Active::bind(&mut host);
            unsafe { report_audio_status(true) };
        }

        TEST_AUDIO_STATUS.with(|r| assert!(r.borrow().is_empty()));
    }

    thread_local! {
        static TEST_RECEIVED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
        static TEST_RECEIVED_CLIENT_IDS: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
        static TEST_POLLS: Cell<u32> = const { Cell::new(0) };
        static TEST_START_CLIENT: Cell<Option<u16>> = const { Cell::new(None) };
        static TEST_STOP_CALLS: Cell<u32> = const { Cell::new(0) };
        static TEST_CONNECTED_CLIENT: Cell<Option<u16>> = const { Cell::new(None) };
        static TEST_DISCONNECTED_CLIENT: Cell<Option<u16>> = const { Cell::new(None) };
    }

    fn reset_test_netpacket_recorders() {
        TEST_RECEIVED.with(|r| r.borrow_mut().clear());
        TEST_RECEIVED_CLIENT_IDS.with(|c| c.borrow_mut().clear());
        TEST_POLLS.with(|p| p.set(0));
        TEST_START_CLIENT.with(|c| c.set(None));
        TEST_STOP_CALLS.with(|c| c.set(0));
        TEST_CONNECTED_CLIENT.with(|c| c.set(None));
        TEST_DISCONNECTED_CLIENT.with(|c| c.set(None));
    }

    unsafe extern "C" fn test_receive(buf: *const c_void, len: usize, client_id: u16) {
        let bytes = std::slice::from_raw_parts(buf as *const u8, len).to_vec();
        TEST_RECEIVED.with(|r| r.borrow_mut().push(bytes));
        TEST_RECEIVED_CLIENT_IDS.with(|c| c.borrow_mut().push(client_id));
    }

    unsafe extern "C" fn test_receive_reentrant(buf: *const c_void, len: usize, client_id: u16) {
        test_receive(buf, len, client_id);
        let reentrant = b"reentrant";
        netpacket_send(0, reentrant.as_ptr() as *const c_void, reentrant.len(), 0);
    }

    unsafe extern "C" fn test_start_reentrant(
        client_id: u16,
        _send: NetpacketSend,
        poll_receive: NetpacketPollReceive,
    ) {
        TEST_START_CLIENT.with(|c| c.set(Some(client_id)));
        poll_receive();
    }

    unsafe extern "C" fn test_poll() {
        TEST_POLLS.with(|p| p.set(p.get() + 1));
    }

    unsafe extern "C" fn test_start(
        client_id: u16,
        _send: NetpacketSend,
        _poll_receive: NetpacketPollReceive,
    ) {
        TEST_START_CLIENT.with(|c| c.set(Some(client_id)));
    }

    unsafe extern "C" fn test_stop() {
        TEST_STOP_CALLS.with(|c| c.set(c.get() + 1));
    }

    unsafe extern "C" fn test_connected(client_id: u16) -> bool {
        TEST_CONNECTED_CLIENT.with(|c| c.set(Some(client_id)));
        true
    }

    unsafe extern "C" fn test_disconnected(client_id: u16) {
        TEST_DISCONNECTED_CLIENT.with(|c| c.set(Some(client_id)));
    }

    fn test_netpacket_callback() -> NetpacketCallback {
        NetpacketCallback {
            start: Some(test_start),
            receive: Some(test_receive),
            stop: None,
            poll: Some(test_poll),
            connected: None,
            disconnected: None,
            protocol_version: ptr::null(),
        }
    }

    unsafe extern "C" fn test_reject_link(_client_id: u16) -> bool { false }

    #[test]
    fn gp_sp_refusing_serial_peer_never_activates_fake_link() {
        let mut host = host_with(HashMap::new(), false);
        let mut cb = test_netpacket_callback();
        cb.connected = Some(test_reject_link);
        cb.stop = Some(test_stop);
        host.netpacket = Some(cb);
        let accepted = {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) }
        };
        assert!(!accepted, "Rejected serial peer cannot be marked connected");
        assert!(!host.net.is_active());
        assert!(host.net_peer.is_none());
    }

    #[test]
    fn gpsp_null_poll_is_valid_for_real_netpacket_mode() {
        // Pinned gpSP (5819380c) registers start/receive/stop and
        // deliberately sets poll=NULL. The emulator supplies its own
        // netpacket_poll_receive callback to the frontend during start().
        let mut callback = test_netpacket_callback();
        callback.stop = Some(test_stop);
        callback.poll = None;
        assert!(netpacket_ready(&callback));
        callback.start = None;
        assert!(!netpacket_ready(&callback));
        callback.start = Some(test_start);
        // A NULL callback is optional; this must never disable gpSP Wireless.
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(callback);
        assert!(host.netpacket.as_ref().is_some_and(netpacket_ready));
    }

    #[test]
    fn set_netpacket_interface_stores_the_callback_the_core_hands_over() {
        let mut host = host_with(HashMap::new(), false);
        let mut cb = test_netpacket_callback();
        let ok = {
            let _active = Active::bind(&mut host);
            unsafe {
                environment(
                    SET_NETPACKET_INTERFACE,
                    &mut cb as *mut NetpacketCallback as *mut c_void,
                )
            }
        };

        assert!(ok);
        assert!(host.netpacket.is_some(), "the callback was never stored");
    }

    #[test]
    fn set_netpacket_interface_null_data_withdraws_the_interface() {
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        let ok = {
            let _active = Active::bind(&mut host);
            unsafe { environment(SET_NETPACKET_INTERFACE, ptr::null_mut()) }
        };

        assert!(ok, "withdrawing is a legal call and must be answered true");
        assert!(
            host.netpacket.is_none(),
            "a NULL data pointer must clear a previously registered callback"
        );
    }

    #[test]
    fn netpacket_send_pushes_the_cores_packet_onto_outbound() {
        let mut host = host_with(HashMap::new(), false);
        let packet = b"link cable byte";
        {
            let _active = Active::bind(&mut host);
            unsafe {
                netpacket_send(
                    NETPACKET_RELIABLE,
                    packet.as_ptr() as *const c_void,
                    packet.len(),
                    0,
                )
            };
        }

        assert_eq!(host.net.take_outbound().as_deref(), Some(&packet[..]));
        assert_eq!(host.net.take_outbound(), None, "only one packet was sent");
    }

    #[test]
    fn netpacket_send_ignores_a_null_or_empty_packet() {
        let mut host = host_with(HashMap::new(), false);
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_send(0, ptr::null(), 4, 0) };
            unsafe { netpacket_send(0, [1u8].as_ptr() as *const c_void, 0, 0) };
        }

        assert_eq!(
            host.net.take_outbound(),
            None,
            "a null buffer or zero length must not enqueue a phantom packet"
        );
    }

    #[test]
    fn netpacket_poll_receive_drains_inbound_into_the_cores_receive_in_order() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.set_active(true);
        host.net_peer = Some(1);
        host.net.push_inbound(b"first".to_vec());
        host.net.push_inbound(b"second".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_poll_receive() };
        }

        TEST_RECEIVED.with(|r| {
            assert_eq!(
                r.borrow().as_slice(),
                &[b"first".to_vec(), b"second".to_vec()],
                "order was not kept"
            );
        });
        assert_eq!(host.net.take_inbound(), None, "queue must be drained");
    }

    #[test]
    fn netpacket_poll_receive_does_nothing_without_a_receive_callback() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.net.set_active(true);
        host.net.push_inbound(b"stranded".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_poll_receive() };
        }

        TEST_RECEIVED.with(|r| assert!(r.borrow().is_empty()));
        assert_eq!(
            host.net.take_inbound().as_deref(),
            Some(&b"stranded"[..]),
            "with nowhere to hand the packet it must be left queued, not dropped"
        );
    }

    #[test]
    fn netpacket_poll_receive_does_nothing_once_the_session_is_no_longer_active() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.push_inbound(b"stale".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_poll_receive() };
        }

        TEST_RECEIVED.with(|r| assert!(r.borrow().is_empty(), "an ended session reached the core"));
        assert_eq!(
            host.net.take_inbound().as_deref(),
            Some(&b"stale"[..]),
            "the packet must be left queued, not delivered to a session that already ended"
        );
    }

    #[test]
    fn netpacket_poll_receive_does_nothing_without_a_recorded_peer() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.set_active(true);
        host.net.push_inbound(b"orphaned".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_poll_receive() };
        }

        TEST_RECEIVED.with(|r| {
            assert!(
                r.borrow().is_empty(),
                "a packet must not be delivered with no peer to tag it"
            )
        });
        assert_eq!(
            host.net.take_inbound().as_deref(),
            Some(&b"orphaned"[..]),
            "the packet must be left queued, not delivered mislabelled as our own id"
        );
    }

    #[test]
    fn netpacket_poll_receive_tags_packets_with_the_peers_client_id() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) };
        }
        reset_test_netpacket_recorders();
        host.net.push_inbound(b"from the peer".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_poll_receive() };
        }

        TEST_RECEIVED_CLIENT_IDS.with(|c| {
            assert_eq!(
                c.borrow().as_slice(),
                &[1],
                "packets must be tagged with the peer's id, not the host's own"
            );
        });
    }

    #[test]
    fn drain_link_hands_the_core_everything_waiting_then_polls() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.set_active(true);
        host.net_peer = Some(1);
        host.net.push_inbound(b"queued".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED.with(|r| assert_eq!(r.borrow().as_slice(), &[b"queued".to_vec()]));
        TEST_POLLS.with(|p| assert_eq!(p.get(), 1, "poll must run once a frame"));
    }

    #[test]
    fn drain_link_polls_even_with_nothing_inbound() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.set_active(true);
        host.net_peer = Some(1);
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_POLLS.with(|p| assert_eq!(p.get(), 1));
    }

    #[test]
    fn drain_link_skips_poll_when_the_core_offered_none() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            poll: None,
            ..test_netpacket_callback()
        });
        host.net.set_active(true);
        host.net_peer = Some(1);
        host.net.push_inbound(b"still delivered".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED.with(|r| {
            assert_eq!(r.borrow().as_slice(), &[b"still delivered".to_vec()]);
        });
        TEST_POLLS.with(|p| assert_eq!(p.get(), 0, "poll is optional and was not offered"));
    }

    #[test]
    fn drain_link_is_a_noop_when_the_core_never_registered_netpacket() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.net.set_active(true);
        host.net.push_inbound(b"nobody asked".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED.with(|r| assert!(r.borrow().is_empty()));
        TEST_POLLS.with(|p| assert_eq!(p.get(), 0));
        assert_eq!(
            host.net.take_inbound().as_deref(),
            Some(&b"nobody asked"[..]),
            "with no registered core the packet must be left queued, not lost"
        );
    }

    #[test]
    fn drain_link_does_nothing_once_the_session_is_no_longer_active() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.push_inbound(b"stale".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED.with(|r| assert!(r.borrow().is_empty(), "an ended session reached the core"));
        TEST_POLLS.with(|p| assert_eq!(p.get(), 0, "an ended session must not be polled either"));
        assert_eq!(
            host.net.take_inbound().as_deref(),
            Some(&b"stale"[..]),
            "the packet must be left queued, not delivered to a session that already ended"
        );
    }

    #[test]
    fn drain_link_does_nothing_without_a_recorded_peer() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        host.net.set_active(true);
        host.net.push_inbound(b"orphaned".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED.with(|r| {
            assert!(
                r.borrow().is_empty(),
                "a packet must not be delivered with no peer to tag it"
            )
        });
        TEST_POLLS.with(|p| {
            assert_eq!(
                p.get(),
                0,
                "must not even poll with no peer to tag a receive"
            )
        });
        assert_eq!(
            host.net.take_inbound().as_deref(),
            Some(&b"orphaned"[..]),
            "the packet must be left queued, not delivered mislabelled as our own id"
        );
    }

    #[test]
    fn drain_link_tags_packets_with_the_peers_client_id() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) };
        }
        reset_test_netpacket_recorders();
        host.net.push_inbound(b"from the peer".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED_CLIENT_IDS.with(|c| {
            assert_eq!(
                c.borrow().as_slice(),
                &[1],
                "packets must be tagged with the peer's id, not our own"
            );
        });
    }

    #[test]
    fn drain_link_survives_the_reentrancy_gpsp_documents() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            receive: Some(test_receive_reentrant),
            ..test_netpacket_callback()
        });
        host.net.set_active(true);
        host.net_peer = Some(1);
        host.net.push_inbound(b"queued".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { drain_link() };
        }

        TEST_RECEIVED.with(|r| assert_eq!(r.borrow().as_slice(), &[b"queued".to_vec()]));
        assert_eq!(
            host.net.take_outbound().as_deref(),
            Some(&b"reentrant"[..]),
            "the reentrant netpacket_send call must still reach outbound"
        );
    }

    #[test]
    fn netpacket_poll_receive_survives_the_reentrancy_gpsp_documents() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            receive: Some(test_receive_reentrant),
            ..test_netpacket_callback()
        });
        host.net.set_active(true);
        host.net_peer = Some(1);
        host.net.push_inbound(b"queued".to_vec());
        {
            let _active = Active::bind(&mut host);
            unsafe { netpacket_poll_receive() };
        }

        assert_eq!(host.net.take_outbound().as_deref(), Some(&b"reentrant"[..]));
    }

    #[test]
    fn begin_link_survives_a_core_that_reenters_from_start() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            start: Some(test_start_reentrant),
            ..test_netpacket_callback()
        });
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) };
        }

        TEST_START_CLIENT.with(|c| assert_eq!(c.get(), Some(0)));
        assert!(host.net.is_active());
    }

    #[test]
    fn begin_link_hands_the_core_its_client_id_and_marks_the_session_active() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());
        assert!(
            !host.net.is_active(),
            "a fresh link is not backing a session"
        );
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(1) };
        }

        TEST_START_CLIENT.with(|c| assert_eq!(c.get(), Some(1), "client id was not forwarded"));
        assert!(
            host.net.is_active(),
            "starting a session must mark the link active"
        );
    }

    #[test]
    fn begin_link_is_a_noop_when_the_core_never_registered_netpacket() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) };
        }

        TEST_START_CLIENT.with(|c| assert_eq!(c.get(), None, "nothing to start, nothing called"));
        assert!(!host.net.is_active());
    }

    #[test]
    fn begin_link_calls_connected_with_the_peers_client_id() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            connected: Some(test_connected),
            ..test_netpacket_callback()
        });
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) };
        }

        TEST_CONNECTED_CLIENT.with(|c| {
            assert_eq!(
                c.get(),
                Some(1),
                "connected was not called with the peer's id"
            )
        });
    }

    #[test]
    fn begin_link_is_fine_with_no_connected_callback() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());

        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(0) };
        }

        assert!(
            host.net.is_active(),
            "a missing connected callback must not stop the session from starting"
        );
    }

    #[test]
    fn halt_link_calls_the_cores_stop_when_it_registered_one() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            stop: Some(test_stop),
            ..test_netpacket_callback()
        });
        {
            let _active = Active::bind(&mut host);
            unsafe { halt_link() };
        }

        TEST_STOP_CALLS.with(|c| assert_eq!(c.get(), 1, "stop was never called"));
    }

    #[test]
    fn halt_link_is_a_noop_when_the_core_never_offered_a_stop() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(test_netpacket_callback());

        {
            let _active = Active::bind(&mut host);
            unsafe { halt_link() };
        }

        TEST_STOP_CALLS.with(|c| assert_eq!(c.get(), 0));
    }

    #[test]
    fn halt_link_calls_disconnected_with_the_peers_client_id() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            disconnected: Some(test_disconnected),
            ..test_netpacket_callback()
        });
        {
            let _active = Active::bind(&mut host);
            unsafe { begin_link(1) };
        }
        {
            let _active = Active::bind(&mut host);
            unsafe { halt_link() };
        }

        TEST_DISCONNECTED_CLIENT.with(|c| {
            assert_eq!(
                c.get(),
                Some(0),
                "disconnected was not called with the peer's id"
            )
        });
    }

    #[test]
    fn halt_link_does_not_call_disconnected_when_no_session_ever_started() {
        reset_test_netpacket_recorders();
        let mut host = host_with(HashMap::new(), false);
        host.netpacket = Some(NetpacketCallback {
            disconnected: Some(test_disconnected),
            ..test_netpacket_callback()
        });

        {
            let _active = Active::bind(&mut host);
            unsafe { halt_link() };
        }

        TEST_DISCONNECTED_CLIENT.with(|c| assert_eq!(c.get(), None, "nothing was ever connected"));
    }

    #[test]
    fn input_state_answers_each_port_from_its_own_mask() {
        let mut host = host_with(HashMap::new(), false);
        host.inputs = [ButtonMask::A, ButtonMask::B | ButtonMask::START];
        let _active = Active::bind(&mut host);

        let mask = |port| unsafe { input_state(port, DEVICE_JOYPAD, 0, JOYPAD_MASK) } as u16;
        assert_eq!(mask(0), ButtonMask::A);
        assert_eq!(mask(1), ButtonMask::B | ButtonMask::START);
    }

    #[test]
    fn input_state_answers_single_buttons_on_port_1() {
        let mut host = host_with(HashMap::new(), false);
        host.inputs = [0, ButtonMask::B];
        let _active = Active::bind(&mut host);

        let button = |id| unsafe { input_state(1, DEVICE_JOYPAD, 0, id) };
        assert_eq!(button(0), 1, "B is bit 0 of the libretro joypad");
        assert_eq!(button(8), 0, "A is not held on port 1");
    }

    #[test]
    fn input_state_answers_nothing_past_port_1() {
        let mut host = host_with(HashMap::new(), false);
        host.inputs = [u16::MAX, u16::MAX];
        let _active = Active::bind(&mut host);

        assert_eq!(unsafe { input_state(2, DEVICE_JOYPAD, 0, JOYPAD_MASK) }, 0);
    }

    #[test]
    fn a_small_picture_is_centred_in_the_buffer() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);
        let frame = vec![0xffu8; 160 * 144 * 4];
        unsafe { video_refresh(frame.as_ptr() as *const c_void, 160, 144, 160 * 4) };

        let lit =
            |x: usize, y: usize| unsafe { with_host(|h| h.video[(y * 240 + x) * 4]) }.unwrap() != 0;
        assert!(lit(40, 8), "the top left of the picture is not at (40, 8)");
        assert!(lit(199, 151), "the bottom right is not at (199, 151)");
        assert!(!lit(39, 8), "the picture starts one column too early");
        assert!(!lit(40, 7), "the picture starts one row too early");
    }

    #[test]
    fn the_margin_is_cleared_when_the_picture_shrinks() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);
        unsafe {
            let full = vec![0xffu8; 240 * 160 * 4];
            video_refresh(full.as_ptr() as *const c_void, 240, 160, 240 * 4);
            let small = vec![0x11u8; 160 * 144 * 4];
            video_refresh(small.as_ptr() as *const c_void, 160, 144, 160 * 4);
        }
        let corner = unsafe { with_host(|h| h.video[0]) }.unwrap();
        assert_eq!(corner, 0, "the previous picture is still in the margin");
    }

    fn gradient(w: usize, h: usize) -> Vec<u8> {
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                px[o] = x as u8;
                px[o + 1] = y as u8;
                px[o + 2] = (x ^ y) as u8;
            }
        }
        px
    }

    #[test]
    fn a_full_size_picture_is_unmoved() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);
        let frame = gradient(GBA_W as usize, GBA_H as usize);
        unsafe {
            video_refresh(
                frame.as_ptr() as *const c_void,
                GBA_W,
                GBA_H,
                GBA_W as usize * 4,
            )
        };

        assert_eq!(unsafe { with_host(|h| h.video.clone()) }.unwrap(), frame);
    }

    #[test]
    fn get_can_dupe_tells_a_core_the_frontend_keeps_the_last_frame() {
        assert_eq!(GET_CAN_DUPE, 3);

        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);

        let mut can_dupe = false;
        let ok = unsafe { environment(GET_CAN_DUPE, &mut can_dupe as *mut bool as *mut c_void) };

        assert!(ok, "a core that asks has to be answered, not ignored");
        assert!(
            can_dupe,
            "the frontend does keep the last frame, so it must say so"
        );
    }

    #[test]
    fn get_can_dupe_refuses_a_null_pointer() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);

        assert!(!unsafe { environment(GET_CAN_DUPE, ptr::null_mut()) });
    }

    #[test]
    fn a_duplicate_frame_leaves_the_previous_picture_exactly_as_it_was() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);
        let frame = gradient(GBA_W as usize, GBA_H as usize);
        unsafe {
            video_refresh(
                frame.as_ptr() as *const c_void,
                GBA_W,
                GBA_H,
                GBA_W as usize * 4,
            );
            video_refresh(ptr::null(), GBA_W, GBA_H, GBA_W as usize * 4);
        }

        assert_eq!(
            unsafe { with_host(|h| h.video.clone()) }.unwrap(),
            frame,
            "a duplicate frame changed the picture instead of keeping it"
        );
    }

    #[test]
    fn a_duplicate_frame_keeps_a_centred_game_boy_picture_where_it_is() {
        let mut host = host_with(HashMap::new(), false);
        let _active = Active::bind(&mut host);
        let frame = gradient(160, 144);
        unsafe { video_refresh(frame.as_ptr() as *const c_void, 160, 144, 160 * 4) };
        let drawn = unsafe { with_host(|h| h.video.clone()) }.unwrap();

        unsafe {
            video_refresh(ptr::null(), 160, 144, 160 * 4);
            video_refresh(ptr::null(), 160, 144, 160 * 4);
        }

        let kept = unsafe { with_host(|h| h.video.clone()) }.unwrap();
        assert_eq!(kept, drawn, "the picture did not survive two duplicates");
        let lit = (58 * GBA_W as usize + 140) * 4;
        assert_eq!(
            &kept[lit..lit + 3],
            &[100u8, 50, 100 ^ 50],
            "the picture was blanked or moved where a duplicate should have kept it"
        );
    }
    #[test]
    fn libretro_default_and_explicit_0rgb1555_are_supported() {
        assert!(matches!(PixelFormat::default(), PixelFormat::Rgb1555));
        let mut host = host_with(HashMap::new(), false);
        {
            let _active = Active::bind(&mut host);
            let mut format = PIXEL_FORMAT_0RGB1555;
            assert!(unsafe {
                environment(SET_PIXEL_FORMAT, &mut format as *mut _ as *mut c_void)
            });
        }
        assert!(matches!(host.format, PixelFormat::Rgb1555));
    }

    #[test]
    fn a_turned_native_frame_is_turned_counter_clockwise() {
        let mut host = host_with(HashMap::new(), false);
        host.native = true;
        host.format = PixelFormat::Xrgb8888;
        // 3x2: a b c / d e f, one byte of colour per pixel.
        let px = |v: u8| [v, 0, 0, 0];
        let frame: Vec<u8> = [1, 2, 3, 4, 5, 6].into_iter().flat_map(px).collect();
        let picture = |host: &Host| host.video.chunks_exact(4).map(|p| p[0]).collect::<Vec<_>>();
        let show = |host: &mut Host, steps: c_uint| {
            let _active = Active::bind(host);
            unsafe {
                assert!(environment(SET_ROTATION, &steps as *const c_uint as *mut c_void));
                video_refresh(frame.as_ptr().cast(), 3, 2, 12);
            }
        };
        show(&mut host, 1);
        assert_eq!(host.frame, (2, 3));
        assert_eq!(picture(&host), vec![3, 6, 2, 5, 1, 4]);
        show(&mut host, 2);
        assert_eq!(host.frame, (3, 2));
        assert_eq!(picture(&host), vec![6, 5, 4, 3, 2, 1]);
        show(&mut host, 3);
        assert_eq!(host.frame, (2, 3));
        assert_eq!(picture(&host), vec![4, 1, 5, 2, 6, 3]);
        show(&mut host, 0);
        assert_eq!(host.frame, (3, 2));
        assert_eq!(picture(&host), vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn bsnes_rgb1555_native_video_copies_complete_rows_and_correct_colours() {
        let mut host = host_with(HashMap::new(), false);
        host.native = true;
        host.format = PixelFormat::Rgb1555;
        // 3 pixels, one padding pixel per row. The padding cannot become
        // part of either rendered row even when pitch > width * 2.
        let frame: [u16; 8] = [
            0x7c00, 0x03e0, 0x001f, 0x1111,
            0x7fff, 0x0000, 0x4210, 0x2222,
        ];
        {
            let _active = Active::bind(&mut host);
            unsafe { video_refresh(frame.as_ptr().cast(), 3, 2, 8); }
        }
        assert_eq!(host.frame, (3, 2));
        assert_eq!(host.video.len(), 3 * 2 * 4);
        assert_eq!(&host.video[0..4], &[0, 0, 255, 0]); // red
        assert_eq!(&host.video[4..8], &[0, 255, 0, 0]); // green
        assert_eq!(&host.video[8..12], &[255, 0, 0, 0]); // blue
        assert_eq!(&host.video[12..16], &[255, 255, 255, 0]); // second row white
        assert_eq!(&host.video[16..20], &[0, 0, 0, 0]);
        assert_eq!(&host.video[20..24], &[132, 132, 132, 0]); // 0x4210
    }

    #[test]
    fn rgb1555_handheld_canvas_keeps_centered_pixels_and_black_margins() {
        let mut host = host_with(HashMap::new(), false);
        host.format = PixelFormat::Rgb1555;
        let frame = [0x7c00u16, 0x001fu16];
        {
            let _active = Active::bind(&mut host);
            unsafe { video_refresh(frame.as_ptr().cast(), 2, 1, 4); }
        }
        let x = (GBA_W as usize - 2) / 2;
        let y = (GBA_H as usize - 1) / 2;
        let offset = (y * GBA_W as usize + x) * 4;
        assert_eq!(&host.video[offset..offset + 4], &[0, 0, 255, 0]);
        assert_eq!(&host.video[offset + 4..offset + 8], &[255, 0, 0, 0]);
        assert_eq!(&host.video[0..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn ps1_hi_res_native_frames_are_not_clipped() {
        assert_eq!(NATIVE_MAX, 720);
        let mut host = host_with(HashMap::new(), false);
        host.native = true;
        host.format = PixelFormat::Xrgb8888;
        let frame = vec![0x42u8; 640 * 512 * 4];
        {
            let _active = Active::bind(&mut host);
            unsafe { video_refresh(frame.as_ptr().cast(), 640, 512, 640 * 4) };
        }
        assert_eq!(host.frame, (640, 512));
        assert_eq!(host.video.len(), 640 * 512 * 4);
        assert_eq!(host.video[host.video.len() - 4], 0x42);
    }

    #[test]
    fn ps1_dualshock_device_id_and_all_joypad_buttons_match_swanstation() {
        // SwanStation registers: 1 = Digital Controller, 261 = Analog Controller (DualShock),
        // 517 = Analog Joystick (SCPH-1110 flightstick).
        // PCSX ReARMed registers the inverse for subclasses 0/1:
        // 261 = Analog Joystick (PSE_PAD_TYPE_ANALOGJOY), 517 = DualShock (PSE_PAD_TYPE_ANALOGPAD).
        assert_eq!(DEVICE_PSX_DUALSHOCK, 261);
        assert_ne!(DEVICE_PSX_DUALSHOCK, 517);
        assert_eq!(DEVICE_PCSX_REARMED_DUALSHOCK, 517);
        assert_ne!(DEVICE_PCSX_REARMED_DUALSHOCK, DEVICE_PSX_DUALSHOCK);

        let mut host = host_with(HashMap::new(), false);
        let buttons = [
            (0u32, ButtonMask::B),      // Cross
            (1, ButtonMask::Y),         // Square
            (2, ButtonMask::SELECT),    // Select
            (3, ButtonMask::START),     // Start
            (4, ButtonMask::UP),        // D-Pad Up
            (5, ButtonMask::DOWN),      // D-Pad Down
            (6, ButtonMask::LEFT),      // D-Pad Left
            (7, ButtonMask::RIGHT),     // D-Pad Right
            (8, ButtonMask::A),         // Circle
            (9, ButtonMask::X),         // Triangle
            (10, ButtonMask::L),        // L1
            (11, ButtonMask::R),        // R1
            (12, ButtonMask::L2),       // L2
            (13, ButtonMask::R2),       // R2
            (14, ButtonMask::L3),       // L3
            (15, ButtonMask::R3),       // R3
        ];
        for (id, bit) in buttons {
            host.inputs = [bit, 0];
            let _active = Active::bind(&mut host);
            assert_eq!(unsafe { input_state(0, DEVICE_JOYPAD, 0, id) }, 1, "id {id}");
            assert_eq!(
                unsafe { input_state(0, DEVICE_JOYPAD, 0, JOYPAD_MASK) } as u16,
                bit,
                "mask for id {id}"
            );
        }

        host.inputs = [ButtonMask::L2 | ButtonMask::R2 | ButtonMask::R3, 0];
        let _active = Active::bind(&mut host);
        assert_eq!(unsafe { input_state(0, DEVICE_JOYPAD, 0, 12) }, 1);
        assert_eq!(unsafe { input_state(0, DEVICE_JOYPAD, 0, 13) }, 1);
        assert_eq!(unsafe { input_state(0, DEVICE_JOYPAD, 0, 14) }, 0);
        assert_eq!(unsafe { input_state(0, DEVICE_JOYPAD, 0, 15) }, 1);
        assert_eq!(
            unsafe { input_state(0, DEVICE_JOYPAD, 0, JOYPAD_MASK) } as u16,
            ButtonMask::L2 | ButtonMask::R2 | ButtonMask::R3
        );
        assert_eq!(unsafe { input_state(0, DEVICE_ANALOG, 0, 0) }, 0);
        assert_eq!(unsafe { input_state(0, DEVICE_ANALOG, 1, 1) }, 0);
    }

    #[test]
    fn swanstation_environment_queries_report_bitmasks_language_and_assets_dir() {
        let mut host = host_with(HashMap::new(), false);
        host.system_dir = CString::new("/data/bios").unwrap();
        let _active = Active::bind(&mut host);

        assert!(unsafe { environment(GET_INPUT_BITMASKS, ptr::null_mut()) });
        assert!(unsafe { environment(SET_CONTROLLER_INFO, ptr::null_mut()) });
        assert!(unsafe { environment(SET_INPUT_DESCRIPTORS, ptr::null_mut()) });

        let mut lang: c_uint = 99;
        assert!(unsafe { environment(GET_LANGUAGE, &mut lang as *mut c_uint as *mut c_void) });
        assert_eq!(lang, 0);
        assert!(!unsafe { environment(GET_LANGUAGE, ptr::null_mut()) });

        let mut assets: *const c_char = ptr::null();
        assert!(unsafe {
            environment(
                GET_CORE_ASSETS_DIRECTORY,
                &mut assets as *mut *const c_char as *mut c_void,
            )
        });
        assert_eq!(unsafe { CStr::from_ptr(assets) }.to_str().unwrap(), "/data/bios");

        let mut opt_ver: c_uint = 0;
        assert!(unsafe {
            environment(
                GET_CORE_OPTIONS_VERSION,
                &mut opt_ver as *mut c_uint as *mut c_void,
            )
        });
        assert_eq!(opt_ver, 2);

        let mut disk_ver: c_uint = 0;
        assert!(unsafe {
            environment(
                GET_DISK_CONTROL_INTERFACE_VERSION,
                &mut disk_ver as *mut c_uint as *mut c_void,
            )
        });
        assert_eq!(disk_ver, 1);
    }

    fn empty_option_values() -> [CoreOptionValue; NUM_CORE_OPTION_VALUES_MAX] {
        [CoreOptionValue {
            value: ptr::null(),
            label: ptr::null(),
        }; NUM_CORE_OPTION_VALUES_MAX]
    }

    #[test]
    fn core_options_v1_and_v2_populate_declared_options_and_descriptions() {
        let mut host = host_with(HashMap::new(), false);
        let key = CString::new("swanstation_GPU_Renderer").unwrap();
        let desc = CString::new("GPU Renderer").unwrap();
        let v_sw = CString::new("Software").unwrap();
        let v_hw = CString::new("Hardware").unwrap();
        let mut values = empty_option_values();
        values[0] = CoreOptionValue { value: v_sw.as_ptr(), label: v_sw.as_ptr() };
        values[1] = CoreOptionValue { value: v_hw.as_ptr(), label: v_hw.as_ptr() };

        let defs_v2 = [
            CoreOptionV2Definition {
                key: key.as_ptr(),
                desc: desc.as_ptr(),
                desc_categorized: ptr::null(),
                info: ptr::null(),
                info_categorized: ptr::null(),
                category_key: ptr::null(),
                values,
                default_value: v_sw.as_ptr(),
            },
            CoreOptionV2Definition {
                key: ptr::null(),
                desc: ptr::null(),
                desc_categorized: ptr::null(),
                info: ptr::null(),
                info_categorized: ptr::null(),
                category_key: ptr::null(),
                values: empty_option_values(),
                default_value: ptr::null(),
            },
        ];
        let mut v2 = CoreOptionsV2 {
            categories: ptr::null_mut(),
            definitions: defs_v2.as_ptr() as *mut CoreOptionV2Definition,
        };
        let mut v2_intl = CoreOptionsV2Intl {
            us: &mut v2,
            local: ptr::null_mut(),
        };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe {
                environment(
                    SET_CORE_OPTIONS_V2_INTL,
                    &mut v2_intl as *mut CoreOptionsV2Intl as *mut c_void,
                )
            });
        }
        assert_eq!(
            host.declared.get("swanstation_GPU_Renderer").map(Vec::as_slice),
            Some(["Software".to_string(), "Hardware".to_string()].as_slice())
        );
        assert_eq!(
            host.declared_desc.get("swanstation_GPU_Renderer").map(String::as_str),
            Some("GPU Renderer")
        );

        // V1 INTL replaces declarations cleanly.
        let key1 = CString::new("swanstation_CPU_ExecutionMode").unwrap();
        let desc1 = CString::new("CPU Execution Mode").unwrap();
        let v_rec = CString::new("Recompiler").unwrap();
        let mut values1 = empty_option_values();
        values1[0] = CoreOptionValue { value: v_rec.as_ptr(), label: ptr::null() };
        let defs_v1 = [
            CoreOptionDefinition {
                key: key1.as_ptr(),
                desc: desc1.as_ptr(),
                info: ptr::null(),
                values: values1,
                default_value: v_rec.as_ptr(),
            },
            CoreOptionDefinition {
                key: ptr::null(),
                desc: ptr::null(),
                info: ptr::null(),
                values: empty_option_values(),
                default_value: ptr::null(),
            },
        ];
        let mut v1_intl = CoreOptionsIntl {
            us: defs_v1.as_ptr() as *mut CoreOptionDefinition,
            local: ptr::null_mut(),
        };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe {
                environment(
                    SET_CORE_OPTIONS_INTL,
                    &mut v1_intl as *mut CoreOptionsIntl as *mut c_void,
                )
            });
        }
        assert_eq!(
            host.declared.get("swanstation_CPU_ExecutionMode").map(Vec::as_slice),
            Some(["Recompiler".to_string()].as_slice())
        );
        assert_eq!(
            host.declared_desc.get("swanstation_CPU_ExecutionMode").map(String::as_str),
            Some("CPU Execution Mode")
        );
        assert!(!host.declared.contains_key("swanstation_GPU_Renderer"));

        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(SET_CORE_OPTIONS_V2, ptr::null_mut()) });
        }
        assert!(host.declared.is_empty());
        assert!(host.declared_desc.is_empty());
    }

    thread_local! {
        static TEST_DISK_EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static TEST_DISK_EJECTED: Cell<bool> = const { Cell::new(false) };
        static TEST_DISK_INDEX: Cell<c_uint> = const { Cell::new(0) };
        static TEST_DISK_FAIL_AT: Cell<u8> = const { Cell::new(0) };
    }

    fn reset_test_disk(index: c_uint, fail_at: u8) {
        TEST_DISK_EVENTS.with(|e| e.borrow_mut().clear());
        TEST_DISK_EJECTED.with(|e| e.set(false));
        TEST_DISK_INDEX.with(|i| i.set(index));
        TEST_DISK_FAIL_AT.with(|f| f.set(fail_at));
    }

    unsafe extern "C" fn test_set_eject(ejected: bool) -> bool {
        TEST_DISK_EVENTS.with(|e| e.borrow_mut().push(format!("eject:{ejected}")));
        let fail = TEST_DISK_FAIL_AT.with(Cell::get);
        if (ejected && fail == 1) || (!ejected && fail == 3) {
            return false;
        }
        TEST_DISK_EJECTED.with(|s| s.set(ejected));
        true
    }

    unsafe extern "C" fn test_get_eject() -> bool {
        TEST_DISK_EJECTED.with(Cell::get)
    }

    unsafe extern "C" fn test_get_index() -> c_uint {
        TEST_DISK_INDEX.with(Cell::get)
    }

    unsafe extern "C" fn test_set_index(index: c_uint) -> bool {
        TEST_DISK_EVENTS.with(|e| e.borrow_mut().push(format!("index:{index}")));
        if TEST_DISK_FAIL_AT.with(Cell::get) == 2 || !TEST_DISK_EJECTED.with(Cell::get) {
            return false;
        }
        TEST_DISK_INDEX.with(|i| i.set(index));
        true
    }

    unsafe extern "C" fn test_get_num_images() -> c_uint {
        3
    }

    unsafe extern "C" fn test_get_image_label(
        index: c_uint,
        label: *mut c_char,
        len: usize,
    ) -> bool {
        if label.is_null() || len == 0 || index >= 3 {
            return false;
        }
        let text = format!("Disc {}", index + 1);
        let bytes = text.as_bytes();
        let n = bytes.len().min(len - 1);
        ptr::copy_nonoverlapping(bytes.as_ptr(), label as *mut u8, n);
        *(label as *mut u8).add(n) = 0;
        true
    }

    #[test]
    fn disk_control_ext_reads_labels_and_swaps_in_eject_select_close_order() {
        reset_test_disk(0, 0);
        let mut host = host_with(HashMap::new(), false);
        let cb = DiskControlExtCallback {
            set_eject_state: Some(test_set_eject),
            get_eject_state: Some(test_get_eject),
            get_image_index: Some(test_get_index),
            set_image_index: Some(test_set_index),
            get_num_images: Some(test_get_num_images),
            replace_image_index: None,
            add_image_index: None,
            set_initial_image: None,
            get_image_path: None,
            get_image_label: Some(test_get_image_label),
        };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe {
                environment(
                    SET_DISK_CONTROL_EXT_INTERFACE,
                    &cb as *const DiskControlExtCallback as *mut c_void,
                )
            });
        }
        assert_eq!(host_disc_count(&host), 3);
        assert_eq!(host_disc_index(&host), 0);
        assert_eq!(host_disc_label(&host, 1).as_deref(), Some("Disc 2"));
        assert_eq!(host_disc_label(&host, 5), None);

        host_swap_disc(&mut host, 2).expect("disc swap should succeed");
        assert_eq!(host_disc_index(&host), 2);
        assert!(!TEST_DISK_EJECTED.with(Cell::get));
        TEST_DISK_EVENTS.with(|e| {
            assert_eq!(e.borrow().as_slice(), &["eject:true", "index:2", "eject:false"]);
        });

        // Out-of-range index fails without touching the tray.
        reset_test_disk(2, 0);
        assert!(matches!(host_swap_disc(&mut host, 3), Err(CoreError::State(_))));
        TEST_DISK_EVENTS.with(|e| assert!(e.borrow().is_empty()));

        // Selecting failure closes the tray again and returns an error.
        reset_test_disk(0, 2);
        assert!(matches!(host_swap_disc(&mut host, 1), Err(CoreError::State(_))));
        assert!(!TEST_DISK_EJECTED.with(Cell::get));
        TEST_DISK_EVENTS.with(|e| {
            assert_eq!(e.borrow().as_slice(), &["eject:true", "index:1", "eject:false"]);
        });

        // Failing open or close reports CoreError::State.
        reset_test_disk(0, 1);
        assert!(matches!(host_swap_disc(&mut host, 1), Err(CoreError::State(_))));
        reset_test_disk(0, 3);
        assert!(matches!(host_swap_disc(&mut host, 1), Err(CoreError::State(_))));

        // Legacy SET_DISK_CONTROL_INTERFACE and NULL withdrawal work cleanly.
        let legacy = DiskControlCallback {
            set_eject_state: Some(test_set_eject),
            get_eject_state: Some(test_get_eject),
            get_image_index: Some(test_get_index),
            set_image_index: Some(test_set_index),
            get_num_images: Some(test_get_num_images),
            replace_image_index: None,
            add_image_index: None,
        };
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe {
                environment(
                    SET_DISK_CONTROL_INTERFACE,
                    &legacy as *const DiskControlCallback as *mut c_void,
                )
            });
        }
        assert_eq!(host_disc_count(&host), 3);
        assert_eq!(host_disc_label(&host, 0), None);
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe { environment(SET_DISK_CONTROL_EXT_INTERFACE, ptr::null_mut()) });
        }
        assert_eq!(host_disc_count(&host), 0);
        assert!(matches!(host_swap_disc(&mut host, 0), Err(CoreError::Unsupported(_))));
    }

    unsafe extern "C" fn test_system_info_fullpath(out: *mut SystemInfo) {
        (*out).need_fullpath = true;
    }

    unsafe extern "C" fn test_system_info_buffer(out: *mut SystemInfo) {
        (*out).need_fullpath = false;
    }

    #[test]
    fn small_cue_and_m3u_files_honor_need_fullpath_without_loading_raw_bytes() {
        let dir = std::env::temp_dir().join(format!("slot-retro-fullpath-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cue = dir.join("game.cue");
        let m3u = dir.join("game.m3u");
        std::fs::write(&cue, b"FILE \"game.bin\" BINARY\n  TRACK 01 MODE2/2352\n").unwrap();
        std::fs::write(&m3u, b"disc1.chd\ndisc2.chd\n").unwrap();

        assert!(read_rom_for_load(&cue, Some(test_system_info_fullpath)).unwrap().is_empty());
        assert!(read_rom_for_load(&m3u, Some(test_system_info_fullpath)).unwrap().is_empty());
        assert!(!read_rom_for_load(&cue, Some(test_system_info_buffer)).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ps1_home_map_copies_full_two_megabytes_of_ram() {
        let map = home_map(12).expect("PS1 console 12 must be mapped");
        assert_eq!(map.ram, 0x200000);
        assert_eq!(map.mirror_to, 0x200000);
        assert_eq!(map.save_at, 0x200000);
        assert_eq!(map.save_max, 0);
        assert_eq!(map.bus, 0);
        assert!(!map.host_words);

        let mut psx_ram = vec![0x5Au8; 0x200000];
        psx_ram[0] = 0x11;
        psx_ram[0x1FFFFF] = 0xEE;
        let mut ram = vec![0u8; 0x200000];
        let mut coverage = vec![0u8; 0x200000];
        let filled = copy_home_map(
            &map,
            &[],
            psx_ram.as_ptr(),
            psx_ram.len(),
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled, 0x200000);
        assert_eq!(ram[0], 0x11);
        assert_eq!(ram[0x1FFFFF], 0xEE);
        assert_eq!(coverage[0], 1);
        assert_eq!(coverage[0x1FFFFF], 1);

        // Descriptor fallback also covers all 2 MiB when MEMORY_SYSTEM_RAM is absent.
        let desc = test_ra_descriptor(&mut psx_ram, 0, 0, 0x200000);
        ram.fill(0);
        coverage.fill(0);
        let filled_desc = copy_home_map(
            &map,
            &[desc],
            ptr::null(),
            0,
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled_desc, 0x200000);
        assert_eq!(ram[0x1FFFFF], 0xEE);

        // Undersized snapshot buffers safely refuse rather than truncating.
        let mut small_ram = vec![0u8; 0x40000];
        let mut small_cov = vec![0u8; 0x40000];
        assert_eq!(
            copy_home_map(
                &map,
                &[],
                psx_ram.as_ptr(),
                psx_ram.len(),
                ptr::null(),
                0,
                &mut small_ram,
                &mut small_cov,
            ),
            0
        );
    }

    #[test]
    fn ps1_fast_path_reuses_recycled_coverage_and_clears_partial_or_missing_ram() {
        let map = home_map(12).expect("PS1 console 12 must be mapped");
        let mut psx_ram = vec![0x33u8; 0x200000];
        psx_ram[0] = 0xAA;
        psx_ram[0x1FFFFF] = 0xBB;
        let mut ram = vec![0u8; 0x200000];
        let mut coverage = vec![0u8; 0x200000];

        // Frame 1 (fresh buffer): fills entire coverage with 1.
        let filled = copy_home_map(
            &map,
            &[],
            psx_ram.as_ptr(),
            psx_ram.len(),
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled, 0x200000);
        assert_eq!(coverage[0], 1);
        assert_eq!(coverage[0x100000], 1);
        assert_eq!(coverage[0x1FFFFF], 1);

        // Frame 2 (recycled all-1 buffer): updates RAM and keeps coverage intact without clearing.
        psx_ram[0] = 0xCC;
        psx_ram[0x1FFFFF] = 0xDD;
        // Sentinel inside the middle verifies the fast-path skipped rewriting coverage[..limit].
        coverage[0x100000] = 7;
        let filled_recycled = copy_home_map(
            &map,
            &[],
            psx_ram.as_ptr(),
            psx_ram.len(),
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled_recycled, 0x200000);
        assert_eq!(ram[0], 0xCC);
        assert_eq!(ram[0x1FFFFF], 0xDD);
        assert_eq!(coverage[0x100000], 7);

        // Partial size < limit on a recycled buffer must clear coverage[size..limit] to 0.
        let partial = 0x80000;
        let filled_partial = copy_home_map(
            &map,
            &[],
            psx_ram.as_ptr(),
            partial,
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled_partial, partial);
        assert_eq!(coverage[0], 1);
        assert_eq!(coverage[partial - 1], 1);
        assert_eq!(coverage[partial], 0);
        assert_eq!(coverage[0x1FFFFF], 0);

        // Returning to full 2 MiB after a partial frame restores all coverage bytes to 1.
        let filled_again = copy_home_map(
            &map,
            &[],
            psx_ram.as_ptr(),
            psx_ram.len(),
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled_again, 0x200000);
        assert_eq!(coverage[0], 1);
        assert_eq!(coverage[partial], 1);
        assert_eq!(coverage[0x1FFFFF], 1);

        // Missing RAM on a recycled buffer zeroes stale coverage.
        assert_eq!(
            copy_home_map(
                &map,
                &[],
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut ram,
                &mut coverage,
            ),
            0
        );
        assert_eq!(coverage[0], 0);
        assert_eq!(coverage[0x1FFFFF], 0);

        // Flat-RAM mode (PSX console 12): empty coverage still copies 2 MiB and reports valid.
        let mut empty_cov = Vec::new();
        let filled_flat = copy_home_map(
            &map,
            &[],
            psx_ram.as_ptr(),
            psx_ram.len(),
            ptr::null(),
            0,
            &mut ram,
            &mut empty_cov,
        );
        assert_eq!(filled_flat, 0x200000);
        assert_eq!(home_map_valid_len(filled_flat, &empty_cov), 0x200000);
        assert_eq!(home_map_valid_len(0, &empty_cov), 0);
    }

    #[test]
    fn pcsx_rearmed_memory_map_and_rgb565_format_match_console_12() {
        let mut host = host_with(HashMap::new(), true);
        let mut psx_ram = vec![0x44u8; 0x200000];
        psx_ram[0] = 0x12;
        psx_ram[0x1FFFFF] = 0x34;
        // PCSX ReARMed's exact descriptor in frontend/libretro.c:set_retro_memmap().
        let mut desc = test_ra_descriptor(&mut psx_ram, 0, 0, 0x200000);
        desc.select = 0x5fe00000;
        let mem_map = MemoryMap {
            descriptors: &desc,
            num_descriptors: 1,
        };
        let mut fmt = PIXEL_FORMAT_RGB565;
        {
            let _active = Active::bind(&mut host);
            assert!(unsafe {
                environment(SET_MEMORY_MAPS, (&mem_map as *const MemoryMap).cast_mut().cast())
            });
            assert!(unsafe {
                environment(SET_PIXEL_FORMAT, (&mut fmt as *mut c_uint).cast())
            });
        }
        assert!(matches!(host.format, PixelFormat::Rgb565));
        let map = home_map(12).expect("PS1 console 12 must be mapped");
        let mut ram = vec![0u8; 0x200000];
        let mut coverage = vec![0u8; 0x200000];
        let filled = copy_home_map(
            &map,
            &host.memory,
            ptr::null(),
            0,
            ptr::null(),
            0,
            &mut ram,
            &mut coverage,
        );
        assert_eq!(filled, 0x200000);
        assert_eq!(ram[0], 0x12);
        assert_eq!(ram[0x1FFFFF], 0x34);
        assert_eq!(coverage[0], 1);
        assert_eq!(coverage[0x1FFFFF], 1);
    }

    #[test]
    fn analog_input_state_serves_dualshock_subclasses_sticks_and_buttons() {
        let mut host = host_with(HashMap::new(), false);
        host.inputs = [ButtonMask::B | ButtonMask::L2 | ButtonMask::R2, 0];
        host.sticks = [[-16_384, 32_767, 12_345, -20_000], [100, -200, 300, -400]];
        let _active = Active::bind(&mut host);

        for device in [DEVICE_ANALOG, DEVICE_PSX_DUALSHOCK, DEVICE_PCSX_REARMED_DUALSHOCK] {
            assert_eq!(unsafe { input_state(0, device, 0, 0) }, -16_384);
            assert_eq!(unsafe { input_state(0, device, 0, 1) }, 32_767);
            assert_eq!(unsafe { input_state(0, device, 1, 0) }, 12_345);
            assert_eq!(unsafe { input_state(0, device, 1, 1) }, -20_000);
            assert_eq!(unsafe { input_state(0, device, 0, 2) }, 0);
            assert_eq!(unsafe { input_state(0, device, 3, 0) }, 0);
            // Analog button readings for held digital bits.
            assert_eq!(unsafe { input_state(0, device, DEVICE_INDEX_ANALOG_BUTTON, 0) }, i16::MAX);
            assert_eq!(unsafe { input_state(0, device, DEVICE_INDEX_ANALOG_BUTTON, 12) }, i16::MAX);
            assert_eq!(unsafe { input_state(0, device, DEVICE_INDEX_ANALOG_BUTTON, 13) }, i16::MAX);
            assert_eq!(unsafe { input_state(0, device, DEVICE_INDEX_ANALOG_BUTTON, 8) }, 0);
        }
        // Port 1 and out-of-range port.
        assert_eq!(unsafe { input_state(1, DEVICE_ANALOG, 0, 0) }, 100);
        assert_eq!(unsafe { input_state(1, DEVICE_ANALOG, 1, 1) }, -400);
        assert_eq!(unsafe { input_state(2, DEVICE_ANALOG, 0, 0) }, 0);
        // Subclassed joypad still reads digital bits.
        assert_eq!(unsafe { input_state(0, DEVICE_JOYPAD | (1 << 8), 0, 0) }, 1);
    }

}
