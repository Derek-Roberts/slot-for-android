use std::ffi::{c_char, c_int, c_uint, c_void};

use libloading::Library;

use crate::core::CoreError;

pub const API_VERSION: c_uint = 1;

/// The picture turned by 90° steps counter-clockwise (Beetle Lynx).
pub const SET_ROTATION: c_uint = 1;

pub const GET_CAN_DUPE: c_uint = 3;
/// The game ended itself (a Quit or Shutdown in its own menu).
pub const SHUTDOWN: c_uint = 7;
pub const GET_SYSTEM_DIRECTORY: c_uint = 9;
pub const SET_PIXEL_FORMAT: c_uint = 10;
pub const SET_INPUT_DESCRIPTORS: c_uint = 11;
pub const SET_DISK_CONTROL_INTERFACE: c_uint = 13;
pub const GET_VARIABLE: c_uint = 15;
pub const SET_VARIABLES: c_uint = 16;
pub const GET_VARIABLE_UPDATE: c_uint = 17;
pub const GET_RUMBLE_INTERFACE: c_uint = 23;
pub const GET_SENSOR_INTERFACE: c_uint = 25 | 0x10000;
pub const GET_LOG_INTERFACE: c_uint = 27;
pub const GET_CORE_ASSETS_DIRECTORY: c_uint = 30;
pub const GET_SAVE_DIRECTORY: c_uint = 31;
pub const SET_SYSTEM_AV_INFO: c_uint = 32;
pub const SET_CONTROLLER_INFO: c_uint = 35;
pub const SET_GEOMETRY: c_uint = 37;
pub const GET_LANGUAGE: c_uint = 39;
pub const GET_INPUT_BITMASKS: c_uint = 51 | 0x10000;
pub const GET_CORE_OPTIONS_VERSION: c_uint = 52;
pub const SET_CORE_OPTIONS: c_uint = 53;
pub const SET_CORE_OPTIONS_INTL: c_uint = 54;
pub const GET_DISK_CONTROL_INTERFACE_VERSION: c_uint = 57;
pub const SET_DISK_CONTROL_EXT_INTERFACE: c_uint = 58;
pub const SET_CORE_OPTIONS_V2: c_uint = 67;
pub const SET_CORE_OPTIONS_V2_INTL: c_uint = 68;
// Libretro memory descriptors are borrowed pointers owned by the native core.
pub const SET_MEMORY_MAPS: c_uint = 36 | 0x10000;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryDescriptor {
    pub flags: u64,
    pub ptr: *mut c_void,
    pub offset: usize,
    pub start: usize,
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub addrspace: *const c_char,
}

// The only reader is the emulation thread between libretro calls.
// Never persist memory pointers across unload or share across threads.
unsafe impl Send for MemoryDescriptor {}

#[repr(C)]
pub struct MemoryMap {
    pub descriptors: *const MemoryDescriptor,
    pub num_descriptors: c_uint,
}
pub const SET_AUDIO_BUFFER_STATUS_CALLBACK: c_uint = 62;
pub const GET_FASTFORWARDING: c_uint = 49 | 0x10000;
pub const GET_THROTTLE_STATE: c_uint = 71 | 0x10000;
pub const THROTTLE_NONE: c_uint = 0;
pub const THROTTLE_FAST_FORWARD: c_uint = 2;
pub const THROTTLE_REWINDING: c_uint = 4;
/// retro_throttle_state.
#[repr(C)]
pub struct ThrottleState {
    pub mode: c_uint,
    pub rate: f32,
}
/// PokeDaisy's own commands (its linux/pd_env.h): its field HUD at its own
/// pixels, for a frontend that draws it over the picture.
pub const PD_ENV_SET_HUD: c_uint = 0x20003;
/// PokeDaisy 1.7.0 asks once at load whether the frontend draws the HUD:
/// a PdHudMessage with this as `active`, which a host that does sets to 1.
pub const PD_ENV_PROBE: c_int = -1;
#[repr(C)]
pub struct PdHudMessage {
    pub pixels: *const u32,
    pub src_w: c_int,
    pub src_h: c_int,
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
    pub pct: c_int,
    pub active: c_int,
}
/// slot.'s own commands to PokeDaisy (cores/pokedaisy/02-slot-host.patch).
pub const SLOT_ENV_VIEW: c_uint = 0x20100;
pub const SLOT_ENV_MENU: c_uint = 0x20101;
pub const SLOT_ENV_HOLD: c_uint = 0x20102;
pub const SET_NETPACKET_INTERFACE: c_uint = 78;

