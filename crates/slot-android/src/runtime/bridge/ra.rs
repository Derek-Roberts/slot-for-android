//! RetroAchievements: the account, its notices and pop-ups.
use super::*;

/// Called on the GL thread through GLSurfaceView.queueEvent before changing
/// account. The evaluator must drain its final queued frames, atomically store
/// all earned awards and confirm none remain only in RAM.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaFlushReady(
    _env: *mut c_void, _activity: *mut c_void,
) -> jboolean {
    ENGINE.with(|holder| {
        let engine = holder.borrow();
        let Some(engine) = engine.as_ref() else { return 1 };
        if engine.game.is_some() || engine.pending_game.is_some() { return 0; }
        match engine.ra_service.as_ref() {
            Some(service) if service.flush_ready() && !service.has_unsaved_awards() => 1,
            Some(_) => 0,
            None => 1,
        }
    })
}

/// Called only through GLSurfaceView.queueEvent AFTER the local flush barrier.
/// The service cannot be dropped until BOTH its evaluator and HTTP worker
/// acknowledge shutdown. Pending/badge/cache files remain untouched.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaStopReady(
    _env: *mut c_void, _activity: *mut c_void,
) -> jboolean {
    ENGINE.with(|holder| {
        let mut guard = holder.borrow_mut();
        let Some(engine) = guard.as_mut() else { return 1 };
        if engine.game.is_some() || engine.pending_game.is_some() { return 0 }
        engine.ra_signing_out = true;
        let ready = engine.ra_service.as_ref()
            .is_none_or(slot_achievements::Service::shutdown_ready);
        if ready {
            engine.ra_service.take();
            1
        } else { 0 }
    })
}

/// Account login or app startup: begin RA cache preparation and pending-award
/// retries even when no GBA cartridge has been inserted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaAccountConfigured(
    _env: *mut c_void, _activity: *mut c_void,
) {
    INPUT.lock().unwrap_or_else(|e| e.into_inner())
        .push_back(Input::RaAccountConfigured);
}

/// Full uncompressed GBA/GB/GBC ROM MD5 comes from Android SAF off the GL thread.
/// No ROM bytes or credentials are passed via this JNI boundary.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaPrefetchHash(
    mut env: JNIEnv<'_>, _this: JObject<'_>, hash: JString<'_>, console: jint,
) {
    if !slot_achievements::supported_console(console as u32) { return; }
    let Ok(hash) = env.get_string(&hash) else { return };
    let hash = hash.to_string_lossy().into_owned();
    if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    let mut input = INPUT.lock().unwrap_or_else(|e| e.into_inner());
    // Bound the GL input queue if Android is indexing thousands of files.
    if input.len() < 128 { input.push_back(Input::RaPrefetchHash(hash, console as u32)); }
}

/// PlayStation 1 RetroAchievements disc hash (rc_hash_psx) computed off the GL
/// thread from a staged disc path or a seekable /proc/self/fd/<fd>.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeHashPsxFile(
    mut env: JNIEnv<'_>, _this: JObject<'_>, path: JString<'_>,
) -> jstring {
    let Ok(path) = env.get_string(&path) else { return std::ptr::null_mut() };
    let path = path.to_string_lossy();
    match slot_achievements::hash_psx_file(std::path::Path::new(path.as_ref())) {
        Ok(hash) => jstring_of(&mut env, &hash),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Wake the RA HTTP worker on Android network reconnection. Do not perform
/// any HTTP, hashing or blocking operation on this callback thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaNetworkAvailable(
    _env: *mut c_void, _activity: *mut c_void,
) {
    INPUT.lock().unwrap_or_else(|e| e.into_inner())
        .push_back(Input::RaNetworkAvailable);
}

// The Activity reads RA messages on its own main thread; it must not
// access the GL-thread-only ENGINE RefCell from Kotlin.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativePollRaNotice(
    env: JNIEnv<'_>, _this: JObject<'_>,
) -> jstring {
    let notice = RA_NOTICES.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
    notice.and_then(|s| env.new_string(s).ok())
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativePollRaIndicators(
    env: JNIEnv<'_>, _this: JObject<'_>,
) -> jstring {
    let state = RA_INDICATORS.lock().unwrap_or_else(|e| e.into_inner()).take();
    state.and_then(|s| env.new_string(s).ok())
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaSurfaceVisible(
    _env: *mut c_void, _this: *mut c_void,
) -> jboolean { RA_SURFACE_VISIBLE.load(Ordering::Acquire) as jboolean }

#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaStatus(
    env: JNIEnv<'_>, _this: JObject<'_>,
) -> jstring {
    let state = RA_STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    state.and_then(|s| env.new_string(s).ok())
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// A RetroAchievements popup to draw (beta16): Android's notice as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaPopup(
    mut env: JNIEnv<'_>, _this: JObject<'_>, raw: JString<'_>,
) {
    let Ok(raw) = env.get_string(&raw).map(|s| s.to_string_lossy().into_owned()) else { return };
    if raw.len() > 8 * 1024 { return; }
    if let Ok(notice) = serde_json::from_str::<super::ra_popup::Notice>(&raw) {
        super::ra_popup::RA_POPUP_IN.lock().unwrap_or_else(|e| e.into_inner())
            .push_back(super::ra_popup::PopupMsg::Show(notice));
    }
}

/// An unlock RetroAchievements has confirmed: its mark turns to synced.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaPopupAck(
    _env: *mut c_void, _this: *mut c_void, id: i64,
) {
    super::ra_popup::RA_POPUP_IN.lock().unwrap_or_else(|e| e.into_inner())
        .push_back(super::ra_popup::PopupMsg::Ack(id));
}

/// Menu > RetroAchievements' Progress and Challenges switches (beta16).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSetRaIndicatorPrefs(
    _env: *mut c_void, _this: *mut c_void, progress: u8, challenges: u8,
) {
    super::ra_popup::RA_SHOW_PROGRESS.store(progress != 0, Ordering::Release);
    super::ra_popup::RA_SHOW_CHALLENGES.store(challenges != 0, Ordering::Release);
}

/// The game is gone: its start notice leaves, unlocks stay.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeRaPopupDismissLaunch(
    _env: *mut c_void, _this: *mut c_void,
) {
    super::ra_popup::RA_POPUP_IN.lock().unwrap_or_else(|e| e.into_inner())
        .push_back(super::ra_popup::PopupMsg::DismissLaunch);
}

/// Menu > RetroAchievements' page (beta15): the account and its notices,
/// as JSON from Android ({"user","status","launch","progress","challenges"}).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fyi_slot_konkr_MainActivity_nativeSetRaPage(
    mut env: JNIEnv<'_>, _this: JObject<'_>, raw: JString<'_>,
) {
    let Ok(raw) = env.get_string(&raw).map(|s| s.to_string_lossy().into_owned()) else { return };
    if let Ok(page) = serde_json::from_str::<super::organizer_ui::RaPage>(&raw) {
        *super::organizer_ui::RA_PAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(page);
    }
}
