//! Every system slot. plays, in one table: what the shelf, the scanner,
//! RomM, RetroAchievements, ScreenScraper and the core boards need to know.
//! A new system is one more row here (and in the Android app's
//! `Systems.TABLE`, which `tests/systems.rs` keeps identical).

use crate::{Core, Platform};

#[derive(Debug, PartialEq, Eq)]
pub struct System {
    pub platform: Platform,
    /// The shelf and Settings page title.
    pub name: &'static str,
    /// The shelf key the Android side passes ("GBA", "MD"...), also the
    /// system's folder in slot.'s own files (CustomCheats/GBA...).
    pub dir: &'static str,
    /// Cartridge file extensions, lower case, without the .zip container.
    pub extensions: &'static [&'static str],
    /// ES-DE ROM folder names: an existing one is used, else the first is
    /// made (RomM downloads).
    pub folders: &'static [&'static str],
    /// RomM's platform slugs (IGDB's) for this system.
    pub romm: &'static [&'static str],
    /// RetroAchievements console id.
    pub retroachievements: u32,
    /// ScreenScraper system id (labels).
    pub screenscraper: u32,
    /// The board's two sockets: the default core first.
    pub cores: [Core; 2],
    /// The usual picture the core hands over.
    pub picture: (u32, u32),
    /// The Game Boy family draws into the fixed 240x160 canvas.
    pub handheld: bool,
}

