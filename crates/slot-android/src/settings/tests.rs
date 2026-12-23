use super::*;

#[test]
fn neo_geo_region_pce_pad_vignette_and_curvature() {
    use slot_store::{Core, Platform as P};
    let mut s = Settings::default();
    assert_eq!((s.neogeo_region, s.pce_six_buttons), (1, false), "USA, as RetroArch");
    let old: Settings = serde_json::from_str(r#"{"neogeo_bios":0}"#).unwrap();
    assert_eq!(old.neogeo_region, 1, "a file without the region takes USA");
    let chosen: Settings = serde_json::from_str(r#"{"neogeo_region":0}"#).unwrap();
    assert_eq!(chosen.neogeo_region, 0, "a region already in the file stays");
    assert_eq!(CoreExtras::of(&s).options(P::NeoGeo, Core::Geolith), vec![("geolith_region", "us")]);
    assert!(s.change(NEOGEO_REGION_KEY, true) && s.neogeo_region == 2);
    assert!(s.change(NEOGEO_REGION_KEY, true) && s.neogeo_region == 0);
    assert!(s.change(PCE_PAD_KEY, true) && s.pce_six_buttons);
    let extras = CoreExtras::of(&s);
    assert_eq!(extras.options(P::Pce, Core::BeetlePceFast)[0], ("pce_fast_default_joypad_type_p1", "6 Buttons"));
    assert_eq!(extras.options(P::Pce, Core::BeetlePce)[1], ("pce_default_joypad_type_p2", "6 Buttons"));
    assert_eq!(extras.options(P::NeoGeo, Core::Geolith), vec![("geolith_region", "eu")]);
    // FinalBurn Neo: its Region is its BIOS.
    assert_eq!(fbneo_neogeo_mode(0, 0, false), "DIPSWITCH");
    assert_eq!(fbneo_neogeo_mode(0, 1, false), "MVS_USA");
    assert_eq!(fbneo_neogeo_mode(0, 2, true), "AES_JAP");
    assert_eq!(fbneo_neogeo_mode(1, 1, true), "AES_EUR");
    assert_eq!(fbneo_neogeo_mode(2, 2, true), "MVS_JAP");
    assert_eq!(fbneo_neogeo_mode(3, 1, true), "UNIBIOS");
    // Vignette and Curvature: one line each, -10 (GDV / crt-pi) .. OFF ..
    // +10 (crt-royale), round. Per system.
    for platform in CRT_PLATFORMS {
        for curve in [false, true] {
            let key = Settings::crt_key(platform, curve).unwrap();
            let level = |s: &Settings| crt_level(s.crt_look(platform, curve));
            assert_eq!(Settings::crt_platform(key), Some((platform, curve)));
            assert_eq!(level(&s), 0);
            assert!(s.change(key, false) && level(&s) == -1);
            assert_eq!(s.crt_look(platform, curve), 1, "GDV keeps its pre-3.2 code");
            assert!(s.change(key, true) && level(&s) == 0);
            assert!(s.change(key, true) && level(&s) == 1);
            assert_eq!(s.crt_look(platform, curve), 11);
            for _ in 0..9 { s.change(key, true); }
            assert_eq!(level(&s), 10);
            assert!(s.change(key, true) && level(&s) == -10);
            assert!(s.change(key, false) && level(&s) == 10);
            s.set_crt_look(platform, curve, 0);
        }
    }
    for code in 0..=20 { assert_eq!(crt_code(crt_level(code)), code); }
    assert_eq!(Settings::crt_key(P::Gba, false), None);
    s.set_crt_look(P::Snes, true, 3);
    assert_eq!((s.crt_look(P::Snes, true), s.crt_look(P::Nes, true), s.crt_look(P::Snes, false)), (3, 0, 0));
    let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(back.crt_curvature, s.crt_curvature);
}

#[test]
fn watomsk_master_system_by_default_and_thin_3_2_overlays_start_off() {
    use slot_store::Platform as P;
    let fresh = Settings::default();
    assert_eq!((fresh.bezel_sms, fresh.bezel_neogeo, fresh.bezel_pce),
        (Bezel::WatomskMasterSystem, Bezel::NeoGeo, Bezel::PceAuto));
    // An older handheld: slot.'s own SMS overlay moves to Watomsk's.
    let mut wide = Settings { bezel_sms: Bezel::MasterSystem, ..Settings::default() };
    wide.bezels_3_2_by_room((1920, 1080));
    assert_eq!((wide.bezel_sms, wide.bezel_neogeo, wide.bezel_pce),
        (Bezel::WatomskMasterSystem, Bezel::NeoGeo, Bezel::PceAuto));
    // On 3:2 the bars are thin: offered, but OFF at start, once.
    let mut kpa = Settings::default();
    kpa.bezels_3_2_by_room((960, 640));
    for p in [P::Sms, P::NeoGeo, P::Pce] { assert_eq!(kpa.bezel_for(p), Bezel::None, "{p:?}"); }
    kpa.set_bezel_for(P::NeoGeo, Bezel::NeoGeo);
    kpa.bezels_3_2_by_room((960, 640));
    assert_eq!(kpa.bezel_for(P::NeoGeo), Bezel::NeoGeo, "her choice stays");
    // The RG Rotate: under the picture.
    let mut square = Settings::default();
    square.bezels_3_2_by_room((720, 720));
    assert_eq!((square.bezel_neogeo, square.bezel_pce), (Bezel::NeoGeo, Bezel::PceAuto));
    // Every Watomsk variant is a choice.
    assert_eq!(Bezel::list(P::Pce), &[Bezel::None, Bezel::PceAuto, Bezel::PcEngine, Bezel::TurboGrafx]);
    assert_eq!(Bezel::list(P::Sms), &[Bezel::None, Bezel::WatomskMasterSystem, Bezel::MasterSystem]);
}

#[test]
fn integer_only_overlays_come_back_once() {
    let mut rotate = Settings::default();
    rotate.own_bezels_by_room((720, 720));
    assert_eq!(rotate.bezel_ngp, Bezel::None);
    rotate.bezels_3_2_2_by_room((720, 720));
    assert_eq!(rotate.bezel_ngp, Bezel::NgpAuto);
    // Once: OFF by the player stays OFF.
    rotate.bezel_ngp = Bezel::None;
    rotate.bezels_3_2_2_by_room((720, 720));
    assert_eq!(rotate.bezel_ngp, Bezel::None);
    // An overlay turned OFF where it fitted Original Ratio stays OFF.
    let mut kpa = Settings::default();
    kpa.bezel_gg = Bezel::None;
    kpa.bezels_3_2_2_by_room((960, 640));
    assert_eq!(kpa.bezel_gg, Bezel::None);
}

#[test]
fn clock_formats_midnight_noon_and_day_boundaries() {
    for (clock, expected) in [
        ("00:00", "12:00 AM"),
        ("00:07", "12:07 AM"),
        ("01:05", "1:05 AM"),
        ("11:59", "11:59 AM"),
        ("12:00", "12:00 PM"),
        ("12:07", "12:07 PM"),
        ("13:05", "1:05 PM"),
        ("23:59", "11:59 PM"),
    ] {
        assert_eq!(TimeFormat::TwelveHour.format_clock(clock), expected);
        assert_eq!(TimeFormat::TwentyFourHour.format_clock(clock), clock);
    }
    for clock in ["", "invalid", "24:00", "12:60"] {
        assert_eq!(TimeFormat::TwelveHour.format_clock(clock), clock);
    }
}

#[test]
fn time_format_defaults_preserve_existing_and_fresh_install_clocks() {
    let legacy: Settings = serde_json::from_str(
        r#"{"ff_speed":4,"show_titles":true}"#).unwrap();
    assert_eq!(legacy.time_format, TimeFormat::TwentyFourHour);
    assert_eq!(Settings::first_install_defaults().time_format,
        TimeFormat::TwentyFourHour);
    assert_eq!(legacy.ff_speed, 4);
    assert!(legacy.show_titles);
}

#[test]
fn time_format_changes_in_both_directions_and_survives_restart() {
    let root = std::env::temp_dir().join(format!(
        "slot-time-format-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap().as_nanos()));
    let mut settings = Settings::first_install_defaults();
    settings.ff_speed = 4;
    settings.show_titles = true;
    let before = settings.clone();
    for right in [true, false] {
        assert!(settings.change(28, right));
        assert_eq!(settings.time_format, TimeFormat::TwelveHour);
        settings.save(&root).unwrap();
        assert_eq!(Settings::load(&root), settings);
        assert!(settings.change(28, right));
        assert_eq!(settings, before);
        settings.save(&root).unwrap();
        assert_eq!(Settings::load(&root), before);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn old_shared_gb_gbc_shader_and_colour_migrate_identically_then_split() {
    let root=std::env::temp_dir().join(format!("konkr-u1-screen-migrate-{}",std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(NAME),
        r#"{"shader_gb":"grid","colour_correction":true,"ff_speed":3}"#).unwrap();
    let mut settings=Settings::load(&root);
    assert_eq!(settings.shader_for(slot_store::Platform::Gb),Shader::Grid);
    assert_eq!(settings.shader_for(slot_store::Platform::Gbc),Shader::Grid);
    for p in [slot_store::Platform::Gba,slot_store::Platform::Gbc,slot_store::Platform::Gb] {
        assert!(settings.colour_for(p));
    }
    settings.change(21,true); // GBC shader only
    settings.change(23,true); // GBC correction only
    assert_eq!(settings.shader_gb,Shader::Grid);
    assert_ne!(settings.shader_gbc,Shader::Grid);
    assert!(!settings.colour_correction_gbc);
    assert!(settings.colour_correction_gb);
    assert_eq!(settings.ff_speed,3);
    settings.save(&root).unwrap();
    assert_eq!(Settings::load(&root),settings);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn files_from_the_multiplayer_rollback_row_still_load() {
    // Multiplayer Rollback is always on since 3.3.0 (Siham 2026-12-06):
    // the old row's value, either way, is read past.
    for old in [r#"{"eject_save":false,"multiplayer_rollback":false}"#,
                r#"{"eject_save":false,"multiplayer_rollback":true}"#] {
        let s: Settings = serde_json::from_str(old).unwrap();
        assert!(!s.eject_save);
    }
}

#[test]
fn volume_is_full_until_changed_and_kept() {
    assert_eq!(Settings::default().volume, 100);
    let old: Settings = serde_json::from_str(r#"{"show_titles":true}"#).unwrap();
    assert_eq!(old.volume, 100);
    let s = Settings { volume: 40, ..Settings::default() };
    let copy: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(copy.volume, 40);
}

#[test]
fn cart_shadow_is_always_soft_whatever_an_old_file_chose() {
    assert_eq!(Settings::default().cart_shadow, 1, "SOFT");
    let old: Settings = serde_json::from_str(r#"{"ff_speed":4,"show_titles":true}"#).unwrap();
    assert!(old.cart_shadow == 1 && old.show_titles);
    for json in ["true", "false", "0", "2", "9"] {
        let s: Settings = serde_json::from_str(&format!(r#"{{"cart_shadow":{json},"show_titles":true}}"#)).unwrap();
        assert!(s.cart_shadow == 1 && s.show_titles, "{json}");
    }
    assert!(!serde_json::to_string(&Settings::default()).unwrap().contains("cart_shadow"));
    let strengths: Vec<f32> = (0..4).map(|n| Settings { cart_shadow: n, ..Settings::default() }.cart_shadow_strength()).collect();
    assert_eq!(strengths, [0.0, 0.5, 0.75, 1.0]);
}

#[test]
fn general_recents_and_titles_are_opt_in_and_persist_without_losing_settings() {
    let previous=r#"{"ff_speed":4,"wallpaper":"none","run_ahead_frames":1}"#;
    let mut s:Settings=serde_json::from_str(previous).unwrap();
    assert!(!s.show_recents && !s.show_titles);
    s.show_recents=true;s.show_titles=true;
    let copy:Settings=serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(copy.show_recents && copy.show_titles);
    assert_eq!(copy.ff_speed,4);
    assert_eq!(copy.run_ahead_frames,1);
    assert_eq!(copy.wallpaper,WallpaperPick::None);
}

#[test]
fn side_bars_are_visible_by_default_and_existing_choices_survive() {
    for device in [Device::RPC, Device::KONKR] {
        let fresh = Settings::first_install_defaults_for_device(device);
        assert!(!fresh.hide_left_bar_nes && !fresh.hide_left_bar_sms,
            "new installations keep side bars visible");
    }
    let dir = std::env::temp_dir().join(format!("slot-side-bars-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Older settings with side bars visible must not be silently changed.
    let old = Settings { hide_left_bar_nes: false, hide_left_bar_sms: false, side_bars_3_0: false,
        ..Settings::default() };
    old.save(&dir).unwrap();
    let now = Settings::load(&dir);
    assert!(!now.hide_left_bar_nes && !now.hide_left_bar_sms && now.side_bars_3_0);
    // Older settings with side bars hidden explicitly must also be kept.
    Settings { hide_left_bar_nes: true, hide_left_bar_sms: true, ..now }.save(&dir).unwrap();
    let chosen = Settings::load(&dir);
    assert!(chosen.hide_left_bar_nes && chosen.hide_left_bar_sms);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upstream_v17_wallpaper_picker_follows_original_order() {
    use WallpaperPick::*;
    let root=std::env::temp_dir().join(format!(
        "slot-wallpaper-choice-test-{}", std::process::id()));
    let dir=root.join("Wallpapers");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("user.png"), b"placeholder").unwrap();
    std::fs::write(dir.join("another.png"), b"placeholder").unwrap();
    std::fs::write(dir.join("GBA.png"), b"placeholder").unwrap();
    let choices=WallpaperPick::choices(&root);
    // Shelf is gone from General: each shelf picks its own (2.4).
    // None, Default, slot., Random, the images (Siham 2026-11-19).
    assert_eq!(choices, vec![None,Default,Slot,Random,
        File("another.png".into()),File("user.png".into())]);
    assert_eq!(None.step(&root,true), Default);
    assert_eq!(Default.step(&root,true), Slot);
    assert_eq!(Slot.step(&root,true), Random);
    assert_eq!(Random.step(&root,true), File("another.png".into()));
    assert_eq!(Shelf.step(&root,true), Slot);
    assert_eq!(None.step(&root,false), File("user.png".into()));
    assert_eq!(File("user.png".into()).step(&root,true), None);
    assert_eq!(serde_json::to_string(&Halo).unwrap(), r#""halo""#);
    // The wood that was Default until 2.5 keeps its own pick.
    assert_eq!(serde_json::to_string(&Slot).unwrap(), r#""slot""#);
    assert_eq!(serde_json::to_string(&SlotBlur).unwrap(), r#""slot_blur""#);
    assert_eq!(Slot.label(), "slot.");
    assert_eq!(SlotBlur.label(), "slot. Blur");
    assert_eq!(File("missing.png".into()).step(&root,true), Slot);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn each_shelf_picks_its_own_wallpaper_or_shows_general() {
    use WallpaperPick::*;
    let root=std::env::temp_dir().join(format!(
        "slot-shelf-wallpapers-test-{}", std::process::id()));
    let dir=root.join("Wallpapers");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("user.png"), b"placeholder").unwrap();
    std::fs::write(dir.join("NES.png"), b"placeholder").unwrap();
    // NES (3): General first, no Random, its own NES.png last.
    assert_eq!(WallpaperPick::shelf_choices(&root, 3), vec![
        Option::None, Some(None), Some(Default), Some(Slot),
        Some(File("user.png".into())), Some(File("NES.png".into()))]);
    // GB (1) has no file of its own.
    assert_eq!(WallpaperPick::shelf_choices(&root, 1).len(), 5);
    assert_eq!(WallpaperPick::shelf_step(Option::None, &root, 3, true), Some(None));
    assert_eq!(WallpaperPick::shelf_step(Option::None, &root, 3, false),
        Some(File("NES.png".into())));
    let mut s=Settings::first_install_defaults();
    assert_eq!(s.wallpaper, None);
    assert_eq!(s.wallpaper_on(3), &None);
    s.set_shelf_wallpaper(3, Some(Blur));
    s.wallpaper=Default;
    assert_eq!(s.wallpaper_on(3), &Blur);
    assert_eq!(s.wallpaper_on(0), &Default);
    let saved=serde_json::to_string(&s).unwrap();
    assert!(saved.contains(r#""wallpaper_shelves":{"NES":"blur"}"#), "{saved}");
    let restored:Settings=serde_json::from_str(&saved).unwrap();
    assert_eq!(restored.wallpaper_on(3), &Blur);
    s.set_shelf_wallpaper(3, Option::None);
    assert_eq!(s.wallpaper_on(3), &Default);
    assert!(!serde_json::to_string(&s).unwrap().contains("wallpaper_shelves"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_value_from_a_newer_version_resets_alone() {
    let root=std::env::temp_dir().join(format!(
        "slot-lenient-settings-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(NAME), r#"{"wallpaper":"sparkles","appearance":"light",
        "wallpaper_look":{"blur":40,"halo":0,"darken":0},"show_titles":true,
        "status_opt_in_v2":true}"#).unwrap();
    let s=Settings::load(&root);
    assert_eq!(s.wallpaper, WallpaperPick::default());
    assert_eq!(s.appearance, Appearance::LIGHT);
    assert_eq!(s.wallpaper_look.blur, 40);
    assert!(s.show_titles);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn blur_halo_and_tint_become_each_wallpapers_look() {
    use WallpaperPick::*;
    let root=std::env::temp_dir().join(format!(
        "slot-wallpaper-looks-test-{}", std::process::id()));
    std::fs::create_dir_all(root.join("Wallpapers")).unwrap();
    std::fs::write(root.join("Wallpapers/user.png"), b"placeholder").unwrap();
    std::fs::write(root.join(NAME), r#"{"wallpaper":"blur","wallpaper_tint":"high",
        "wallpaper_shelves":{"NES":"halo","GBA":"slot_blur","GB":{"file":"user.png"},"SNES":"default"},
        "status_opt_in_v2":true}"#).unwrap();
    let s=Settings::load(&root);
    assert_eq!(s.wallpaper, Default);
    assert_eq!(s.wallpaper_look, WallpaperLook { blur: 30, halo: 0, darken: 70 });
    let shelf = |key: &str| crate::wallpaper::SHELF_KEYS.iter().position(|k| *k == key).unwrap();
    assert_eq!(s.wallpaper_on(shelf("NES")), &Default);
    assert_eq!(s.look_on(shelf("NES")), WallpaperLook { blur: 0, halo: 70, darken: 0 });
    assert_eq!(s.wallpaper_on(shelf("GBA")), &Slot);
    assert_eq!(s.look_on(shelf("GBA")).blur, WallpaperLook::OLD_SLOT_BLUR);
    // An image keeps its tint as Darken; a plain Default shelf has no look.
    assert_eq!(s.look_on(shelf("GB")).darken, 70);
    assert_eq!(s.look_on(shelf("SNES")), WallpaperLook::default());
    // A shelf showing General's shows General's look.
    assert_eq!(s.look_on(shelf("GBC")), s.wallpaper_look);
    // Saved and read again, nothing moves.
    s.save(&root).unwrap();
    assert_eq!(Settings::load(&root), s);
    assert_eq!(WallpaperLook::step(0, true), 10);
    assert_eq!(WallpaperLook::step(100, true), 100);
    assert_eq!(WallpaperLook::step(0, false), 0);
    assert_eq!(WallpaperLook::step(35, false), 20);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_2_3_settings_file_keeps_its_values_in_2_4() {
    // A file as 2.3.0 wrote it: its values stay, what 2.4 adds takes its
    // default, and nothing resets the rest.
    let root=std::env::temp_dir().join(format!(
        "slot-2-3-upgrade-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(NAME), r#"{
        "ff_speed":4,"rumble":false,"run_ahead_frames":1,"show_wifi":true,
        "appearance":"original","wallpaper":"none","wallpaper_tint":"medium",
        "show_recents":true,"show_titles":true,"status_opt_in_v2":true,
        "cart_studio_size":2
    }"#).unwrap();
    let s=Settings::load(&root);
    assert_eq!(s.ff_speed, 4);
    assert!(!s.rumble);
    assert_eq!(s.run_ahead_frames, 1);
    assert!(s.show_wifi && s.show_recents && s.show_titles && s.status_opt_in_v2);
    assert_eq!(s.appearance, Appearance::ORIGINAL);
    assert_eq!(s.wallpaper, WallpaperPick::None);
    // Wallpaper Tint Medium is Darken 50 % now, as dark as it was.
    assert_eq!(s.wallpaper_tint, WallpaperTint::Off);
    assert_eq!(s.wallpaper_look.darken, 50);
    assert!((s.wallpaper_look.darken_alpha() - WallpaperTint::Medium.alpha()).abs() < 0.01);
    assert_eq!(s.cart_studio_size, 2);
    // 2.4's own: no shelf wallpapers yet, Game Info ALL, animations on.
    assert!(s.wallpaper_shelves.is_empty());
    assert_eq!(s.rotate_game_info, 3);
    assert!(s.rotate_animations);
    // Saved again, 2.3 can still read it: no field it would choke on in
    // the values it knows.
    s.save(&root).unwrap();
    let again=Settings::load(&root);
    assert_eq!(again, s);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_old_shelf_wallpaper_becomes_each_shelfs_own() {
    use WallpaperPick::*;
    let root=std::env::temp_dir().join(format!(
        "slot-shelf-adopt-test-{}", std::process::id()));
    std::fs::create_dir_all(root.join("Wallpapers")).unwrap();
    std::fs::write(root.join("Wallpapers/gba.PNG"), b"placeholder").unwrap();
    std::fs::write(root.join("Wallpapers/Favorites.png"), b"placeholder").unwrap();
    std::fs::write(root.join(NAME), r#"{"wallpaper":"shelf","status_opt_in_v2":true}"#).unwrap();
    let s=Settings::load(&root);
    assert_eq!(s.wallpaper, Default);
    assert_eq!(s.wallpaper_on(0), &File("gba.PNG".into()));
    assert_eq!(s.wallpaper_on(1), &Default);
    let favorites = crate::wallpaper::SHELF_KEYS.iter().position(|k| *k == "Favorites").unwrap();
    assert_eq!(s.wallpaper_on(favorites), &File("Favorites.png".into()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn wallpaper_none_persists_with_other_dev13_preferences_unchanged() {
    let mut settings: Settings=serde_json::from_str(
        r#"{"run_ahead_frames":2,"show_wifi":true,"status_opt_in_v2":true}"#).unwrap();
    assert_eq!(settings.wallpaper, WallpaperPick::Default);
    assert_eq!(settings.appearance, Appearance::DARK);
    assert_eq!(settings.wallpaper_tint, WallpaperTint::Off);
    settings.wallpaper=WallpaperPick::None;
    settings.wallpaper_look.darken=70;
    settings.appearance=Appearance::LIGHT;
    let saved=serde_json::to_string(&settings).unwrap();
    assert!(!saved.contains("wallpaper_tint"), "{saved}");
    let restored:Settings=serde_json::from_str(&saved).unwrap();
    assert_eq!(restored.wallpaper,WallpaperPick::None);
    assert_eq!(restored.wallpaper_look.darken,70);
    assert_eq!(restored.appearance,Appearance::LIGHT);
    assert_eq!(restored.run_ahead_frames,2);
    assert!(restored.show_wifi && restored.status_opt_in_v2);
    settings.wallpaper=WallpaperPick::Shelf;
    let saved=serde_json::to_string(&settings).unwrap();
    assert!(saved.contains(r#""wallpaper":"shelf""#), "{saved}");
    let restored:Settings=serde_json::from_str(&saved).unwrap();
    assert_eq!(restored.wallpaper,WallpaperPick::Shelf);
}

#[test]
fn old_user_png_migrates_to_file_without_overwriting_existing_settings() {
    let root=std::env::temp_dir().join(format!(
        "slot-wallpaper-migration-test-{}",std::process::id()));
    std::fs::create_dir_all(root.join("Wallpapers")).unwrap();
    std::fs::write(root.join("Wallpapers/user.png"),b"png").unwrap();
    std::fs::write(root.join("slot-konkr-settings.json"),
        br#"{"eject_save":false,"status_opt_in_v2":true}"#).unwrap();
    let s=Settings::load(&root);
    assert_eq!(s.wallpaper,WallpaperPick::File("user.png".into()));
    assert!(!s.eject_save);
    let mut settings=s.clone();
    settings.wallpaper=WallpaperPick::None;
    settings.save(&root).unwrap();
    assert_eq!(Settings::load(&root).wallpaper,WallpaperPick::None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn menus6_theme_wallpaper_reads_as_none() {
    let root = std::env::temp_dir().join(format!(
        "slot-theme-wallpaper-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap().as_nanos()));
    let mut settings = Settings::load(&root);
    settings.ff_speed = 4;
    settings.save(&root).unwrap();
    // 2.4.0-menus6 saved its Theme wallpaper as Default plus a key.
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(NAME)).unwrap()).unwrap();
    json["wallpaper"] = serde_json::json!("default");
    json[THEME_WALLPAPER_KEY] = serde_json::json!(true);
    fs::write(root.join(NAME), serde_json::to_vec(&json).unwrap()).unwrap();
    let loaded = Settings::load(&root);
    assert_eq!(loaded.wallpaper, WallpaperPick::None);
    assert_eq!(loaded.ff_speed, 4);
    // Saved again, the key is gone: Default stays Default afterwards.
    loaded.save(&root).unwrap();
    assert!(!String::from_utf8(fs::read(root.join(NAME)).unwrap()).unwrap()
        .contains(THEME_WALLPAPER_KEY));
    let mut back = loaded.clone();
    back.wallpaper = WallpaperPick::Default;
    back.save(&root).unwrap();
    assert_eq!(Settings::load(&root).wallpaper, WallpaperPick::Default);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_theme_older_versions_lack_is_saved_so_they_keep_every_setting() {
    let root = std::env::temp_dir().join(format!(
        "slot-oled-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap().as_nanos()));
    let mut settings = Settings::load(&root);
    settings.appearance = Appearance::OLED;
    settings.ff_speed = 4;
    settings.save(&root).unwrap();
    // What 2.3.0 reads: an appearance it knows, the rest untouched.
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(NAME)).unwrap()).unwrap();
    assert_eq!(json["appearance"], "dark");
    assert_eq!(json[THEME_KEY], "oled");
    assert_eq!(json["ff_speed"], 4);
    assert_eq!(Settings::load(&root), settings);
    // A theme a later version added, which this one doesn't have: Dark,
    // and every other setting kept.
    let mut later = json.clone();
    later[THEME_KEY] = serde_json::json!("sage");
    later.as_object_mut().unwrap().remove(OLED_KEY);
    fs::write(root.join(NAME), serde_json::to_vec(&later).unwrap()).unwrap();
    assert_eq!(Settings::load(&root).appearance, Appearance::DARK);
    assert_eq!(Settings::load(&root).ff_speed, 4);
    later["appearance"] = serde_json::json!("sage");
    fs::write(root.join(NAME), serde_json::to_vec(&later).unwrap()).unwrap();
    assert_eq!(Settings::load(&root).appearance, Appearance::DARK);
    assert_eq!(Settings::load(&root).ff_speed, 4);
    // 2.4.0-menus2 wrote the appearance itself: still OLED.
    let mut menus2 = json.clone();
    menus2["appearance"] = serde_json::json!("oled");
    menus2.as_object_mut().unwrap().remove(OLED_KEY);
    fs::write(root.join(NAME), serde_json::to_vec(&menus2).unwrap()).unwrap();
    assert_eq!(Settings::load(&root).appearance, Appearance::OLED);
    // Back to Dark, the key goes with it.
    settings.appearance = Appearance::DARK;
    settings.save(&root).unwrap();
    assert_eq!(Settings::load(&root).appearance, Appearance::DARK);
    // Light chosen in an older version over a file that still says OLED.
    let mut light = json;
    light["appearance"] = serde_json::json!("light");
    fs::write(root.join(NAME), serde_json::to_vec(&light).unwrap()).unwrap();
    assert_eq!(Settings::load(&root).appearance, Appearance::LIGHT);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn official_wallpaper_tint_alpha_and_theme_toggle_are_exact() {
    assert_eq!(WallpaperTint::ALL.map(WallpaperTint::alpha),
        [0.0,0.25,0.45,0.65]);
    assert_eq!(Appearance::DARK.step(true),Appearance::OLED);
    assert_eq!(Appearance::OLED.step(true),Appearance::LIGHT);
    assert_eq!(Appearance::OLED.bar_theme(),Appearance::DARK.bar_theme());
    assert_eq!(serde_json::from_str::<Appearance>("\"oled\"").unwrap(), Appearance::OLED);
    assert_eq!(Appearance::LIGHT.step(true),Appearance::ORIGINAL);
    assert_eq!(Appearance::ORIGINAL.step(true),Appearance::DARK);
    // Left walks the same ring backwards.
    assert_eq!(Appearance::DARK.step(false),Appearance::ORIGINAL);
    assert_eq!(Appearance::ORIGINAL.step(false),Appearance::LIGHT);
    assert_eq!(Appearance::LIGHT.step(false),Appearance::OLED);
    assert_eq!(Appearance::OLED.step(false),Appearance::DARK);
}

#[test]
fn mgba_cable_preserves_bounded_debt_while_peer_frame_is_missing() {
    let frame = 1.0 / 59.7275;
    let mut debt = frame_debt_mgba_cable(0.0, frame, frame);
    assert!((debt - frame).abs() < 1e-9);
    // A missing peer input blocks the real frame: do not consume debt.
    debt = frame_debt_mgba_cable(debt, frame, frame);
    assert!((debt - 2.0 * frame).abs() < 1e-9);
    debt = frame_debt_mgba_cable(debt, 0.20, frame);
    assert!((debt - 2.5 * frame).abs() < 1e-9);
    // Represent TWO successful lockstep frames, only after peer data.
    for _ in 0..2 { debt -= frame; }
    assert!((debt - 0.5 * frame).abs() < 1e-9);
    assert_eq!(frame_debt_mgba_cable(0.0, -1.0, frame), 0.0);
}

#[test]
fn mgba_cable_keeps_more_debt_than_wall_clock_pacing() {
    let frame = 1.0 / 59.7275;
    let linked = frame_debt_mgba_cable(0.0, 0.1, frame);
    assert!((linked - 2.5 * frame).abs() < 1e-9);
    assert!((frame_debt(0.0, 0.05, 1.0, false) - 0.05).abs() < 1e-9);
    assert!((frame_debt(0.0, 0.5, 1.0, false) - 0.10).abs() < 1e-9);
    assert!((frame_debt(0.0, 0.35, 2.0, true) - 0.40).abs() < 1e-9);
}

#[test]
fn ra_clock_keeps_a_bounded_four_frame_backlog() {
    let p = 1.0 / 59.7275;
    assert!((frame_debt_ra_clock(0.0, 3.0 * p, 1.0, p) - 3.0 * p).abs() < 1e-9);
    assert_eq!(frame_debt_ra_clock(0.0, 10.0, 1.0, p), 4.0 * p);
    assert_eq!(frame_debt_ra_clock(0.0, -1.0, 1.0, p), 0.0);
}

#[test]
fn frame_pacing_is_native_or_responsive_and_old_modes_become_native() {
    let mut s = Settings::default();
    assert!(!s.responsive_loop);
    assert!(s.change(11, true));
    assert!(s.responsive_loop);
    assert!(s.change(11, false));
    assert!(!s.responsive_loop);
    assert!(s.change(11, false) && s.responsive_loop);
    let dir = std::env::temp_dir().join(format!("slot-konkr-pacing-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let _ = fs::remove_file(dir.join(DEVICE_NAME));
    for old in [r#"{"responsive_pacing":false}"#, r#"{"responsive_pacing":true}"#,
        r#"{"responsive_pacing":true,"display_sync_pacing":true}"#,
        r#"{"hybrid_pacing":true}"#, r#"{"retroarch_clock_pacing":true}"#,
        r#"{"retroarch_sync_pacing":false,"responsive_loop":true}"#] {
        fs::write(dir.join(NAME), old).unwrap();
        let _ = fs::remove_file(dir.join(DEVICE_NAME));
        assert!(!Settings::load(&dir).responsive_loop, "{old}");
    }
    fs::write(dir.join(NAME), r#"{"retroarch_sync_pacing":true,"responsive_loop":true}"#)
        .unwrap();
    let _ = fs::remove_file(dir.join(DEVICE_NAME));
    assert!(Settings::load(&dir).responsive_loop);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fresh_install_configuration_matches_all_seven_settings_screenshots() {
    let s=Settings::first_install_defaults();
    use slot_store::Platform::{Gba,Gbc,Gb};
    // GENERAL / WALLPAPER / INTERFACE
    assert_eq!(s.wallpaper,WallpaperPick::None);
    assert_eq!(s.appearance,Appearance::DARK);
    assert_eq!(s.wallpaper_tint,WallpaperTint::Off);
    assert!(!s.show_recents && !s.show_titles);
    assert!(s.clock_on_top);
    assert!(!s.show_wifi && !s.show_bluetooth && !s.show_integrations);
    // SCREEN: three independent LCD3x selections, no grade, proper bezels
    for platform in [Gba,Gbc,Gb] {
        assert_eq!(s.shader_for(platform),Shader::Lcd3x);
        assert!(!s.colour_for(platform));
    }
    // GBA's classic Watomsk frame is shown only off the KONKR.
    assert_eq!(s.bezel_gba,Bezel::GbaClassic);
    // GB/GBC: Watomsk's frames where the screen has room (2026-11-04).
    assert_eq!(s.bezel_gbc,Bezel::Color);
    // 3.2.1: the Game Boy Pocket frame for the Game Boy.
    assert_eq!(s.bezel_gb,Bezel::Pocket);
    assert_eq!((s.bezel_nes,s.bezel_snes,s.bezel_md),
        (Bezel::Nes,Bezel::Snes,Bezel::GenesisClassic));
    assert!(s.gb_palettes);
    assert_eq!(s.palette_label(),"TWB64 Game.com");
    // GAMEPLAY: Fast Forward 3x, Rewind 3x, X/Y Buttons A/B.
    assert_eq!(s.ff_speed,3);
    assert!(s.rewind);
    assert_eq!(s.rewind_speed,3);
    assert!(!s.turbo);
    assert!(s.ff_sound && s.rumble && s.eject_save);
    // TIME: 24 HR clock.
    assert_eq!(s.time_format,TimeFormat::TwentyFourHour);
    // EMULATION: Frame Pacing NATIVE.
    assert!(!s.show_fps);
    assert!(!s.responsive_loop);
    assert_eq!(s.run_ahead_frames,0);
}
#[test]
fn defaults_3_2_1_given_once_choices_kept() {
    let root=std::env::temp_dir().join(format!("slot-3-2-1-defaults-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut old=Settings { bezel_gb: Bezel::Gb, bezel_gbc: Bezel::Color, gb_overlays_watomsk: true,
        ..Settings::default() };
    old.crt_vignette=[0, 3, 0, 0, 0, 12];
    old.save(&root).unwrap();
    let mut s=Settings::load_for_device(&root, Device::KONKR);
    assert_eq!(s.bezel_gb, Bezel::Pocket);
    // Off becomes +5 (code 15); the SNES's -3 and the PC Engine's +2 stay, the Neo Geo stays off.
    assert_eq!(s.crt_vignette, [15, 3, 15, 15, 0, 12]);
    // Once: a later Game Boy frame and Vignette OFF are kept.
    s.bezel_gb=Bezel::Gb; s.crt_vignette[0]=0;
    s.save(&root).unwrap();
    let again=Settings::load_for_device(&root, Device::KONKR);
    assert_eq!((again.bezel_gb, again.crt_vignette[0]), (Bezel::Gb, 0));
    let _ = std::fs::remove_dir_all(&root);
}
#[test]
fn gb_and_gbc_overlays_left_off_move_to_watomsk_once() {
    let root=std::env::temp_dir().join(format!("slot-gb-watomsk-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let old=Settings { bezel_gb: Bezel::None, bezel_gbc: Bezel::None, bezel_gba: Bezel::None,
        ..Settings::default() };
    old.save(&root).unwrap();
    let mut s=Settings::load_for_device(&root, Device::KONKR);
    // Watomsk's Game Boy frame, then 3.2.1's Pocket in its place.
    assert_eq!((s.bezel_gb, s.bezel_gbc), (Bezel::Pocket, Bezel::Color));
    assert_eq!(s.bezel_gba, Bezel::None, "GBA keeps its choice");
    // Turned OFF again afterwards: kept.
    s.bezel_gb=Bezel::None;
    s.save(&root).unwrap();
    assert_eq!(Settings::load_for_device(&root, Device::KONKR).bezel_gb, Bezel::None);
    // The slot. bezel someone picked is kept too.
    let picked=Settings { bezel_gb: Bezel::Default, ..Settings::default() };
    picked.save(&root).unwrap();
    assert_eq!(Settings::load_for_device(&root, Device::KONKR).bezel_gb, Bezel::Default);
    let _=std::fs::remove_dir_all(&root);
}
#[test]
fn every_screen_starts_with_lcd3x_on_a_fresh_install() {
    let konkr=Settings::first_install_defaults_for_device(Device::KONKR);
    let mut plain=Settings::first_install_defaults();
    plain.home_bezels_off();
    assert_eq!(konkr, plain);
    let other=Settings::first_install_defaults_for_device(
        Device { konkr: false, retroid_pocket_classic: false, three_two: false });
    for shader in [other.shader_gba, other.shader_gb, other.shader_gbc] {
        assert_eq!(shader, Shader::Lcd3x);
    }
    assert!(other.responsive_loop, "RESPONSIVE everywhere but on the KONKR");
    assert!(Settings::first_install_defaults_for_device(Device::RPC).responsive_loop);
    assert!(!konkr.responsive_loop, "the KONKR keeps NATIVE");
}
#[test]
fn responsive_by_default_but_native_on_the_konkr_preserving_saved_pacing() {
    let root=std::env::temp_dir().join(format!(
        "slot-rpc-responsive-default-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap().as_nanos()));
    fs::create_dir_all(&root).unwrap();
    assert!(Settings::load_for_device(&root, Device::RPC).responsive_loop);
    assert!(!Settings::load_for_device(&root, Device::KONKR).responsive_loop);
    assert!(!Settings::first_install_defaults_for_device(Device::KONKR).responsive_loop);
    assert!(Settings::first_install_defaults_for_device(Device::RPC).responsive_loop);
    assert!(!root.join(NAME).exists(), "defaults must never auto-save");
    let mut native=Settings::first_install_defaults_for_device(Device::RPC);
    native.responsive_loop=false;
    native.save(&root).unwrap();
    assert!(!Settings::load_for_device(&root, Device::RPC).responsive_loop,
        "a user's explicit persisted NATIVE choice must survive");
    native.responsive_loop=true;
    native.save(&root).unwrap();
    assert!(Settings::load_for_device(&root, Device::RPC).responsive_loop);
    assert!(Settings::load_for_device(&root, Device::KONKR).responsive_loop,
        "a saved RESPONSIVE choice must also survive other models");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn missing_settings_file_gets_new_defaults_but_existing_json_is_untouched() {
    let root=std::env::temp_dir().join(format!(
        "slot-konkr-first-install-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    let fresh=Settings::load(&root);
    assert_eq!(fresh,Settings::first_install_defaults_for_device(Device::KONKR));
    assert!(!root.join(NAME).exists(), "loading must not write settings");
    // Saved existing settings MUST survive upgrading from 0.2.0.
    let mut customised=fresh.clone();
    customised.shader_gba=Shader::Dot;
    customised.shader_gbc=Shader::Grid;
    customised.shader_gb=Shader::Simpletex;
    customised.wallpaper=WallpaperPick::Default;
    customised.responsive_loop=true;
    customised.run_ahead_frames=0;
    customised.show_recents=true;
    customised.show_wifi=true;
    customised.save(&root).unwrap();
    assert_eq!(Settings::load(&root),customised);
    // An older *partial* JSON must use old missing-field values, not
    // freshly introduced LCD3x/Display Sync/Run-Ahead preferences.
    std::fs::write(root.join(NAME),r#"{"ff_speed":4,"show_titles":true}"#).unwrap();
    let _ = std::fs::remove_file(root.join(DEVICE_NAME));
    let previous=Settings::load(&root);
    assert_eq!(previous.ff_speed,4);
    assert!(previous.show_titles);
    assert_eq!(previous.shader_gba,Shader::Off);
    assert_eq!(previous.shader_gb,Shader::Off);
    assert_eq!(previous.shader_gbc,Shader::Off);
    assert_eq!(previous.wallpaper,WallpaperPick::Default);
    assert!(!previous.responsive_loop);
    assert_eq!(previous.run_ahead_frames,0);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn rumble_levels_cycle_and_legacy_off_stays_off() {
    let mut s: Settings = serde_json::from_str(r#"{"rumble":false}"#).unwrap();
    assert!(!s.rumble);
    assert_eq!(s.rumble_level, 3);
    for level in 1..=4 {
        assert!(s.change(8, true));
        assert!(s.rumble);
        assert_eq!(s.rumble_level, level);
    }
    assert!(s.change(8, true));
    assert!(!s.rumble);
    assert!(s.change(8, false));
    assert!(s.rumble);
    assert_eq!(s.rumble_level, 4);
}

#[test]
fn defaults_preserve_dev13() {
    let s = Settings::default();
    assert_eq!(s.ff_speed, 2);
    assert!(s.ff_sound && s.rumble && s.rewind && s.turbo && s.eject_save);
    assert!(!s.gb_palettes);
    assert_eq!(s.shader_gba, Shader::Off);
}
#[test]
fn gba_has_ten_unique_serde_roundtripping_presets_plus_off() {
    assert_eq!(Shader::GBA.len(),11);
    assert_eq!(Shader::GB.len(),9);
    for shader in Shader::GBA {
        assert_eq!(Shader::GBA.iter().filter(|s| **s == shader).count(),1);
        let json=serde_json::to_string(&shader).unwrap();
        assert_eq!(serde_json::from_str::<Shader>(&json).unwrap(),shader);
        assert_eq!(shader.core_colour(true), !shader.includes_gba_color());
    }
    // Simpletex on the GBA has no GBA Color of its own since 2.2.1.
    assert!(Shader::SimpletexGba.core_colour(true));
    assert!(!Shader::LcdGridV2Gba.core_colour(true));
    assert!(Shader::Dot.core_colour(true));
}
#[test]
fn gba_simpletex_players_get_color_correction_once() {
    let dir=std::env::temp_dir().join(format!(
        "slot-simpletex-gba-colour-{}",std::process::id()));
    let _=fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(NAME),
        r#"{"shader_gba":"simpletexgba","colour_correction_gba":false}"#).unwrap();
    let mut s=Settings::load(&dir);
    assert_eq!(s.shader_gba,Shader::SimpletexGba);
    assert!(s.colour_correction_gba && s.simpletex_gba_colour);
    // A later OFF is kept.
    s.colour_correction_gba=false;
    s.save(&dir).unwrap();
    assert!(!Settings::load(&dir).colour_correction_gba);
    // Another shader keeps the player's choice.
    fs::write(dir.join(NAME),
        r#"{"shader_gba":"lcd3x","colour_correction_gba":false}"#).unwrap();
    assert!(!Settings::load(&dir).colour_correction_gba);
    fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn new_shaders_lcd_effects_and_dither_blending_roundtrip() {
    assert_eq!(Shader::HOME.len(), 13);
    assert_eq!(Shader::HOME[..2], [Shader::Off, Shader::ZfastCrt]);
    assert_eq!(Shader::HOME.last(), Some(&Shader::Sabr));
    assert!(Shader::HOME.contains(&Shader::CrtRoyale));
    assert!(!Shader::GBA.contains(&Shader::CrtRoyale) && !Shader::GB.contains(&Shader::CrtRoyale));
    assert_eq!(serde_json::to_string(&Shader::CrtRoyale).unwrap(), "\"crtroyale\"");
    assert!(Shader::DMG.contains(&Shader::DotMatrix) && !Shader::GB.contains(&Shader::DotMatrix));
    assert!(Shader::GBC.contains(&Shader::DotMatrixColor) && !Shader::DMG.contains(&Shader::DotMatrixColor)
        && !Shader::GBA.contains(&Shader::DotMatrixColor));
    let mut s = Settings::default();
    assert_eq!(s.lcd_effect_for(slot_store::Platform::Gb), LcdEffect::Off);
    assert!(s.change(68, true) && s.lcd_effect_gb == LcdEffect::Transparency);
    assert!(s.change(66, false) && s.lcd_effect_gba == LcdEffect::Sunlight);
    assert!(s.change(69, true) && s.dither_blend_md);
    s.shader_md = Shader::XbrLv2;
    s.shader_gb = Shader::DotMatrix;
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains("\"xbrlv2\"") && json.contains("\"dotmatrix\"") && json.contains("\"sunlight\""));
    assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    // Older settings files have none of these.
    let old: Settings = serde_json::from_str(r#"{"shader_md":"zfastcrt"}"#).unwrap();
    assert_eq!((old.lcd_effect_gbc, old.dither_blend_md), (LcdEffect::Off, false));
    assert_eq!(Settings::look_key(slot_store::Platform::Nes), None);
}
#[test]
fn handheld_lcd_effects_are_independent_and_off_for_old_settings() {
    use slot_store::Platform::*;
    let old: Settings = serde_json::from_str("{}").unwrap();
    for platform in [Gg, Ngp, Ws, Lynx] {
        let mut s = old.clone();
        let key = Settings::lcd_effect_key(platform).unwrap();
        assert_eq!(Settings::lcd_effect_platform(key), Some(platform));
        assert_eq!(s.lcd_effect_for(platform), LcdEffect::Off);
        assert!(s.change(key, true));
        assert_eq!(s.lcd_effect_for(platform), LcdEffect::Transparency);
        for other in slot_store::Platform::ALL {
            if other != platform { assert_eq!(s.lcd_effect_for(other), LcdEffect::Off); }
        }
        assert!(s.change(key, true));
        assert_eq!(s.lcd_effect_for(platform), LcdEffect::Sunlight);
        assert_eq!(serde_json::from_str::<Settings>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
        assert!(s.change(key, true));
        assert_eq!(s.lcd_effect_for(platform), LcdEffect::Off);
    }
    for platform in [Nes, Snes, Md, Sms, Pokemini] {
        assert_eq!(Settings::lcd_effect_key(platform), None);
        let mut s = old.clone();
        s.set_lcd_effect_for(platform, LcdEffect::Sunlight);
        assert_eq!(s, old);
    }
}
#[test]
fn gba_grid_v2_migration_keeps_original_gb_gbc() {
    let root=std::env::temp_dir().join(format!(
        "slot-gba-shader-migration-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(NAME),
        r#"{"shader_gba":"grid","shader_gb":"grid","shader_gbc":"lcd3x"}"#).unwrap();
    let s=Settings::load(&root);
    assert_eq!(s.shader_gba,Shader::LcdGridV2);
    assert_eq!(s.shader_gb,Shader::Grid);
    assert_eq!(s.shader_gbc,Shader::Lcd3x);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn rewind_speed_steps_and_legacy_upgrade_do_not_change_unrelated_options() {
    let old: Settings = serde_json::from_str(
        r#"{"rewind":true,"ff_speed":4,"shader_gba":"dot","colour_correction_gba":true}"#
    ).unwrap();
    assert_eq!(old.rewind_speed, 2, "match upstream pacing for old profiles");
    assert_eq!(rewind_step_seconds(1), 0.1);
    assert!((rewind_step_seconds(5) - 0.02).abs() < 1e-6);
    let mut s = old.clone();
    s.rewind = false;
    for (speed, rate) in [(1, 0.1_f32), (2, 0.05), (3, 1.0/30.0), (5, 0.02)] {
        s.change(6,true);
        assert!(s.rewind);
        assert_eq!(s.rewind_speed,speed);
        assert!((rewind_step_seconds(speed)-rate).abs()<1e-6);
    }
    assert_eq!(s.ff_speed,old.ff_speed);
    assert_eq!(s.shader_gba,old.shader_gba);
    assert_eq!(s.colour_correction_gba,old.colour_correction_gba);
    let json=serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(),s);
    let invalid: Settings=serde_json::from_str(r#"{"rewind_speed":255}"#).unwrap();
    assert_eq!(rewind_step_seconds(invalid.rewind_speed),0.05);
}

#[test]
fn shader_color_pipeline_never_applies_mgba_correction_twice() {
    for shader in Shader::GBA {
        for wanted in [false,true] {
            let core=shader.core_colour(wanted);
            assert!(!(core && shader.includes_gba_color()));
            if !shader.includes_gba_color() { assert_eq!(core,wanted); }
        }
    }
    for shader in Shader::GB {
        assert!(!shader.includes_gba_color());
        assert!(shader.core_colour(true));
    }
}

#[test]
fn screen_gameplay_original_choices_cycle() {
    let mut s = Settings::default();
    s.change(0, false); assert_eq!(s.shader_gba, Shader::Ags001);
    s.change(1, false); assert_eq!(s.shader_gb, Shader::DotMatrix);
    // 2x wraps left to Off (original Slot 1.8.1), then back to 6x.
    s.change(4, false); assert_eq!(s.ff_speed, 0);
    s.change(4, false); assert_eq!(s.ff_speed, FF_MAX);
    s.change(4, false); assert_eq!(s.ff_speed, 6);
    s.change(4, true); assert_eq!(s.ff_speed, FF_MAX);
    s.change(4, true); assert_eq!(s.ff_speed, 0);
    s.change(4, true); assert_eq!(s.ff_speed, 2);
    for i in [2, 3, 5, 7, 8, 9] { assert!(s.change(i, true)); }
    for _ in 0..3 { assert!(s.change(6,true)); } // 2x -> 3x -> 5x -> OFF
    assert!(!s.change(16, true));
    assert!(!s.rewind && !s.turbo && !s.eject_save);
    assert!(s.change(10, true) && s.show_fps);
    assert!(s.change(11, true) && s.responsive_loop);
    assert!(s.change(12, true) && s.run_ahead_frames == 1);
}
#[test]
fn fast_forward_off_survives_a_round_trip() {
    let mut s = Settings::default();
    s.ff_speed = 0;
    let json = serde_json::to_vec(&s).unwrap();
    let back: Settings = serde_json::from_slice(&json).unwrap();
    assert_eq!(back.ff_speed, 0);
}
#[test]
fn dev13_json_migrates_without_wiping_preferences() {
    let s: Settings = serde_json::from_str(
        r#"{"ff_speed":4,"ff_sound":false,"colour_correction":true,"rumble":false}"#
    ).unwrap();
    assert_eq!(s.ff_speed, 4);
    assert!(!s.ff_sound && !s.rumble);
    assert!(s.rewind && s.turbo && s.eject_save);
    assert!(!s.show_fps && !s.responsive_loop);
    assert_eq!(s.run_ahead_frames, 0);
}
#[test]
fn beta8_obsolete_experiment_fields_are_ignored_when_migrating() {
    let old = r#"{
        "responsive_pacing": true,
        "display_sync_pacing": true,
        "run_ahead_frames": 1,
        "frame_delay_ms": 2,
        "gpu_sync": true,
        "audio_latency_ms": 96
    }"#;
    let parsed: Settings = serde_json::from_str(old).unwrap();
    assert!(!parsed.responsive_loop);
    assert_eq!(parsed.run_ahead_frames, 1);
    let serialized = serde_json::to_string(&parsed).unwrap();
    for removed in ["frame_delay_ms", "gpu_sync", "audio_latency_ms",
        "responsive_pacing", "display_sync_pacing"] {
        assert!(!serialized.contains(removed),
            "obsolete Beta 8 field must not survive next save: {removed}");
    }
}
#[test]
fn interface_status_indicators_are_opt_in_only() {
    let mut s = Settings::default();
    assert!(!s.show_wifi && !s.show_bluetooth && !s.show_integrations);
    assert!(s.status_opt_in_v2);
    assert!(s.change(13, true) && s.show_wifi && s.show_bluetooth);
    assert!(s.change(15, true) && s.show_integrations && !s.apps_running_only);
    let json = serde_json::to_string(&s).unwrap();
    let restored: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, s);
}
#[test]
fn status_bar_rows_cycle_their_choices() {
    let mut s = Settings::default();
    // Wi-Fi & Bluetooth: OFF > BOTH > WI-FI > BLUETOOTH > OFF.
    let mut radios = Vec::new();
    for _ in 0..4 {
        s.change(13, true);
        radios.push((s.show_wifi, s.show_bluetooth));
    }
    assert_eq!(radios, [(true, true), (true, false), (false, true), (false, false)]);
    s.change(13, false);
    assert_eq!((s.show_wifi, s.show_bluetooth), (false, true));
    // Apps: OFF > ALL > RUNNING > OFF.
    s.change(15, true);
    assert!(s.show_integrations && !s.apps_running_only);
    s.change(15, true);
    assert!(s.show_integrations && s.apps_running_only);
    s.change(15, true);
    assert!(!s.show_integrations && !s.apps_running_only);
    // Clock & Battery and Icons: TOP > BOTTOM > OFF (#154).
    assert!(!s.clock_on_top && !s.icons_on_bottom && !s.clock_hidden && !s.icons_hidden);
    assert!(s.change(32, true) && s.clock_hidden, "BOTTOM > OFF");
    assert!(s.change(32, true) && s.clock_on_top && !s.clock_hidden, "OFF > TOP");
    assert!(s.change(32, true) && !s.clock_on_top && !s.clock_hidden, "TOP > BOTTOM");
    assert!(s.change(32, false) && s.clock_on_top, "Left: BOTTOM > TOP");
    assert!(s.change(32, false) && s.clock_hidden, "Left: TOP > OFF");
    assert!(s.change(33, true) && s.icons_on_bottom && !s.icons_hidden, "TOP > BOTTOM");
    assert!(s.change(33, true) && s.icons_hidden, "BOTTOM > OFF");
    let restored: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(restored, s);
    let old: Settings = serde_json::from_str(r#"{"clock_on_top":true}"#).unwrap();
    assert!(old.clock_on_top && !old.clock_hidden && !old.icons_hidden);
}
#[test]
fn old_status_defaults_are_migrated_without_resurrecting_permission_prompts() {
    let legacy = r#"{"ff_speed":3,"show_wifi":true,"show_bluetooth":true,"show_integrations":true}"#;
    let dir = std::env::temp_dir().join(format!("kpa-status-opt-in-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(NAME), legacy).unwrap();
    let mut migrated = Settings::load(&dir);
    assert_eq!(migrated.ff_speed, 3);
    assert!(!migrated.show_wifi && !migrated.show_bluetooth && !migrated.show_integrations);
    assert!(migrated.status_opt_in_v2);
    migrated.change(14, true);
    migrated.save(&dir).unwrap();
    let restored = Settings::load(&dir);
    assert!(!restored.show_wifi && restored.show_bluetooth && !restored.show_integrations);
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn the_3_0_handhelds_take_their_lcd_shaders_once() {
    let dir = std::env::temp_dir().join(format!("slot-lcd-3-0-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A 3.0 beta's settings: no shader on the handhelds, a CRT one left
    // on the Game Gear by an older beta's list.
    fs::write(dir.join(NAME), r#"{"shader_gg":"zfastcrt","shader_ngp":"off","shader_ws":"off",
        "shader_lynx":"off","shader_pokemini":"off","blending_ws":"Off"}"#).unwrap();
    let mut s = Settings::load(&dir);
    assert_eq!((s.shader_gg, s.shader_ngp, s.shader_ws, s.shader_lynx, s.shader_pokemini),
        (Shader::Lcd3x, Shader::Lcd3x, Shader::Lcd3x, Shader::Lcd3x, Shader::Off));
    assert_eq!(s.blending_ws, Blending::Mix);
    // Off chosen afterwards stays Off.
    s.shader_ngp = Shader::Off;
    s.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir).shader_ngp, Shader::Off);
    // Each list: Simpletex for the LCDs, nothing but Off and Sharp
    // Bilinear for the Pokemon mini.
    assert!(Shader::LCD.contains(&Shader::Simpletex));
    let mut s = Settings::default();
    for _ in 0..3 { s.change(SHADER_POKEMINI_KEY, true); }
    assert!(Shader::POKEMINI.contains(&s.shader_pokemini));
    s.change(POKEMINI_FILTER_KEY, true);
    assert_eq!(pokemini_lcd_filter_option(s.pokemini_lcd_filter), "scanline");
    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn rc1_lcd_defaults_become_lcd3x_once() {
    let dir = std::env::temp_dir().join(format!("slot-lcd3x-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(NAME), r#"{"lcd_3_0":true,"shader_gg":"lcdgridv2","shader_ngp":"dot",
        "shader_ws":"lcd1x","shader_lynx":"lcdgridv2","shader_pokemini":"off"}"#).unwrap();
    let mut s = Settings::load(&dir);
    assert_eq!((s.shader_gg, s.shader_ngp, s.shader_ws, s.shader_lynx),
        (Shader::Lcd3x, Shader::Dot, Shader::Lcd3x, Shader::Lcd3x));
    // LCD Grid v2 chosen afterwards stays.
    s.shader_gg = Shader::LcdGridV2;
    s.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir).shader_gg, Shader::LcdGridV2);
    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn roundtrip_and_invalid_values() {
    let dir = std::env::temp_dir().join(format!("slot-konkr-dev14-{}", std::process::id()));
    // Already past the one-time 3:2 home overlay change.
    let mut s = Settings { home_bezel_three_two: true, gb_palette_twb64: true,
        gb_overlays_watomsk: true, simpletex_gba_colour: true, gbav_fsr: true,
        lcd_3_0: true, lcd3x_3_0: true, side_bars_3_0: true, defaults_3_2_1: true, ..Settings::default() };
    s.change(0, true); s.change(6, true); s.gb_palette = 47;
    s.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir), s);
    fs::write(dir.join(NAME), r#"{"ff_speed":99,"shader_gba":"simpletex","gb_palette":89}"#).unwrap();
    let s = Settings::load(&dir);
    assert_eq!(s.ff_speed, 2);
    assert_eq!(s.shader_gba, Shader::Off);
    assert_eq!(s.gb_palette, 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pokedaisy_games_start_from_sihams_values() {
    use slot_store::Platform::*;
    let mut s = Settings::first_install_defaults();
    s.shader_gb = Shader::Lcd3x;
    s.blending_gbc = Blending::Mix;
    s.colour_correction_gba = true;
    s.lcd_effect_gba = LcdEffect::Sunlight;
    for platform in [Gb, Gbc, Gba] { s.apply_pokedaisy_defaults(platform); }
    assert_eq!((s.shader_gb, s.shader_gbc, s.shader_gba), (Shader::Simpletex, Shader::Simpletex, Shader::Lcd3x));
    for platform in [Gb, Gbc, Gba] {
        assert_eq!(s.lcd_effect_for(platform), LcdEffect::Transparency);
        assert_eq!(s.blending_for(platform), Blending::Off);
        assert!(!s.colour_for(platform));
    }
    assert!(s.gb_palettes);
    assert_eq!(s.gb_palette, GB_PALETTE_TWB64_GAME_COM);
    // Another system is left as it is.
    let before = s.shader_nes;
    s.apply_pokedaisy_defaults(Nes);
    assert_eq!(s.shader_nes, before);
}

#[test]
fn the_old_gbc_green_default_moves_to_twb64_game_com_once() {
    let dir = std::env::temp_dir().join(format!("slot-konkr-twb64-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(NAME), r#"{"gb_palettes":true,"gb_palette":13}"#).unwrap();
    let mut s = Settings::load(&dir);
    assert_eq!(s.palette_name(), "TWB64 028 Game.com Ver.");
    assert!(s.gb_palette_twb64);
    // A palette picked afterwards, GBC Green included, is kept.
    s.gb_palette = 13;
    s.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir).gb_palette, 13);
    fs::write(dir.join(NAME), r#"{"gb_palettes":true,"gb_palette":2}"#).unwrap();
    assert_eq!(Settings::load(&dir).palette_name(), "GB Pocket");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn palette_row_rings_off_then_every_palette_then_off() {
    let mut s = Settings::default();
    assert!(!s.gb_palettes);
    assert!(s.change(3, true));
    assert!(s.gb_palettes && s.gb_palette == 0);
    assert!(s.change(3, false));
    assert!(!s.gb_palettes, "left from the first palette is OFF");
    assert!(s.change(3, false));
    assert_eq!((s.gb_palettes, s.gb_palette as usize), (true, GbPalette::COUNT - 1));
    assert_eq!(s.palette_label(), "TWB64 Game.com");
    assert!(s.change(3, true));
    assert!(!s.gb_palettes, "right from the last palette is OFF");
    s.change(3, true);
    s.change(3, true);
    assert_eq!(s.palette_name(), "DMG Green");
}

#[test]
fn each_bezel_row_offers_only_its_own_watomsk_overlays() {
    use slot_store::Platform;
    let mut s=Settings::default();
    for want in [Bezel::Gb,Bezel::Pocket,Bezel::None,Bezel::Default] {
        s.change(27,true);
        assert_eq!(s.bezel_gb,want);
    }
    for want in [Bezel::Color,Bezel::None,Bezel::Default] {
        s.change(26,true);
        assert_eq!(s.bezel_gbc,want);
    }
    assert_eq!(serde_json::to_string(&Bezel::Pocket).unwrap(),"\"pocket\"");
    // GBA: OFF, then the classic frame first (an old ON reads as it).
    s.change(25,true);
    assert_eq!(s.bezel_gba,Bezel::GbaClassic);
    s.change(25,false);
    assert_eq!(s.bezel_gba,Bezel::None);
    s.bezel_gba=Bezel::Default;
    assert_eq!(s.bezel_for(Platform::Gba),Bezel::GbaClassic);
    s.change(25,true);
    assert_eq!(s.bezel_gba,Bezel::Gba);
    // The home consoles start on their classic frame.
    assert_eq!(s.bezel_for(Platform::Md),Bezel::GenesisClassic);
    s.change(46,true);
    assert_eq!(s.bezel_md,Bezel::Genesis);
    s.change(44,false);
    assert_eq!(s.bezel_nes,Bezel::None);
    s.change(45,false);
    assert_eq!(s.bezel_snes,Bezel::None);
    for bezel in Bezel::list(Platform::Snes).iter().skip(1) {
        assert!(bezel.watomsk().is_some());
    }
    // Old settings files without the new fields keep the defaults.
    let old: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.bezel_nes,Bezel::Nes);
    // A grey overlay saved by an earlier beta reads as the black one.
    let grey: Settings = serde_json::from_str(
        r#"{"bezel_gb":"pocket_grey","bezel_gba":"gba_sp_grey","bezel_md":"mega_drive_grey","bezel_snes":"snes_gray_logo_alt_grey"}"#).unwrap();
    assert_eq!((grey.bezel_gb,grey.bezel_gba,grey.bezel_md,grey.bezel_snes),
        (Bezel::Pocket,Bezel::GbaSp,Bezel::MegaDrive,Bezel::SnesGrayLogoAlt));
}

#[test]
fn home_consoles_start_without_an_overlay_on_three_two_screens() {
    assert!(Device::is_three_two((960, 640)) && Device::is_three_two((1620, 1080)));
    assert!(!Device::is_three_two((1240, 1080)) && !Device::is_three_two((1920, 1080)));
    let konkr=Settings::first_install_defaults_for_device(Device::KONKR);
    assert_eq!((konkr.bezel_nes,konkr.bezel_snes,konkr.bezel_md),
        (Bezel::None,Bezel::None,Bezel::None));
    let rpc=Settings::first_install_defaults_for_device(Device::RPC);
    assert_eq!((rpc.bezel_nes,rpc.bezel_snes,rpc.bezel_md),
        (Bezel::Nes,Bezel::Snes,Bezel::GenesisClassic));
    // A beta's saved overlays go off once on 3:2; a later choice stays.
    let root=std::env::temp_dir().join(format!("slot-home-bezel-{}",std::process::id()));
    let _=fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(NAME), r#"{"bezel_nes":"nes","bezel_md":"genesis"}"#).unwrap();
    let mut s=Settings::load_for_device(&root, Device::KONKR);
    assert_eq!((s.bezel_nes,s.bezel_md),(Bezel::None,Bezel::None));
    // Another handheld reading the same file (no own values yet).
    let _ = fs::remove_file(root.join(DEVICE_NAME));
    assert_eq!(Settings::load_for_device(&root, Device::RPC).bezel_md,Bezel::Genesis);
    s.bezel_md=Bezel::MegaDrive;
    s.save(&root).unwrap();
    assert_eq!(Settings::load_for_device(&root, Device::KONKR).bezel_md,Bezel::MegaDrive);
    let _=fs::remove_dir_all(&root);
}

#[test]
fn a_gba_video_cart_has_its_own_screen() {
    let mut s = Settings::default();
    assert_eq!((s.shader_gbav, s.upscaler_gbav, s.colour_correction_gbav),
        (Shader::Lcd3x, Upscaler::Fsr, false));
    s.shader_gba = Shader::Dot;
    s.set_colour_for(slot_store::Platform::Gba, true);
    s.lcd_effect_gba = LcdEffect::Sunlight;
    s.blending_gba = Blending::Mix;
    let video = s.as_gba_video();
    assert_eq!(video.shader_gba, Shader::Lcd3x);
    assert!(!video.colour_for(slot_store::Platform::Gba));
    assert_eq!((video.lcd_effect_gba, video.blending_gba), (LcdEffect::Off, Blending::Off));
    let mut seen = vec![s.upscaler_gbav];
    for _ in 0..5 { assert!(s.change(70, true)); seen.push(s.upscaler_gbav); }
    assert_eq!(seen.first(), seen.last());
    assert!(s.change(70, false) && s.upscaler_gbav == Upscaler::Bilinear);
}

#[test]
fn old_settings_get_the_gba_video_defaults() {
    let dir = std::env::temp_dir().join(format!("slot-gbav-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(NAME), r#"{"shader_gba":"dot"}"#).unwrap();
    let s = Settings::load(&dir);
    assert_eq!((s.shader_gbav, s.upscaler_gbav), (Shader::Lcd3x, Upscaler::Fsr));
    // beta7's saved Anime4K Fast moves to FSR once; a later choice stays.
    fs::write(dir.join(NAME), r#"{"upscaler_gbav":"anime4kfast"}"#).unwrap();
    let mut s = Settings::load(&dir);
    assert_eq!(s.upscaler_gbav, Upscaler::Fsr);
    s.upscaler_gbav = Upscaler::Anime4k;
    s.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir).upscaler_gbav, Upscaler::Anime4k);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn playstation_settings_change_and_preserve_legacy_six_console_crt_arrays() {
    use slot_store::Platform;
    let dir = std::env::temp_dir().join(format!("slot-psx-settings-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    // Pre-PSX settings file with 6-element CRT arrays deserializes cleanly.
    fs::write(dir.join(NAME), r#"{"crt_vignette":[15,15,15,15,0,15],"crt_curvature":[0,0,0,0,0,0]}"#).unwrap();
    let mut s = Settings::load(&dir);
    assert_eq!(s.shader_for(Platform::Psx), Shader::ZfastCrt);
    assert_eq!(s.bezel_for(Platform::Psx), Bezel::None);
    assert_eq!(s.blending_for(Platform::Psx), Blending::Off);
    assert_eq!(Settings::home_shader_key(Platform::Psx), Some(SHADER_PSX_KEY));
    assert_eq!(Settings::shader_platform(SHADER_PSX_KEY), Some(Platform::Psx));
    assert_eq!(Settings::bezel_key(Platform::Psx), BEZEL_PSX_KEY);
    assert_eq!(Settings::bezel_platform(BEZEL_PSX_KEY), Some(Platform::Psx));
    assert_eq!(Settings::blending_key(Platform::Psx), BLENDING_PSX_KEY);
    assert_eq!(Settings::blending_platform(BLENDING_PSX_KEY), Some(Platform::Psx));
    assert_eq!(Settings::crt_key(Platform::Psx, false), Some(VIGNETTE_PSX_KEY));
    assert_eq!(Settings::crt_key(Platform::Psx, true), Some(CURVATURE_PSX_KEY));
    assert_eq!(Settings::crt_platform(VIGNETTE_PSX_KEY), Some((Platform::Psx, false)));
    assert_eq!(Settings::crt_platform(CURVATURE_PSX_KEY), Some((Platform::Psx, true)));
    assert!(s.change(SHADER_PSX_KEY, true));
    assert!(s.change(BLENDING_PSX_KEY, true));
    assert!(s.change(VIGNETTE_PSX_KEY, true));
    assert!(s.change(CURVATURE_PSX_KEY, true));
    s.save(&dir).unwrap();
    let loaded = Settings::load(&dir);
    assert_eq!(loaded.shader_for(Platform::Psx), s.shader_for(Platform::Psx));
    assert_eq!(loaded.blending_for(Platform::Psx), Blending::Mix);
    assert_eq!(loaded.crt_look(Platform::Psx, false), s.crt_look(Platform::Psx, false));
    assert_eq!(loaded.crt_look(Platform::Psx, true), s.crt_look(Platform::Psx, true));
    let _ = fs::remove_dir_all(&dir);
}
