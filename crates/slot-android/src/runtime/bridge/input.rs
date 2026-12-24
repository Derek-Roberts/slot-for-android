//! Controls: keys, controllers, touch, sensors and rumble.
use super::*;

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeKey(
    _env: *mut c_void,
    _activity: *mut c_void,
    key: i32,
    pressed: u8,
) {
    INPUT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push_back(Input::Key(key, pressed != 0));
}

/// A Retroid's centre key pressed twice (Android's Home) during a game.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRetroidHome(
    _env: *mut c_void,
    _activity: *mut c_void,
) {
    INPUT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push_back(Input::RetroidHome);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeResetInput(
    _env: *mut c_void,
    _activity: *mut c_void,
) {
    let mut input = INPUT.lock().unwrap_or_else(|poison| poison.into_inner());
    input.clear();
    input.push_back(Input::Reset);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativePollRumbleStrength(
    _env: *mut c_void, _this: *mut c_void,
) -> jint {
    if !GAME_UNPAUSED.load(Ordering::Acquire) {
        clear_rumble();
        return 0;
    }
    // Low 16 bits: current motor. High 16: strongest transient since poll.
    let peak = RUMBLE_PEAK.swap(0, Ordering::AcqRel);
    let current = RUMBLE_STRENGTH.load(Ordering::Acquire);
    (peak << 16) | current
}

/// Device sensors as a mask: 1 accelerometer, 2 gyroscope, 4 light.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSensorsAvailable(
    _env: *mut c_void, _this: *mut c_void, mask: jint,
) {
    slot_retro::sensors::set_available(mask as u8);
}

/// Sensors the running game switched on, in the same mask.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSensorsWanted(
    _env: *mut c_void, _this: *mut c_void,
) -> jint {
    jint::from(slot_retro::sensors::wanted())
}

/// One Android SensorEvent, raw: m/s², rad/s or lux in `x`, with its
/// monotonic measurement timestamp (nanoseconds since boot).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSensorEvent(
    _env: *mut c_void, _this: *mut c_void, sensor: jint, x: f32, y: f32, z: f32,
    timestamp_ns: jni::sys::jlong,
) {
    use slot_retro::sensors;
    match sensor as u8 {
        sensors::ACCELEROMETER => sensors::push_accelerometer(x, y, z, timestamp_ns.max(0) as u64),
        sensors::GYROSCOPE => sensors::push_gyroscope(x, y, z),
        sensors::ILLUMINANCE => sensors::push_illuminance(x),
        _ => {}
    }
}

pub(super) fn push(input: Input) {
    INPUT.lock().unwrap_or_else(|e| e.into_inner()).push_back(input);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSlotButtonReleased(
    _env: *mut c_void, _this: *mut c_void, held: jboolean,
) { push(Input::SlotButtonReleased { held: held != 0 }); }

/// A key of an Android input device (a controller). Settings > Controls
/// decides which port it plays on and which slot. button it is. `stick`: a
/// D-pad direction Android made from the left stick.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativePadKey(
    _env: *mut c_void, _activity: *mut c_void,
    device: i32, key: i32, pressed: u8, stick: u8,
) {
    INPUT.lock().unwrap_or_else(|poison| poison.into_inner())
        .push_back(Input::PadKey { device, code: key, pressed: pressed != 0, stick: stick != 0 });
}

/// Normalized analog stick axes for an Android input device (`-1.0..=1.0`,
/// left and up negative). Coalesces pending samples for the same device so
/// high-rate motion events never bloat the input queue.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativePadSticks(
    _env: *mut c_void, _activity: *mut c_void,
    device: i32, lx: f32, ly: f32, rx: f32, ry: f32,
) {
    let mut input = INPUT.lock().unwrap_or_else(|poison| poison.into_inner());
    let sample = Input::PadSticks { device, lx, ly, rx, ry };
    if let Some(existing) = input.iter_mut().rev()
        .find(|e| matches!(e, Input::PadSticks { device: d, .. } if *d == device))
    {
        *existing = sample;
    } else {
        input.push_back(sample);
    }
}

/// A controller key as slot.'s menus read it (Settings > Controls), for
/// Android's own pages: Apps, slot.'s dialogs, the RetroAchievements account.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_SlotKeys_nativeMenuKey(
    _env: *mut c_void, _class: *mut c_void, device: i32, key: i32,
) -> i32 {
    super::controls_ui::menu_key(device, key)
}

/// Every controller connected now, as JSON: [{"id","name","fp"}].
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeControllers(
    mut env: JNIEnv<'_>, _this: JObject<'_>, json: JString<'_>,
) {
    if let Ok(value) = env.get_string(&json) {
        let devices = crate::controls::devices(&value.to_string_lossy());
        INPUT.lock().unwrap_or_else(|e| e.into_inner()).push_back(Input::Controllers(devices));
    }
}

/// A finger on the screen (runtime/touch.rs): `action` 0 down, 1 move,
/// 2 up, 3 cancel; `x` and `y` from 0 to 1 across the view; Android's event
/// time in milliseconds.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeTouch(
    _env: *mut c_void, _this: *mut c_void, action: i32, x: f32, y: f32, ms: i64,
) {
    if !(0..=3).contains(&action) || !x.is_finite() || !y.is_finite() { return; }
    push(Input::Touch(action as u8, x.clamp(0.0, 1.0), y.clamp(0.0, 1.0), ms));
}

/// Whether the handheld has a touchscreen (beta41).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSetHasTouchscreen(
    _env: *mut c_void, _this: *mut c_void, has: u8,
) {
    HAS_TOUCHSCREEN.store(has != 0, Ordering::Release);
}

/// Two fingers on the carousel (beta17): 1 held still, 2 swiped down, 3 up.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeTwoFingers(
    _env: *mut c_void, _this: *mut c_void, gesture: i32,
) {
    TWO_FINGERS.store(gesture.clamp(0, 5) as u8, Ordering::Release);
}