pub const SYSTEMS: [System; 17] = [
    System {
        platform: Platform::Gba, name: "Game Boy Advance", dir: "GBA",
        extensions: &["gba"], folders: &["gba"], romm: &["gba"],
        retroachievements: 5, screenscraper: 12,
        cores: [Core::Mgba, Core::Gpsp], picture: (240, 160), handheld: true,
    },
    System {
        platform: Platform::Gb, name: "Game Boy", dir: "GB",
        extensions: &["gb", "gbc"], folders: &["gb"], romm: &["gb"],
        retroachievements: 4, screenscraper: 9,
        cores: [Core::Mgba, Core::Gambatte], picture: (160, 144), handheld: true,
    },
    System {
        platform: Platform::Gbc, name: "Game Boy Color", dir: "GBC",
        extensions: &["gb", "gbc"], folders: &["gbc"], romm: &["gbc"],
        retroachievements: 6, screenscraper: 10,
        cores: [Core::Mgba, Core::Gambatte], picture: (160, 144), handheld: true,
    },
    System {
        platform: Platform::Nes, name: "NES", dir: "NES",
        extensions: &["nes", "fc", "unf", "unif"], folders: &["nes", "famicom"],
        romm: &["nes", "famicom"],
        retroachievements: 7, screenscraper: 3,
        cores: [Core::Fceumm, Core::Nestopia], picture: (256, 240), handheld: false,
    },
    System {
        platform: Platform::Snes, name: "Super Nintendo", dir: "SNES",
        extensions: &["sfc", "smc"], folders: &["snes", "sfc", "snesna"],
        romm: &["snes", "sfam"],
        retroachievements: 3, screenscraper: 4,
        cores: [Core::Snes9x, Core::Bsnes], picture: (256, 224), handheld: false,
    },
    System {
        // .bin is also used by other systems: Android only files a .bin
        // here when its header says SEGA.
        platform: Platform::Md, name: "Mega Drive", dir: "MD",
        extensions: &["md", "gen", "smd", "bin"], folders: &["megadrive", "genesis", "megadrivejp"],
        romm: &["genesis", "megadrive", "genesis-slash-megadrive", "sega-mega-drive"],
        retroachievements: 1, screenscraper: 1,
        cores: [Core::GenesisPlusGx, Core::Picodrive], picture: (320, 224), handheld: false,
    },
    System {
        platform: Platform::Sms, name: "Master System", dir: "SMS",
        extensions: &["sms"], folders: &["mastersystem"],
        romm: &["sms", "mastersystem", "master-system"],
        retroachievements: 11, screenscraper: 2,
        cores: [Core::GenesisPlusGx, Core::Gearsystem], picture: (256, 192), handheld: false,
    },
    System {
        platform: Platform::Gg, name: "Game Gear", dir: "GG",
        extensions: &["gg"], folders: &["gamegear"],
        romm: &["gamegear"],
        retroachievements: 15, screenscraper: 21,
        cores: [Core::GenesisPlusGx, Core::Gearsystem], picture: (160, 144), handheld: false,
    },
    // One shelf for both Neo Geo Pockets; their labels keep ScreenScraper's
    // two systems (NGP 25, NGPC 82).
    System {
        platform: Platform::Ngp, name: "Neo Geo Pocket", dir: "NGP",
        extensions: &["ngp", "ngc", "ngpc"], folders: &["ngp", "ngpc"],
        romm: &["neo-geo-pocket", "neo-geo-pocket-color", "ngp", "ngpc"],
        retroachievements: 14, screenscraper: 25,
        cores: [Core::Neopop, Core::Race], picture: (160, 152), handheld: false,
    },
    // One shelf for both WonderSwans (WS 45, WSC 46 on ScreenScraper).
    // Beetle Cygne is their only core: both sockets hold it.
    System {
        platform: Platform::Ws, name: "WonderSwan", dir: "WS",
        extensions: &["ws", "wsc"], folders: &["wonderswan", "wonderswancolor"],
        romm: &["wonderswan", "wonderswan-color"],
        retroachievements: 53, screenscraper: 45,
        cores: [Core::BeetleCygne, Core::BeetleCygne], picture: (224, 144), handheld: false,
    },
    // Handy runs without the boot ROM; Beetle Lynx needs lynxboot.img.
    System {
        platform: Platform::Lynx, name: "Lynx", dir: "LYNX",
        extensions: &["lnx", "lyx"], folders: &["atarilynx", "lynx"],
        romm: &["lynx", "atari-lynx", "atarilynx"],
        retroachievements: 13, screenscraper: 28,
        cores: [Core::Handy, Core::BeetleLynx], picture: (160, 102), handheld: false,
    },
    // PokeMini is its only core: both sockets hold it.
    System {
        platform: Platform::Pokemini, name: "Pokemon mini", dir: "POKEMINI",
        extensions: &["min"], folders: &["pokemini"],
        romm: &["pokemon-mini", "pokemini"],
        retroachievements: 24, screenscraper: 211,
        cores: [Core::PokeMini, Core::PokeMini], picture: (96, 64), handheld: false,
    },
    // fake-08 is its only core for now: both sockets hold it. No
    // RetroAchievements set exists for PICO-8 (0).
    System {
        platform: Platform::Pico8, name: "PICO-8", dir: "PICO8",
        extensions: &["p8", "png"], folders: &["pico8", "pico-8"],
        romm: &["pico-8", "pico", "pico8"],
        retroachievements: 0, screenscraper: 234,
        cores: [Core::Fake08, Core::Pico8], picture: (128, 128), handheld: false,
    },
    // The file decides the core: a .zip set is FinalBurn Neo's (it reads
    // the game by the set's name), a .neo file Geolith's. RetroAchievements
    // files the Neo Geo under Arcade (27), FinalBurn Neo's sets only.
    // ScreenScraper's Neo-Geo is 142.
    System {
        platform: Platform::NeoGeo, name: "Neo Geo", dir: "NEOGEO",
        extensions: &["zip", "neo"], folders: &["neogeo"],
        romm: &["neogeoaes", "neogeomvs", "neo-geo", "neogeo"],
        retroachievements: 27, screenscraper: 142,
        cores: [Core::FbNeo, Core::Geolith], picture: (320, 224), handheld: false,
    },
    // PC Engine, TurboGrafx-16 and SuperGrafx on one shelf. Beetle PCE
    // FAST doesn't play the SuperGrafx: a .sgx always goes to Beetle PCE.
    // ScreenScraper: PC Engine 31 (SuperGrafx 105).
    System {
        platform: Platform::Pce, name: "PC Engine", dir: "PCE",
        extensions: &["pce", "sgx"], folders: &["pcengine", "tg16", "supergrafx"],
        romm: &["turbografx16--1", "pc-engine", "pcengine", "tg16", "supergrafx"],
        retroachievements: 8, screenscraper: 31,
        cores: [Core::BeetlePceFast, Core::BeetlePce], picture: (256, 224), handheld: false,
    },
    // PlayStation 1 (PSX): SwanStation (primary, Software mode) and PCSX
    // ReARMed (alternate, ARM64 dynarec + NEON software GPU).
    // RetroAchievements console ID 12; ScreenScraper 57.
    System {
        platform: Platform::Psx, name: "PlayStation", dir: "PSX",
        extensions: &["chd", "pbp", "cue", "iso", "m3u"],
        folders: &["psx", "ps1", "playstation"],
        romm: &["psx", "ps1", "playstation", "sony-playstation"],
        retroachievements: 12, screenscraper: 57,
        cores: [Core::SwanStation, Core::PcsxRearmed], picture: (320, 240), handheld: false,
    },
    // The installed Android games (3.5.0): their own apps play them. No
    // files, folders, RomM, RetroAchievements or ScreenScraper; Core::Android
    // only fills the board's sockets, nothing loads it.
    System {
        platform: Platform::Android, name: "Android", dir: "ANDROID",
        extensions: &[], folders: &[], romm: &[],
        retroachievements: 0, screenscraper: 0,
        cores: [Core::Android, Core::Android], picture: (0, 0), handheld: false,
    },
];

impl Platform {
    /// This system's row of SYSTEMS.
    pub fn system(self) -> &'static System {
        &SYSTEMS[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_row_per_platform_in_order() {
        assert_eq!(SYSTEMS.len(), Platform::ALL.len());
        for (row, platform) in SYSTEMS.iter().zip(Platform::ALL) {
            assert_eq!(row.platform, platform);
        }
    }
}
