use std::collections::HashMap;
use std::path::Path;

use crate::Platform;

pub const SELECTED_CORE_FILE: &str = "Config/selected_core.ini";
pub const DEFAULT_CORE_FILE: &str = "Config/default_core.ini";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Core {
    #[default]
    Mgba,
    Gpsp,
    Gambatte,
    Fceumm,
    Nestopia,
    Snes9x,
    Bsnes,
    GenesisPlusGx,
    Picodrive,
    // The 3.0 systems' cores, named on their boards.
    Neopop,
    Race,
    Gearsystem,
    Handy,
    BeetleLynx,
    BeetleCygne,
    PokeMini,
    /// PokeDaisy (mGBA with a companion), a third chip on the GB, GBC and
    /// GBA boards of the Pokemon games only (see `pokedaisy::plays`).
    PokeDaisy,
    /// fake-08, PICO-8's player (jtothebell/fake-08, MIT).
    Fake08,
    /// PICO-8's second socket: the player's own PICO-8 (the Raspberry Pi
    /// build in the BIOS folder) run by slot.'s own core, with Splore.
    Pico8,
    /// FinalBurn Neo built for the Neo Geo alone (its neogeo subset):
    /// the .zip sets.
    FbNeo,
    /// Geolith (BSD-3): the .neo files.
    Geolith,
    /// Beetle PCE FAST (Mednafen's pce_fast): PC Engine, TurboGrafx-16.
    BeetlePceFast,
    /// Beetle PCE (Mednafen's pce): the SuperGrafx too.
    BeetlePce,
    /// SwanStation (libretro fork of DuckStation): PlayStation 1.
    SwanStation,
    /// PCSX ReARMed (notaz / libretro): PlayStation 1 alternate core.
    PcsxRearmed,
    /// An Android game's own app (3.5.0): not a libretro core, never
    /// loaded; it only names the Android shelf's board.
    Android,
}

impl Core {
    pub const ALL: [Core; 26] = [
        Core::Mgba, Core::Gpsp, Core::Gambatte,
        Core::Fceumm, Core::Nestopia, Core::Snes9x, Core::Bsnes,
        Core::GenesisPlusGx, Core::Picodrive,
        Core::Neopop, Core::Race, Core::Gearsystem, Core::Handy, Core::BeetleLynx,
        Core::BeetleCygne, Core::PokeMini, Core::PokeDaisy, Core::Fake08, Core::Pico8,
        Core::FbNeo, Core::Geolith, Core::BeetlePceFast, Core::BeetlePce,
        Core::SwanStation, Core::PcsxRearmed, Core::Android,
    ];

