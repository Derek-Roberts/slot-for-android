//! Android host for the unmodified Slot cartridge graphics and shelf behavior.
//!
//! Stage M1: display-only preview carts, not executable games.

#[cfg(target_os = "android")]
#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char,
        text: *const std::ffi::c_char) -> i32;
}

/// slot.'s own journal, native side (2.5.0-beta38): the last lines of the
/// launch timings and warnings, "epoch-ms|line", for About's X Logs on
/// handhelds whose Android log keeps only errors.
static JOURNAL: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

pub(crate) fn journal(level: char, message: &str) {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let mut lines = JOURNAL.lock().unwrap_or_else(|e| e.into_inner());
    if lines.len() >= 400 { lines.pop_front(); }
    lines.push_back(format!("{at}|{level} Slot: {message}"));
}

pub(crate) fn journal_text() -> String {
    JOURNAL.lock().unwrap_or_else(|e| e.into_inner()).iter()
        .map(String::as_str).collect::<Vec<_>>().join("\n")
}

/// A save, a state or a file slot. could not use: a warning in Android's
/// log, where the player's exported logs show it. stderr goes nowhere on
/// Android, so these were lost before 2.5.0-beta37.
pub(crate) fn log_warn(message: &str) {
    journal('W', message);
    #[cfg(target_os = "android")]
    if let Ok(text) = std::ffi::CString::new(message) {
        unsafe {
            __android_log_write(5, c"Slot".as_ptr(), text.as_ptr());
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("Slot: {message}");
}
/// What slot. decided, for the exported logs (an Info line in Android's).
pub(crate) fn log_info(message: &str) {
    journal('I', message);
    #[cfg(target_os = "android")]
    if let Ok(text) = std::ffi::CString::new(message) {
        unsafe {
            __android_log_write(4, c"Slot".as_ptr(), text.as_ptr());
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("Slot: {message}");
}
mod library;
mod cart_disk_cache;
mod settings;
mod controls;
mod frame_blend;
mod dither_blend;
mod tilt_light;
mod gambatte_state;
mod recents;
mod favorites;
mod organizer;
mod collection_editing;
mod selection;
mod later_write;
mod emulation;
// RETROARCH pacing: game time from VSync stamps, not the GL callback.
mod ra_clock;
// RETROARCH pacing: display-clocked core + dynamic audio rate control.
mod ra_sync;
// Run-Ahead second instance: predictions run on a private core copy.
mod runahead_secondary;
// Preemptive Frames: roll back and replay only when the buttons change.
#[cfg(any(test, target_os = "android"))]
mod preemptive;
mod pokemon_flash;
// F11: compile and EXECUTE F7's pure-Rust durability and ordering tests on
// the Linux CI host. Android production shares this exact implementation.
#[cfg(any(test, target_os = "android"))]
mod battery_writer;
// F9: both Linux CI tests and Android JNI use one PCM drain implementation.
#[cfg(any(test, target_os = "android"))]
mod audio_pcm;
// F8 beta11: native-frame stage telemetry executes in Linux CI and Android.
#[cfg(any(test, target_os = "android"))]
mod frame_phases;
#[cfg(any(test, target_os = "android"))]
mod presentation_probe;
// Cheats: libretro-database's cheat files, packed in, per game.
mod cheats;
// Reuse the exact upstream Slot wallpaper ordering and filtering.
mod wallpaper;
// Use Slot's original per-game Actual/Stretch geometry and video_mode.ini.
mod video_mode;
mod custom_overlay;
mod custom_shader;
mod pokedaisy_view;
// Master System and Mega Drive games played 256 pixels wide: 8:7 on narrow screens.
mod square_games;
#[cfg(test)]
mod systems_table_tests;
mod thumb;
mod retroarch_state;
// Reuse the upstream 20 MiB XOR/LZ4 rewind ring without forking its algorithm.
mod rewind;
mod core_selection;
mod disc_swap;
// PICO-8: the player's own engine, Splore, and the saves both cores share.
mod pico8;
// GB/GBC chip swap between mGBA and Gambatte: palettes and battery carry.
#[cfg(any(test, target_os = "android"))]
mod gb_core_switch;
mod core_legend;
// Two players: link cable, netplay and their menus (link/mod.rs).
mod link;
// Cart share: one cart, its save and label, to a handheld on the same Wi-Fi.
mod cart_share_net;

#[cfg(test)]
mod link_animation_tests {
    use crate::link::menu::{GameMenu, LinkRow::Host, LinkStep::Waiting, LinkFail, ReleaseFrom};
    use crate::link::screen::{arc_alphas, clicks_alpha, travel};

    #[test]
    fn only_an_established_link_shows_connection_marks_and_reopening_keeps_them() {
        let working = GameMenu::Working { role: Host, step: Waiting, since: 0 };
        let linked = GameMenu::Linked { role: Host, worked: 0, since: 200, opened: false };
        let failed = GameMenu::Failed { role: Host, fail: LinkFail::NobodyCame, worked: 0, since: 200 };
        assert_eq!(travel(working, 200, false), 1.0);
        assert_eq!(clicks_alpha(working, 20_000), 0.0);
        assert_eq!(clicks_alpha(linked, 360), 1.0);
        assert_eq!(clicks_alpha(failed, 450), 0.0);
        assert!(travel(failed, 450, false) < 0.0);
        assert_eq!(travel(failed, 450, true), 1.0);
        let reopened = GameMenu::Linked { role: Host, worked: 25, since: 99, opened: true };
        assert_eq!(travel(reopened, 99, false), 1.0);
        assert_eq!(clicks_alpha(reopened, 99), 1.0);
        assert_eq!(arc_alphas(reopened, 99), [1.0; 3]);
    }

    #[test]
    fn cancellation_reverses_the_current_motion_and_releases_wireless_buttons_first() {
        let working = GameMenu::Working { role: Host, step: Waiting, since: 0 };
        let cancel = GameMenu::Unplug { role: Host, since: 100, from: ReleaseFrom::Search { worked: 0 } };
        let half = travel(working, 100, false);
        assert!(half > 0.0 && half < 1.0);
        assert_eq!(travel(cancel, 100, false), half);
        assert!(travel(cancel, 170, false) < half);
        assert_eq!(travel(cancel, 159, true), half);
        assert_eq!(travel(cancel, 425, true), 0.0);
        assert_eq!(arc_alphas(cancel, 100), arc_alphas(working, 100));
        let failed = GameMenu::Failed { role: Host, worked: 0, since: 320, fail: LinkFail::Radio };
        let back = GameMenu::Unplug { role: Host, since: 410, from: ReleaseFrom::Failure { worked: 0, failed: 320 } };
        for radio in [false, true] {
            assert_eq!(travel(failed, 410, radio), travel(back, 410, radio));
        }
    }

    #[test]
    fn radio_waves_follow_the_real_search_and_stop_on_failure() {
        let working = GameMenu::Working { role: Host, step: Waiting, since: 0 };
        assert_eq!(arc_alphas(working,199),[0.0;3]);
        let wave = arc_alphas(working,800);
        assert!(wave[0] > wave[1] && wave[1] > wave[2]);
        let failed = GameMenu::Failed { role: Host, fail: LinkFail::PeerVanished, worked: 0, since: 800 };
        assert_eq!(arc_alphas(failed,800),wave);
        assert_eq!(arc_alphas(failed,1050),[0.0;3]);
    }
}

#[cfg(any(target_os = "android", all(test, feature = "runtime-tests")))]
mod game;
#[cfg(any(target_os = "android", all(test, feature = "runtime-tests")))]
mod cart_render;
#[cfg(any(target_os = "android", all(test, feature = "runtime-tests")))]
mod runtime;
#[cfg(any(target_os = "android", all(test, feature = "runtime-tests")))]
mod frame_watch;
#[cfg(target_os = "android")]
mod egl_presentation;

// Reuse upstream Slot's unmodified mechanical core picker: 420ms open,
// 180ms chip hop, 320ms close and refusal shake.
mod core_picker;

#[cfg(test)]
mod original_picker_integration_tests {
    use super::core_picker::{CorePicker, Outcome, Press, OPEN_MS, SLIDE_MS, LIFT_MS, HOP_MS, CLOSE_MS};
    use slot_store::Core;

    #[test]
    fn uses_upstream_open_slide_lift_and_close_timing() {
        assert_eq!(OPEN_MS, 420);
        assert_eq!(SLIDE_MS, 160);
        assert_eq!(LIFT_MS, 260);
        assert_eq!(HOP_MS, 180);
        assert_eq!(CLOSE_MS, 320);
        let mut picker = CorePicker::open(Core::Mgba, 0);
        picker.start(0);
        assert_eq!(picker.openness(210), 0.5);
        assert_eq!(picker.openness(420), 1.0);
        assert_eq!(picker.press(Press::Back, 420), Outcome::Nothing);
        assert!(!picker.finished(600));
        assert!(picker.finished(740));
    }

    #[test]
    fn hopping_chip_reaches_the_other_original_socket() {
        let mut picker = CorePicker::open(Core::Mgba, 0);
        picker.start(0);
        assert_eq!(picker.press(Press::Right, 500), Outcome::Nothing);
        assert_eq!(picker.seat(), Core::Gpsp);
        let chip = picker.chip(500 + HOP_MS / 2);
        assert!(chip.lift > 0.9);
        assert!(chip.seated.is_none());
        assert_eq!(picker.chip(500 + HOP_MS).seated, Some(Core::Gpsp));
    }

    #[test]
    fn game_boy_board_swaps_mgba_for_gambatte() {
        let mut picker = CorePicker::open_with(Core::Mgba, Core::Gambatte, 0);
        picker.start(0);
        assert_eq!(picker.press(Press::Right, 500), Outcome::Nothing);
        assert_eq!(picker.seat(), Core::Gambatte);
        let seated = picker.chip(500 + HOP_MS);
        assert_eq!(seated.seated, Some(Core::Gambatte));
        assert_eq!(seated.across, 1.0);
        assert_eq!(picker.press(Press::Right, 1000), Outcome::Refused);
        assert_eq!(picker.press(Press::Left, 1500), Outcome::Nothing);
        assert_eq!(picker.chip(1500 + HOP_MS).across, 0.0);
        assert_eq!(picker.press(Press::Keep, 2000), Outcome::Write(Core::Mgba));
    }
    #[test]
    fn a_pokemon_board_has_pokedaisys_chip_as_a_third_place() {
        let mut picker = CorePicker::open_three(Core::Mgba, [Core::PokeDaisy, Core::Mgba, Core::Gpsp], 0);
        picker.start(0);
        assert_eq!(picker.cores(), [Core::PokeDaisy, Core::Mgba, Core::Gpsp]);
        assert_eq!(picker.chip(500).across, 1.0);
        assert_eq!(picker.press(Press::Left, 500), Outcome::Nothing);
        assert_eq!(picker.seat(), Core::PokeDaisy);
        let half = picker.chip(500 + HOP_MS / 2);
        assert_eq!((half.from, half.to), (1, 0));
        assert!(half.tip < 0.0, "it leans the way it hops");
        assert_eq!(picker.press(Press::Left, 1000), Outcome::Refused);
        // A touch on gpSP's chip: two places over, at once.
        assert_eq!(picker.press(Press::To(2), 1500), Outcome::Nothing);
        assert_eq!(picker.chip(1500 + HOP_MS).seated, Some(Core::Gpsp));
        assert_eq!(picker.chip(1500 + HOP_MS).across, 2.0);
        assert_eq!(picker.press(Press::Right, 2000), Outcome::Refused);
        assert_eq!(picker.press(Press::Keep, 2500), Outcome::Write(Core::Gpsp));
    }
}

#[cfg(test)]
mod upstream_rewind_integration_tests {
    use super::rewind::{Rewind, REWIND_BYTES};
    #[test]
    fn original_ring_walks_back_through_snapshots_with_bounded_memory() {
        let mut ring = Rewind::new(REWIND_BYTES);
        for frame in 0..30u8 {
            let snapshot = vec![frame; 200_000];
            ring.push(&snapshot);
        }
        assert!(ring.bytes_used() <= REWIND_BYTES);
        assert_eq!(ring.depth(), 30);
        for frame in (1..30u8).rev() {
            assert_eq!(ring.pop(), Some(vec![frame; 200_000]));
        }
        assert_eq!(ring.pop(), Some(vec![0u8; 200_000]));
        assert_eq!(ring.pop(), None);
    }
}
