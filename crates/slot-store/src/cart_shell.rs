#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Outline {
    Auto,
    Notched,
    Rounded,
    // NES, Super Nintendo and Mega Drive shells: the region's own mould or
    // a publisher's (Namco and Konami Famicom carts, Electronic Arts).
    Nes,
    Famicom,
    FamicomNamco,
    FamicomKonami,
    Snes,
    SnesUs,
    MegaDrive,
    MegaDriveJp,
    MegaDriveEa,
    // Mega Drive carts in other publishers' moulds (2026-11-10).
    MegaDriveAccolade,
    MegaDriveCodemasters,
    MegaDriveVr,
    MegaDriveSk,
    // The 3.0 systems' shells (3.0.0-cartes1 test shelf).
    NeoGeoPocket,
    WonderSwan,
    WonderSwanColor,
    GameGear,
    MasterSystem,
    Lynx,
    PokemonMini,
    // Per-game Master System and Game Gear shells (2026-11-20).
    MasterSystemJp,
    MasterSystemCard,
    GameGearCodemasters,
    /// slot.'s own PICO-8 cart.
    Pico8,
    /// The Neo Geo AES cart and the HuCard (3.2.0).
    NeoGeo,
    Pce,
    /// PlayStation 1 disc.
    Psx,
    /// slot.'s Android cart (3.5.0).
    Android,
}

impl Outline {
    pub const NAMES: [(Outline, &'static str); 31] = [
        (Outline::Auto, "auto"),
        (Outline::Notched, "notched"),
        (Outline::Rounded, "rounded"),
        (Outline::Nes, "nes"),
        (Outline::Famicom, "famicom"),
        (Outline::FamicomNamco, "famicom-namco"),
        (Outline::FamicomKonami, "famicom-konami"),
        (Outline::Snes, "snes"),
        (Outline::SnesUs, "snes-us"),
        (Outline::MegaDrive, "megadrive"),
        (Outline::MegaDriveJp, "megadrive-jp"),
        (Outline::MegaDriveEa, "megadrive-ea"),
        (Outline::MegaDriveAccolade, "megadrive-accolade"),
        (Outline::MegaDriveCodemasters, "megadrive-codemasters"),
        (Outline::MegaDriveVr, "megadrive-vr"),
        (Outline::MegaDriveSk, "megadrive-sk"),
        (Outline::NeoGeoPocket, "ngp"),
        (Outline::WonderSwan, "wonderswan"),
        (Outline::WonderSwanColor, "wonderswan-color"),
        (Outline::GameGear, "gamegear"),
        (Outline::MasterSystem, "mastersystem"),
        (Outline::Lynx, "lynx"),
        (Outline::PokemonMini, "pokemini"),
        (Outline::MasterSystemJp, "mastersystem-jp"),
        (Outline::MasterSystemCard, "mastersystem-card"),
        (Outline::GameGearCodemasters, "gamegear-codemasters"),
        (Outline::Pico8, "pico8"),
        (Outline::NeoGeo, "neogeo"),
        (Outline::Pce, "pce"),
        (Outline::Psx, "psx"),
        (Outline::Android, "android"),
    ];

    pub fn name(self) -> &'static str {
        Outline::NAMES.iter().find(|(o, _)| *o == self).map_or("auto", |(_, n)| n)
    }

    pub fn parse(name: &str) -> Option<Outline> {
        Outline::NAMES.iter().find(|(_, n)| *n == name).map(|(o, _)| *o)
    }

    /// The system whose carts this outline belongs to; None for auto.
    pub fn platform(self) -> Option<crate::Platform> {
        use crate::Platform;
        match self {
            Outline::Auto => None,
            Outline::Notched | Outline::Rounded => Some(Platform::Gb),
            Outline::Nes | Outline::Famicom | Outline::FamicomNamco | Outline::FamicomKonami => {
                Some(Platform::Nes)
            }
            Outline::Snes | Outline::SnesUs => Some(Platform::Snes),
            Outline::MegaDrive
            | Outline::MegaDriveJp
            | Outline::MegaDriveEa
            | Outline::MegaDriveAccolade
            | Outline::MegaDriveCodemasters
            | Outline::MegaDriveVr
            | Outline::MegaDriveSk => Some(Platform::Md),
            Outline::MasterSystem | Outline::MasterSystemJp | Outline::MasterSystemCard => Some(Platform::Sms),
            Outline::GameGear | Outline::GameGearCodemasters => Some(Platform::Gg),
            Outline::NeoGeoPocket => Some(Platform::Ngp),
            Outline::WonderSwan | Outline::WonderSwanColor => Some(Platform::Ws),
            Outline::Lynx => Some(Platform::Lynx),
            Outline::PokemonMini => Some(Platform::Pokemini),
            Outline::Pico8 => Some(Platform::Pico8),
            Outline::NeoGeo => Some(Platform::NeoGeo),
            Outline::Pce => Some(Platform::Pce),
            Outline::Psx => Some(Platform::Psx),
            Outline::Android => Some(Platform::Android),
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ShellFinish {
    Solid,
    Clear,
    /// Flecks on the system's own glitter plastic: clear on a Game Boy or
    /// a Game Boy Advance cart, opaque on a home console's (the gold Zelda).
    Glitter,
    /// Flecks on opaque plastic, on any system.
    SolidGlitter,
    /// Flecks on clear plastic, on any system.
    ClearGlitter,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct ShellChoice {
    pub outline: Outline,
    pub colour: [u8; 3],
    pub finish: ShellFinish,
}

impl ShellChoice {
    pub fn parse(value: &str) -> Option<ShellChoice> {
        let mut words = value.split_whitespace();
        let outline = Outline::parse(words.next()?)?;
        let hex = words.next()?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let colour = [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0));
        let finish = match words.next()? {
            "solid" => ShellFinish::Solid,
            "clear" => ShellFinish::Clear,
            "glitter" => ShellFinish::Glitter,
            "solid-glitter" => ShellFinish::SolidGlitter,
            "clear-glitter" => ShellFinish::ClearGlitter,
            _ => return None,
        };
        words.next().is_none().then_some(ShellChoice {
            outline,
            colour,
            finish,
        })
    }

    pub fn to_value(&self) -> String {
        let outline = self.outline.name();
        let finish = match self.finish {
            ShellFinish::Solid => "solid",
            ShellFinish::Clear => "clear",
            ShellFinish::Glitter => "glitter",
            ShellFinish::SolidGlitter => "solid-glitter",
            ShellFinish::ClearGlitter => "clear-glitter",
        };
        let [r, g, b] = self.colour;
        format!("{outline} {r:02x}{g:02x}{b:02x} {finish}")
    }
}