#[repr(C)]
pub struct SensorInterface {
    pub set_sensor_state: unsafe extern "C" fn(c_uint, c_uint, c_uint) -> bool,
    pub get_sensor_input: unsafe extern "C" fn(c_uint, c_uint) -> f32,
}

pub const RUMBLE_STRONG: c_uint = 0;
pub const RUMBLE_WEAK: c_uint = 1;

pub const PIXEL_FORMAT_0RGB1555: c_uint = 0;
pub const PIXEL_FORMAT_XRGB8888: c_uint = 1;
pub const PIXEL_FORMAT_RGB565: c_uint = 2;
pub const DEVICE_JOYPAD: c_uint = 1;
pub const DEVICE_ANALOG: c_uint = 5;
pub const DEVICE_INDEX_ANALOG_BUTTON: c_uint = 2;
/// RETRO_DEVICE_SUBCLASS(RETRO_DEVICE_ANALOG, 0) = (1 << 8) | 5 = 261:
/// SwanStation's Analog Controller (DualShock). Note: (2 << 8) | 5 = 517 is
/// SwanStation's SCPH-1110 Analog Joystick, which breaks digital-only games
/// and swaps shoulder/face buttons.
pub const DEVICE_PSX_DUALSHOCK: c_uint = (1 << 8) | DEVICE_ANALOG;
/// RETRO_DEVICE_SUBCLASS(RETRO_DEVICE_ANALOG, 1) = (2 << 8) | 5 = 517:
/// PCSX ReARMed's `RETRO_DEVICE_PSE_DUALSHOCK` (`PSE_PAD_TYPE_ANALOGPAD`).
/// Unlike SwanStation, subclass 0 (261) in PCSX ReARMed is SCPH-1110 Analog
/// Joystick (`PSE_PAD_TYPE_ANALOGJOY`) while subclass 1 (517) is DualShock
/// (which starts in digital mode 0x41 for digital-only games and enables
/// analog + dual-motor rumble when a DualShock game sends config cmd 0x43).
pub const DEVICE_PCSX_REARMED_DUALSHOCK: c_uint = (2 << 8) | DEVICE_ANALOG;
/// A touchscreen: X and Y from -0x7fff to 0x7fff over the picture, PRESSED.
pub const DEVICE_POINTER: c_uint = 6;
pub const POINTER_X: c_uint = 0;
pub const POINTER_Y: c_uint = 1;
pub const POINTER_PRESSED: c_uint = 2;
pub const MEMORY_SAVE_RAM: c_uint = 0;
pub const MEMORY_RTC: c_uint = 1;
pub const MEMORY_SYSTEM_RAM: c_uint = 2;
pub const JOYPAD_MASK: c_uint = 256;

pub const NETPACKET_UNRELIABLE: i32 = 0;
pub const NETPACKET_RELIABLE: i32 = 1 << 0;
pub const NETPACKET_UNSEQUENCED: i32 = 1 << 1;
pub const NETPACKET_FLUSH_HINT: i32 = 1 << 2;
pub const NETPACKET_BROADCAST: u16 = 0xFFFF;

/// retro_system_info: only need_fullpath is read (a core that loads the
/// file itself, such as FinalBurn Neo with a whole Neo Geo set).
#[repr(C)]
pub struct SystemInfo {
    pub library_name: *const c_char,
    pub library_version: *const c_char,
    pub valid_extensions: *const c_char,
    pub need_fullpath: bool,
    pub block_extract: bool,
}

