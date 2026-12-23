use slot_store::Platform;

#[test]
fn every_platform_has_a_directory() {
    let names: Vec<&str> = Platform::ALL.iter().map(|p| p.dir_name()).collect();
    assert_eq!(names, vec!["GBA", "GB", "GBC", "NES", "SNES", "MD", "SMS", "GG", "NGP", "WS", "LYNX", "POKEMINI", "PICO8", "NEOGEO", "PCE", "PSX", "ANDROID"]);
}

#[test]
fn every_platform_is_a_shelf_of_its_own() {
    assert_eq!(Platform::ALL, [Platform::Gba, Platform::Gb, Platform::Gbc,
        Platform::Nes, Platform::Snes, Platform::Md, Platform::Sms, Platform::Gg,
        Platform::Ngp, Platform::Ws, Platform::Lynx, Platform::Pokemini, Platform::Pico8,
        Platform::NeoGeo, Platform::Pce, Platform::Psx, Platform::Android]);
    for (i, p) in Platform::ALL.iter().enumerate() {
        assert!(
            !Platform::ALL[..i].contains(p),
            "{p:?} is named twice in the ring, so two shelves would hold one platform"
        );
    }
}

#[test]
fn each_platform_takes_only_its_own_extensions() {
    assert!(Platform::Gba.accepts(std::path::Path::new("Metroid Fusion.gba")));
    assert!(!Platform::Gba.accepts(std::path::Path::new("Tetris.gb")));
    assert!(Platform::Gb.accepts(std::path::Path::new("Tetris.gb")));
    assert!(Platform::Gb.accepts(std::path::Path::new("Tetris.gbc")));
    assert!(!Platform::Gb.accepts(std::path::Path::new("Metroid Fusion.gba")));
    assert!(Platform::Gba.accepts(std::path::Path::new("Shrek.GBA")));
    assert!(Platform::Nes.accepts(std::path::Path::new("Zelda.nes")));
    assert!(Platform::Nes.accepts(std::path::Path::new("Mario.fc")));
    assert!(Platform::Snes.accepts(std::path::Path::new("Super Metroid.sfc")));
    assert!(Platform::Snes.accepts(std::path::Path::new("Super Metroid.SMC")));
    assert!(Platform::Md.accepts(std::path::Path::new("Sonic.md")));
    assert!(Platform::Md.accepts(std::path::Path::new("Sonic.gen")));
    assert!(!Platform::Snes.accepts(std::path::Path::new("Zelda.nes")));
    assert!(Platform::Sms.accepts(std::path::Path::new("Alex Kidd.sms")));
    assert!(Platform::Gg.accepts(std::path::Path::new("Columns.GG")));
    assert!(!Platform::Gg.accepts(std::path::Path::new("Alex Kidd.sms")));
    assert!(Platform::Ngp.accepts(std::path::Path::new("Metal Slug.ngc")));
    assert!(Platform::Ws.accepts(std::path::Path::new("Final Fantasy.wsc")));
    assert!(!Platform::Ws.accepts(std::path::Path::new("Metal Slug.ngp")));
    assert!(Platform::Lynx.accepts(std::path::Path::new("California Games.lnx")));
    assert!(Platform::Pokemini.accepts(std::path::Path::new("Pokemon Pinball mini.min")));
    assert!(Platform::Pico8.accepts(std::path::Path::new("Celeste.p8.png")));
    assert!(Platform::Pico8.accepts(std::path::Path::new("Jelpi.P8")));
    assert!(!Platform::Pico8.accepts(std::path::Path::new("cover.png")));
    assert_eq!(slot_store::cart_stem("Celeste Classic 2.P8.PNG"), "Celeste Classic 2");
    assert_eq!(slot_store::cart_stem("Sonic (USA).md"), "Sonic (USA)");
    // A Neo Geo set is its .zip; the BIOS sets beside the games are not carts.
    assert!(Platform::NeoGeo.accepts(std::path::Path::new("mslugx.zip")));
    assert!(Platform::NeoGeo.accepts(std::path::Path::new("Metal Slug X.neo")));
    assert!(!Platform::NeoGeo.accepts(std::path::Path::new("neogeo.zip")));
    assert!(!Platform::NeoGeo.accepts(std::path::Path::new("AES.ZIP")));
    assert!(Platform::Pce.accepts(std::path::Path::new("Bonk's Adventure (USA).pce")));
    assert!(Platform::Pce.accepts(std::path::Path::new("Daimakaimura (Japan).sgx")));
    assert!(!Platform::Pce.accepts(std::path::Path::new("mslugx.zip")));
    assert!(Platform::Psx.accepts(std::path::Path::new("Metal Gear Solid (USA) (Disc 1).chd")));
    assert!(Platform::Psx.accepts(std::path::Path::new("Final Fantasy VII (USA).m3u")));
    assert!(Platform::Psx.accepts(std::path::Path::new("Castlevania.PBP")));
    assert!(Platform::Psx.accepts(std::path::Path::new("Ridge Racer.cue")));
    assert!(Platform::Psx.accepts(std::path::Path::new("Crash Bandicoot.iso")));
    assert!(!Platform::Psx.accepts(std::path::Path::new("Metroid Fusion.gba")));
}

#[test]
fn only_the_game_boys_draw_into_the_canvas() {
    assert!(Platform::Gba.handheld() && Platform::Gb.handheld() && Platform::Gbc.handheld());
    assert!(!Platform::Nes.handheld() && !Platform::Snes.handheld() && !Platform::Md.handheld());
    assert!(!Platform::Sms.handheld() && !Platform::Gg.handheld());
    assert!(!Platform::Ngp.handheld() && !Platform::Ws.handheld());
    assert!(!Platform::Lynx.handheld() && !Platform::Pokemini.handheld() && !Platform::Pico8.handheld());
    assert!(!Platform::NeoGeo.handheld() && !Platform::Pce.handheld() && !Platform::Psx.handheld());
    for p in Platform::ALL {
        assert_eq!(Platform::parse(p.dir_name()), Some(p));
    }
}

#[test]
fn android_takes_no_file_and_is_its_apps_alone() {
    for name in ["Game.apk", "Game.zip", "Game.gba", "android"] {
        assert!(!Platform::Android.accepts(std::path::Path::new(name)), "{name}");
    }
    assert!(Platform::Android.external());
    assert!(Platform::ALL.iter().filter(|p| p.external()).eq([Platform::Android].iter()));
    assert_eq!(Platform::EMULATED.len() + 1, Platform::ALL.len());
    assert!(!Platform::EMULATED.contains(&Platform::Android));
}