    /// libretro's own core name: lib{as_str}_libretro.so, and the key
    /// written to the ini files.
    pub fn as_str(&self) -> &'static str {
        match self {
            Core::Mgba => "mgba",
            Core::Gpsp => "gpsp",
            Core::Gambatte => "gambatte",
            Core::Fceumm => "fceumm",
            Core::Nestopia => "nestopia",
            Core::Snes9x => "snes9x",
            Core::Bsnes => "bsnes",
            Core::GenesisPlusGx => "genesis_plus_gx",
            Core::Picodrive => "picodrive",
            Core::Neopop => "mednafen_ngp",
            Core::Race => "race",
            Core::Gearsystem => "gearsystem",
            Core::Handy => "handy",
            Core::BeetleLynx => "mednafen_lynx",
            Core::BeetleCygne => "mednafen_wswan",
            Core::PokeMini => "pokemini",
            Core::PokeDaisy => "pokedaisy",
            Core::Fake08 => "fake08",
            Core::Pico8 => "pico8",
            Core::FbNeo => "fbneo",
            Core::Geolith => "geolith",
            Core::BeetlePceFast => "mednafen_pce_fast",
            Core::BeetlePce => "mednafen_pce",
            Core::SwanStation => "swanstation",
            Core::PcsxRearmed => "pcsx_rearmed",
            Core::Android => "android",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// A home console core that plays Multiplayer like RetroArch netplay:
    /// one console on both devices, the second player on port 2. bsnes keeps
    /// its own save file and cannot hand a session to another device.
    pub fn netplay(self) -> bool {
        matches!(self, Core::Fceumm | Core::Nestopia | Core::Snes9x
            | Core::GenesisPlusGx | Core::Picodrive
            // 3.2.2: the Neo Geo's FinalBurn Neo (made for netplay) and the
            // PC Engine's two Beetle cores. 3.2.3: Geolith, whose libretro
            // core plays RetroArch's netplay too (docs.libretro.com).
            | Core::FbNeo | Core::Geolith | Core::BeetlePceFast | Core::BeetlePce)
    }

    /// The name RetroArch gives the core, also its save folder name.
    pub fn text(self) -> &'static str {
        match self {
            Core::Mgba => "mGBA",
            Core::Gpsp => "gpSP",
            Core::Gambatte => "Gambatte",
            Core::Fceumm => "FCEUmm",
            Core::Nestopia => "Nestopia",
            Core::Snes9x => "Snes9x",
            Core::Bsnes => "bsnes",
            Core::GenesisPlusGx => "Genesis Plus GX",
            Core::Picodrive => "PicoDrive",
            Core::Neopop => "Beetle NeoPop",
            Core::Race => "RACE",
            Core::Gearsystem => "Gearsystem",
            Core::Handy => "Handy",
            Core::BeetleLynx => "Beetle Lynx",
            Core::BeetleCygne => "Beetle WonderSwan",
            Core::PokeMini => "PokeMini",
            Core::PokeDaisy => "PokeDaisy",
            Core::Fake08 => "fake-08",
            Core::Pico8 => "PICO-8",
            // RetroArch's full FinalBurn Neo: its save folder, though this
            // build calls itself "FinalBurn Neo (neogeo subset)".
            Core::FbNeo => "FinalBurn Neo",
            Core::Geolith => "Geolith",
            Core::BeetlePceFast => "Beetle PCE Fast",
            Core::BeetlePce => "Beetle PCE",
            Core::SwanStation => "SwanStation",
            Core::PcsxRearmed => "PCSX ReARMed",
            Core::Android => "Android",
        }
    }

    /// The name printed on the board's chip: FinalBurn Neo's short one, as
    /// the Neo Geo board showed it (Siham 2026-11-27).
    pub fn chip_text(self) -> &'static str {
        match self {
            Core::FbNeo => "FBNeo",
            other => other.text(),
        }
    }

    pub fn parse(s: &str) -> Option<Core> {
        let s = s.trim();
        Core::ALL.into_iter().find(|core| s.eq_ignore_ascii_case(core.as_str()))
    }

    pub fn runs(self, platform: Platform) -> bool {
        self == Core::primary_for(platform) || self == Core::alternate_for(platform)
            || (self == Core::PokeDaisy && Core::pokedaisy_system(platform))
    }

    /// The systems whose Pokemon games PokeDaisy plays: GB, GBC and GBA.
    pub fn pokedaisy_system(platform: Platform) -> bool {
        matches!(platform, Platform::Gb | Platform::Gbc | Platform::Gba)
    }

    /// A core a whole system can run on by default. PokeDaisy is chosen
    /// cart by cart, for the games it knows, never for a system.
    pub fn system_wide(self) -> bool {
        self != Core::PokeDaisy
    }

    /// The first socket on the board, and the system's default core.
    pub fn primary_for(platform: Platform) -> Core {
        platform.system().cores[0]
    }

    /// The second socket on the board: gpSP for GBA, Gambatte for GB/GBC,
    /// Nestopia for NES, bsnes for SNES, PicoDrive for Mega Drive.
    pub fn alternate_for(platform: Platform) -> Core {
        platform.system().cores[1]
    }

    /// Which of the board's sockets this core sits in: PokeDaisy has the
    /// third, on the Pokemon games' boards.
    pub fn socket(self) -> usize {
        match self {
            Core::Mgba | Core::Fceumm | Core::Snes9x | Core::GenesisPlusGx
            | Core::Neopop | Core::Handy | Core::BeetleCygne | Core::PokeMini | Core::Fake08
            | Core::FbNeo | Core::BeetlePceFast | Core::SwanStation | Core::Android => 0,
            Core::Gpsp | Core::Gambatte | Core::Nestopia | Core::Bsnes | Core::Picodrive
            | Core::Race | Core::Gearsystem | Core::BeetleLynx | Core::Pico8
            | Core::Geolith | Core::BeetlePce | Core::PcsxRearmed => 1,
            Core::PokeDaisy => 2,
        }
    }

    pub fn default_for(platform: Platform) -> Core {
        Core::primary_for(platform)
    }

    /// The core a cart's file imposes, whatever was picked: a Neo Geo
    /// .zip set is FinalBurn Neo's and a .neo file Geolith's (neither plays
    /// the other's), a SuperGrafx .sgx Beetle PCE's (Beetle PCE FAST has
    /// no SuperGrafx). `ext` is the cart's extension, any case.
    pub fn imposed_by(platform: Platform, ext: &str) -> Option<Core> {
        let ext = ext.to_ascii_lowercase();
        match (platform, ext.as_str()) {
            (Platform::NeoGeo, "zip") => Some(Core::FbNeo),
            (Platform::NeoGeo, "neo") => Some(Core::Geolith),
            (Platform::Pce, "sgx") => Some(Core::BeetlePce),
            _ => None,
        }
    }
}