#[repr(C)]
pub struct GameInfo {
    pub path: *const c_char,
    pub data: *const c_void,
    pub size: usize,
    pub meta: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub struct GameGeometry {
    pub base_width: c_uint,
    pub base_height: c_uint,
    pub max_width: c_uint,
    pub max_height: c_uint,
    pub aspect_ratio: f32,
}

#[repr(C)]
#[derive(Default)]
pub struct SystemTiming {
    pub fps: f64,
    pub sample_rate: f64,
}

#[repr(C)]
#[derive(Default)]
pub struct SystemAvInfo {
    pub geometry: GameGeometry,
    pub timing: SystemTiming,
}

#[repr(C)]
pub struct Variable {
    pub key: *const c_char,
    pub value: *const c_char,
}

pub const NUM_CORE_OPTION_VALUES_MAX: usize = 128;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionValue {
    pub value: *const c_char,
    pub label: *const c_char,
}

#[repr(C)]
pub struct CoreOptionDefinition {
    pub key: *const c_char,
    pub desc: *const c_char,
    pub info: *const c_char,
    pub values: [CoreOptionValue; NUM_CORE_OPTION_VALUES_MAX],
    pub default_value: *const c_char,
}

#[repr(C)]
pub struct CoreOptionsIntl {
    pub us: *mut CoreOptionDefinition,
    pub local: *mut CoreOptionDefinition,
}

#[repr(C)]
pub struct CoreOptionV2Category {
    pub key: *const c_char,
    pub desc: *const c_char,
    pub info: *const c_char,
}

#[repr(C)]
pub struct CoreOptionV2Definition {
    pub key: *const c_char,
    pub desc: *const c_char,
    pub desc_categorized: *const c_char,
    pub info: *const c_char,
    pub info_categorized: *const c_char,
    pub category_key: *const c_char,
    pub values: [CoreOptionValue; NUM_CORE_OPTION_VALUES_MAX],
    pub default_value: *const c_char,
}

#[repr(C)]
pub struct CoreOptionsV2 {
    pub categories: *mut CoreOptionV2Category,
    pub definitions: *mut CoreOptionV2Definition,
}

#[repr(C)]
pub struct CoreOptionsV2Intl {
    pub us: *mut CoreOptionsV2,
    pub local: *mut CoreOptionsV2,
}

pub type SetEjectStateFn = unsafe extern "C" fn(bool) -> bool;
pub type GetEjectStateFn = unsafe extern "C" fn() -> bool;
pub type GetImageIndexFn = unsafe extern "C" fn() -> c_uint;
pub type SetImageIndexFn = unsafe extern "C" fn(c_uint) -> bool;
pub type GetNumImagesFn = unsafe extern "C" fn() -> c_uint;
pub type ReplaceImageIndexFn = unsafe extern "C" fn(c_uint, *const GameInfo) -> bool;
pub type AddImageIndexFn = unsafe extern "C" fn() -> bool;
pub type SetInitialImageFn = unsafe extern "C" fn(c_uint, *const c_char) -> bool;
pub type GetImagePathFn = unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool;
pub type GetImageLabelFn = unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DiskControlCallback {
    pub set_eject_state: Option<SetEjectStateFn>,
    pub get_eject_state: Option<GetEjectStateFn>,
    pub get_image_index: Option<GetImageIndexFn>,
    pub set_image_index: Option<SetImageIndexFn>,
    pub get_num_images: Option<GetNumImagesFn>,
    pub replace_image_index: Option<ReplaceImageIndexFn>,
    pub add_image_index: Option<AddImageIndexFn>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DiskControlExtCallback {
    pub set_eject_state: Option<SetEjectStateFn>,
    pub get_eject_state: Option<GetEjectStateFn>,
    pub get_image_index: Option<GetImageIndexFn>,
    pub set_image_index: Option<SetImageIndexFn>,
    pub get_num_images: Option<GetNumImagesFn>,
    pub replace_image_index: Option<ReplaceImageIndexFn>,
    pub add_image_index: Option<AddImageIndexFn>,
    pub set_initial_image: Option<SetInitialImageFn>,
    pub get_image_path: Option<GetImagePathFn>,
    pub get_image_label: Option<GetImageLabelFn>,
}

impl DiskControlExtCallback {
    pub fn from_legacy(cb: DiskControlCallback) -> Self {
        Self {
            set_eject_state: cb.set_eject_state,
            get_eject_state: cb.get_eject_state,
            get_image_index: cb.get_image_index,
            set_image_index: cb.set_image_index,
            get_num_images: cb.get_num_images,
            replace_image_index: cb.replace_image_index,
            add_image_index: cb.add_image_index,
            set_initial_image: None,
            get_image_path: None,
            get_image_label: None,
        }
    }
}

#[repr(C)]
pub struct LogCallback {
    pub log: *const c_void,
}

pub type SetRumbleStateFn = unsafe extern "C" fn(c_uint, c_uint, u16) -> bool;

#[repr(C)]
pub struct RumbleInterface {
    pub set_rumble_state: SetRumbleStateFn,
}

pub type AudioBufferStatusFn =
    unsafe extern "C" fn(active: bool, occupancy: c_uint, underrun_likely: bool);

#[repr(C)]
pub struct AudioBufferStatusCallback {
    pub callback: Option<AudioBufferStatusFn>,
}

pub type NetpacketSend =
    unsafe extern "C" fn(flags: c_int, buf: *const c_void, len: usize, client_id: u16);
pub type NetpacketPollReceive = unsafe extern "C" fn();

pub type NetpacketStart =
    unsafe extern "C" fn(client_id: u16, send: NetpacketSend, poll_receive: NetpacketPollReceive);
pub type NetpacketReceive = unsafe extern "C" fn(buf: *const c_void, len: usize, client_id: u16);
pub type NetpacketStop = unsafe extern "C" fn();
pub type NetpacketPoll = unsafe extern "C" fn();
pub type NetpacketConnected = unsafe extern "C" fn(client_id: u16) -> bool;
pub type NetpacketDisconnected = unsafe extern "C" fn(client_id: u16);

#[repr(C)]
pub struct NetpacketCallback {
    pub start: Option<NetpacketStart>,
    pub receive: Option<NetpacketReceive>,
    pub stop: Option<NetpacketStop>,
    pub poll: Option<NetpacketPoll>,
    pub connected: Option<NetpacketConnected>,
    pub disconnected: Option<NetpacketDisconnected>,
    pub protocol_version: *const c_char,
}

// SAFETY: besides function pointers, `protocol_version` points at a string literal in the
unsafe impl Send for NetpacketCallback {}

pub type EnvironmentFn = unsafe extern "C" fn(c_uint, *mut c_void) -> bool;
pub type VideoRefreshFn = unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize);
pub type AudioSampleFn = unsafe extern "C" fn(i16, i16);
pub type AudioBatchFn = unsafe extern "C" fn(*const i16, usize) -> usize;
pub type InputPollFn = unsafe extern "C" fn();
pub type InputStateFn = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

pub struct Api {
    pub init: unsafe extern "C" fn(),
    pub deinit: unsafe extern "C" fn(),
    pub api_version: unsafe extern "C" fn() -> c_uint,
    pub get_system_av_info: unsafe extern "C" fn(*mut SystemAvInfo),
    pub set_environment: unsafe extern "C" fn(EnvironmentFn),
    pub set_video_refresh: unsafe extern "C" fn(VideoRefreshFn),
    pub set_audio_sample: unsafe extern "C" fn(AudioSampleFn),
    pub set_audio_sample_batch: unsafe extern "C" fn(AudioBatchFn),
    pub set_input_poll: unsafe extern "C" fn(InputPollFn),
    pub set_input_state: unsafe extern "C" fn(InputStateFn),
    pub set_controller_port_device: unsafe extern "C" fn(c_uint, c_uint),
    pub load_game: unsafe extern "C" fn(*const GameInfo) -> bool,
    pub unload_game: unsafe extern "C" fn(),
    pub run: unsafe extern "C" fn(),
    pub serialize_size: unsafe extern "C" fn() -> usize,
    pub serialize: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    pub unserialize: unsafe extern "C" fn(*const c_void, usize) -> bool,
    pub get_memory_data: unsafe extern "C" fn(c_uint) -> *mut c_void,
    pub get_memory_size: unsafe extern "C" fn(c_uint) -> usize,
    /// Cheats, as RetroArch hands them over. Every libretro core exports
    /// both; missing ones only turn cheats off.
    pub cheat_reset: Option<unsafe extern "C" fn()>,
    pub cheat_set: Option<unsafe extern "C" fn(c_uint, bool, *const c_char)>,
    pub get_system_info: Option<unsafe extern "C" fn(*mut SystemInfo)>,
}

impl Api {
    pub unsafe fn load(lib: &Library) -> Result<Self, CoreError> {
        macro_rules! get {
            ($name:literal) => {
                *lib.get(concat!($name, "\0").as_bytes())
                    .map_err(|e| CoreError::Load(format!("{}: {e}", $name)))?
            };
        }
        Ok(Api {
            init: get!("retro_init"),
            deinit: get!("retro_deinit"),
            api_version: get!("retro_api_version"),
            get_system_av_info: get!("retro_get_system_av_info"),
            set_environment: get!("retro_set_environment"),
            set_video_refresh: get!("retro_set_video_refresh"),
            set_audio_sample: get!("retro_set_audio_sample"),
            set_audio_sample_batch: get!("retro_set_audio_sample_batch"),
            set_input_poll: get!("retro_set_input_poll"),
            set_input_state: get!("retro_set_input_state"),
            set_controller_port_device: get!("retro_set_controller_port_device"),
            load_game: get!("retro_load_game"),
            unload_game: get!("retro_unload_game"),
            run: get!("retro_run"),
            serialize_size: get!("retro_serialize_size"),
            serialize: get!("retro_serialize"),
            unserialize: get!("retro_unserialize"),
            get_memory_data: get!("retro_get_memory_data"),
            get_memory_size: get!("retro_get_memory_size"),
            cheat_reset: lib.get(b"retro_cheat_reset\0").ok().map(|f| *f),
            cheat_set: lib.get(b"retro_cheat_set\0").ok().map(|f| *f),
            get_system_info: lib.get(b"retro_get_system_info\0").ok().map(|f| *f),
        })
    }
}