pub fn read_selected_cores(root: &Path) -> HashMap<String, Core> {
    crate::ini::read(root, SELECTED_CORE_FILE)
        .into_iter()
        .filter_map(|(stem, name)| Core::parse(&name).map(|core| (stem, core)))
        .collect()
}

pub fn core_for(root: &Path, stem: &str) -> Core {
    crate::ini::value(root, SELECTED_CORE_FILE, stem)
        .as_deref()
        .and_then(Core::parse)
        .unwrap_or_default()
}

pub fn core_for_platform(root: &Path, stem: &str, platform: Platform) -> Core {
    crate::ini::value(root, SELECTED_CORE_FILE, stem)
        .as_deref()
        .and_then(Core::parse)
        .filter(|core| core.runs(platform))
        .unwrap_or_else(|| default_core(root, platform))
}

/// The system's key in default_core.ini: its folder name in lower case.
fn default_key(platform: Platform) -> String {
    platform.dir_name().to_ascii_lowercase()
}

/// The core a system's carts run on unless a cart was given the other one.
pub fn default_core(root: &Path, platform: Platform) -> Core {
    crate::ini::value(root, DEFAULT_CORE_FILE, &default_key(platform))
        .as_deref()
        .and_then(Core::parse)
        .filter(|core| core.runs(platform) && core.system_wide())
        .unwrap_or_else(|| Core::default_for(platform))
}

pub fn write_default_core(root: &Path, platform: Platform, core: Core) -> std::io::Result<()> {
    // Before default cores existed every confirmed pick was written down,
    // mGBA included. Those mGBA lines only meant "the default": drop them
    // once so those carts follow the new default too.
    if !root.join(DEFAULT_CORE_FILE).exists() {
        for (stem, _) in read_selected_cores(root)
            .into_iter()
            .filter(|(_, core)| *core == Core::Mgba)
        {
            crate::ini::write_entry(root, SELECTED_CORE_FILE, &stem, None)?;
        }
    }
    crate::ini::write(root, DEFAULT_CORE_FILE, &default_key(platform), core.as_str())
}

/// A cart's pick from the board: only a core other than the system's
/// default is written down, so the cart keeps following the default.
pub fn choose_core(root: &Path, stem: &str, platform: Platform, core: Core) -> std::io::Result<()> {
    let value = (core != default_core(root, platform)).then(|| core.as_str());
    crate::ini::write_entry(root, SELECTED_CORE_FILE, stem, value)
}

pub fn write_selected_core(root: &Path, stem: &str, core: Core) -> std::io::Result<()> {
    crate::ini::write(root, SELECTED_CORE_FILE, stem, core.as_str())
}
