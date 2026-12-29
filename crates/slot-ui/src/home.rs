//! NES / Famicom, Super Nintendo and Mega Drive carts: every mould at the
//! Game Boy pak's width (312), its height following the real shell. The art
//! comes from `assets/home/`, made by the nes-megadrive tools from Siham's
//! support-2D captures and PCB photos: a neutral grey shell the game's colour
//! is blended onto (as the GB/GBA shells), its back shell, the board with or
//! without its battery, and the big chip the core names sit on.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use slot_store::{Cart, Core, Outline, Platform, ShellChoice, ShellFinish};

pub use crate::home_art::*;
#[cfg(test)]
use crate::home_art::{KILLER_INSTINCT, ZELDA_GOLD};

use crate::art::decode_png_bytes;
use crate::density::{self, px};

impl HomeMould {
    pub fn platform(self) -> Platform {
        match self {
            HomeMould::Nes | HomeMould::Famicom | HomeMould::FamicomNamco | HomeMould::FamicomKonami => {
                Platform::Nes
            }
            HomeMould::Snes | HomeMould::SnesUs => Platform::Snes,
            HomeMould::MegaDrive
            | HomeMould::MegaDriveJp
            | HomeMould::MegaDriveEa
            | HomeMould::MegaDriveAccolade
            | HomeMould::MegaDriveCodemasters
            | HomeMould::MegaDriveVr
            | HomeMould::MegaDriveSk => Platform::Md,
            HomeMould::MasterSystem | HomeMould::MasterSystemJp | HomeMould::MasterSystemCard => Platform::Sms,
            HomeMould::GameGear | HomeMould::GameGearCodemasters => Platform::Gg,
            HomeMould::NeoGeoPocket => Platform::Ngp,
            HomeMould::WonderSwan | HomeMould::WonderSwanColor => Platform::Ws,
            HomeMould::Lynx => Platform::Lynx,
            HomeMould::PokemonMini => Platform::Pokemini,
            HomeMould::Pico8 => Platform::Pico8,
            HomeMould::NeoGeo => Platform::NeoGeo,
            HomeMould::Pce => Platform::Pce,
            HomeMould::Psx => Platform::Psx,
            HomeMould::Android => Platform::Android,
        }
    }

    /// The two cores on a 3.0 system's board (None for the systems slot.
    /// plays, whose cores follow the platform, and for the one-core ones).
    pub fn preview_cores(self) -> Option<[Core; 2]> {
        match self {
            HomeMould::Lynx => Some([Core::Handy, Core::BeetleLynx]),
            _ => None,
        }
    }

    /// The shell a system's carts get when nothing picks another.
    pub fn default_for(platform: Platform) -> Option<HomeMould> {
        match platform {
            Platform::Nes => Some(HomeMould::Nes),
            Platform::Snes => Some(HomeMould::Snes),
            Platform::Md => Some(HomeMould::MegaDrive),
            Platform::Sms => Some(HomeMould::MasterSystem),
            Platform::Gg => Some(HomeMould::GameGear),
            Platform::Ngp => Some(HomeMould::NeoGeoPocket),
            Platform::Ws => Some(HomeMould::WonderSwan),
            Platform::Lynx => Some(HomeMould::Lynx),
            Platform::Pokemini => Some(HomeMould::PokemonMini),
            Platform::Pico8 => Some(HomeMould::Pico8),
            Platform::NeoGeo => Some(HomeMould::NeoGeo),
            Platform::Pce => Some(HomeMould::Pce),
            Platform::Psx => Some(HomeMould::Psx),
            Platform::Android => Some(HomeMould::Android),
            Platform::Gba | Platform::Gb | Platform::Gbc => None,
        }
    }

    pub fn outline(self) -> Outline {
        match self {
            HomeMould::Nes => Outline::Nes,
            HomeMould::Famicom => Outline::Famicom,
            HomeMould::FamicomNamco => Outline::FamicomNamco,
            HomeMould::FamicomKonami => Outline::FamicomKonami,
            HomeMould::Snes => Outline::Snes,
            HomeMould::SnesUs => Outline::SnesUs,
            HomeMould::MegaDrive => Outline::MegaDrive,
            HomeMould::MegaDriveJp => Outline::MegaDriveJp,
            HomeMould::MegaDriveEa => Outline::MegaDriveEa,
            HomeMould::MegaDriveAccolade => Outline::MegaDriveAccolade,
            HomeMould::MegaDriveCodemasters => Outline::MegaDriveCodemasters,
            HomeMould::MegaDriveVr => Outline::MegaDriveVr,
            HomeMould::MegaDriveSk => Outline::MegaDriveSk,
            HomeMould::NeoGeoPocket => Outline::NeoGeoPocket,
            HomeMould::WonderSwan => Outline::WonderSwan,
            HomeMould::WonderSwanColor => Outline::WonderSwanColor,
            HomeMould::GameGear => Outline::GameGear,
            HomeMould::MasterSystem => Outline::MasterSystem,
            HomeMould::Lynx => Outline::Lynx,
            HomeMould::PokemonMini => Outline::PokemonMini,
            HomeMould::MasterSystemJp => Outline::MasterSystemJp,
            HomeMould::MasterSystemCard => Outline::MasterSystemCard,
            HomeMould::GameGearCodemasters => Outline::GameGearCodemasters,
            HomeMould::Pico8 => Outline::Pico8,
            HomeMould::NeoGeo => Outline::NeoGeo,
            HomeMould::Pce => Outline::Pce,
            HomeMould::Psx => Outline::Psx,
            HomeMould::Android => Outline::Android,
        }
    }

    pub fn of_outline(outline: Outline) -> Option<HomeMould> {
        HomeMould::ALL.into_iter().find(|m| m.outline() == outline)
    }
}

/// The mould a home console cart is drawn with: the one its shell names
/// when it belongs to that system, else the system's own.
pub fn home_mould_of(cart: &Cart) -> Option<HomeMould> {
    let default = HomeMould::default_for(cart.platform)?;
    Some(
        cart.shell
            .and_then(|choice| HomeMould::of_outline(choice.outline))
            .filter(|m| m.platform() == cart.platform && (!m.is_preview() || is_test_cart(cart)))
            .unwrap_or(default),
    )
}

/// The scheme of the 3.0 test shelf's carts: no ROM behind them.
pub const TEST_CART_SCHEME: &str = "slot-test-3.0:";

/// A cart of the 3.0 test shelf (3.0.0-cartes1): it goes in and out of the
/// slot and opens, but no core is ever started for it.
pub fn is_test_cart(cart: &Cart) -> bool {
    cart.rom.to_string_lossy().starts_with(TEST_CART_SCHEME)
}

/// The two cores a cart's board names: a 3.0 test cart's own, else its
/// system's.
pub fn board_cores(cart: &Cart) -> [Core; 2] {
    home_mould_of(cart)
        .filter(|_| is_test_cart(cart))
        .and_then(HomeMould::preview_cores)
        .unwrap_or([Core::primary_for(cart.platform), Core::alternate_for(cart.platform)])
}

/// Whether the cart opens onto its board: not a one-core 3.0 system.
pub fn cart_opens(cart: &Cart) -> bool {
    !home_mould_of(cart).is_some_and(|m| m.art().single_core)
}

fn decoded(bytes: &'static [u8], w: u32, h: u32) -> Vec<u8> {
    let (rgba, sw, sh) = decode_png_bytes(bytes).expect("a home cart png decodes");
    if (sw, sh) == (w, h) {
        rgba
    } else {
        crate::native_assets::resample(&rgba, sw, sh, w, h)
    }
}

/// The neutral front shell at its logical size.
pub(crate) fn neutral(m: HomeMould) -> &'static [u8] {
    static CACHE: [OnceLock<Vec<u8>>; HomeMould::ALL.len()] = [const { OnceLock::new() }; HomeMould::ALL.len()];
    CACHE[m.index()].get_or_init(|| {
        let (w, h) = m.size();
        decoded(m.art().neutral, w, h)
    })
}

/// The publisher's decal at panel density, from its master.
pub(crate) fn dense_decal(m: HomeMould) -> Option<Arc<Vec<u8>>> {
    let (w, h) = m.size();
    Some(crate::bitmaps::dense_png(m.art().decal?, w, h))
}

/// The outline at 1x: the neutral shell's own alpha.
pub(crate) fn mask(m: HomeMould) -> &'static [u8] {
    static CACHE: [OnceLock<Vec<u8>>; HomeMould::ALL.len()] = [const { OnceLock::new() }; HomeMould::ALL.len()];
    CACHE[m.index()].get_or_init(|| match m.art().silhouette {
        Some(png) => {
            let (w, h) = m.size();
            decoded(png, w, h).iter().skip(3).step_by(4).copied().collect()
        }
        None => crate::home_material::clean_outline(m, m.size().0, m.size().1)
            .unwrap_or_else(|| neutral(m).iter().skip(3).step_by(4).copied().collect()),
    })
}

/// The front that lifts off an opened cart, at panel density, one byte a
/// texel, where the mould has its own (see `MouldArt::lid`).
pub(crate) fn dense_lid(m: HomeMould) -> Option<Arc<Vec<u8>>> {
    let (w, h) = m.size();
    let rgba = crate::bitmaps::dense_png(m.art().lid?, w, h);
    Some(Arc::new(rgba.iter().skip(3).step_by(4).copied().collect()))
}

/// A clear shell's opacity at panel density, one byte a texel, where the
/// mould has its own (see `MouldArt::opacity`).
pub(crate) fn dense_opacity(m: HomeMould) -> Option<Arc<Vec<u8>>> {
    let (w, h) = m.size();
    let rgba = crate::bitmaps::dense_png(m.art().opacity?, w, h);
    Some(Arc::new(rgba.iter().step_by(4).copied().collect()))
}

/// The outline at panel density.
pub(crate) fn dense_mask(m: HomeMould) -> Arc<Vec<u8>> {
    type Cache = Mutex<HashMap<(HomeMould, u32), Arc<Vec<u8>>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = (m, density::scale().to_bits());
    let mut cache = CACHE.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(key)
        .or_insert_with(|| {
            let big = match m.art().silhouette {
                Some(png) => {
                    let (w, h) = m.size();
                    crate::bitmaps::dense_png(png, w, h)
                }
                None => crate::bitmaps::dense_shell(crate::bitmaps::Mould::Home(m), false),
            };
            Arc::new(big.iter().skip(3).step_by(4).copied().collect())
        })
        .clone()
}

/// The board at panel density, with its battery or only the bare pads.
pub(crate) fn board_rgba(m: HomeMould, battery: bool) -> Vec<u8> {
    let art = m.art();
    let bytes = if battery { art.board_battery.unwrap_or(art.board) } else { art.board };
    let (w, h) = m.size();
    let (rgba, sw, sh) = decode_png_bytes(bytes).expect("a home board png decodes");
    debug_assert_eq!((sw, sh), (w * BOARD_K, h * BOARD_K));
    let (tw, th) = (px(w), px(h));
    if (sw, sh) == (tw, th) {
        rgba
    } else {
        crate::native_assets::resample(&rgba, sw, sh, tw, th)
    }
}

/// The automatic shell of a home console cart (see `home_art::home_pick`).
pub fn home_shell(platform: Platform, stem: &str, region: &str, maker: &str) -> Option<ShellChoice> {
    let system = match platform {
        Platform::Nes => HomeSystem::Nes,
        Platform::Snes => HomeSystem::Snes,
        Platform::Md => HomeSystem::Md,
        Platform::Sms => HomeSystem::MasterSystem,
        Platform::Gg => HomeSystem::GameGear,
        Platform::Ngp => HomeSystem::NeoGeoPocket,
        Platform::Ws => HomeSystem::WonderSwan,
        Platform::Lynx => HomeSystem::Lynx,
        Platform::Pokemini => HomeSystem::PokemonMini,
        Platform::Pico8 => HomeSystem::Pico8,
        Platform::NeoGeo => HomeSystem::NeoGeo,
        Platform::Pce => HomeSystem::Pce,
        Platform::Psx => HomeSystem::Psx,
        Platform::Android => HomeSystem::Android,
        Platform::Gba | Platform::Gb | Platform::Gbc => return None,
    };
    let (mould, colour, glitter) = home_pick(system, stem, region, maker);
    // Every Pokemon mini cart is clear plastic, its cap frosted.
    let finish = if glitter {
        ShellFinish::Glitter
    } else if system == HomeSystem::PokemonMini {
        ShellFinish::Clear
    } else {
        ShellFinish::Solid
    };
    Some(ShellChoice { outline: mould.outline(), colour, finish })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mould(platform: Platform, stem: &str, region: &str, maker: &str) -> HomeMould {
        let choice = home_shell(platform, stem, region, maker).unwrap();
        HomeMould::of_outline(choice.outline).unwrap()
    }

    #[test]
    fn regions_pick_the_real_shells() {
        assert_eq!(mould(Platform::Nes, "Super Mario Bros. (World)", "", ""), HomeMould::Nes);
        assert_eq!(mould(Platform::Nes, "Super Mario Bros. (Japan, USA)", "", ""), HomeMould::Nes);
        assert_eq!(mould(Platform::Nes, "Dig Dug (Japan)", "", ""), HomeMould::FamicomNamco);
        assert_eq!(mould(Platform::Nes, "Ganbare Goemon Gaiden - Kieta Ougon Kiseru (Japan)", "", ""), HomeMould::FamicomKonami);
        assert_eq!(mould(Platform::Nes, "Unknown Game (Japan)", "", ""), HomeMould::Famicom);
        // Other publishers' tall carts do not carry Konami's logo.
        assert_eq!(mould(Platform::Nes, "Final Fantasy III (Japan)", "", ""), HomeMould::Famicom);
        assert_eq!(mould(Platform::Snes, "Super Mario World (USA)", "", ""), HomeMould::SnesUs);
        assert_eq!(mould(Platform::Snes, "Super Mario World (Europe)", "", ""), HomeMould::Snes);
        assert_eq!(mould(Platform::Snes, "Super Mario World (Japan)", "", ""), HomeMould::Snes);
        assert_eq!(mould(Platform::Snes, "smw", "U", ""), HomeMould::SnesUs);
        assert_eq!(mould(Platform::Md, "Sonic (Japan)", "", ""), HomeMould::MegaDriveJp);
        assert_eq!(mould(Platform::Md, "Road Rash (USA, Europe)", "", "(C)T-50 1991.SEP"), HomeMould::MegaDriveEa);
        // ScreenScraper shows EA's cart in Europe too (EA Hockey, Populous, FIFA 98).
        assert_eq!(mould(Platform::Md, "Road Rash (Europe)", "", "(C)T-50 1991.SEP"), HomeMould::MegaDriveEa);
        assert_eq!(mould(Platform::Md, "Sonic (USA, Europe)", "", "(C)SEGA 1991.APR"), HomeMould::MegaDrive);
    }

    #[test]
    fn colour_exceptions() {
        let zelda = home_shell(Platform::Nes, "Legend of Zelda, The (Europe)", "", "").unwrap();
        assert_eq!((zelda.colour, zelda.finish), (ZELDA_GOLD, ShellFinish::Glitter));
        let fc = home_shell(Platform::Nes, "Zelda no Densetsu 1 - The Hyrule Fantasy (Japan)", "", "").unwrap();
        assert_eq!(fc.colour, [0x01, 0x9f, 0x56]);
        let ki = home_shell(Platform::Snes, "Killer Instinct (Europe)", "", "").unwrap();
        assert_eq!(ki.colour, KILLER_INSTINCT);
    }

    #[test]
    fn publishers_own_shells_outside_japan() {
        let colour = |p, stem| home_shell(p, stem, "", "").unwrap().colour;
        let grey = HomeMould::Nes.art().colour;
        assert_eq!(colour(Platform::Nes, "Crystal Mines (USA)"), [0x9d, 0xc1, 0xd3]); // Color Dreams
        assert_eq!(colour(Platform::Nes, "Gauntlet (USA) (V1.1)"), [0x29, 0x2c, 0x30]); // Tengen
        assert_eq!(colour(Platform::Nes, "Bible Adventures (USA) (v1.5)"), [0x14, 0x14, 0x14]); // Wisdom Tree
        // Camerica in the US, Codemasters' black in Europe.
        assert_eq!(colour(Platform::Nes, "Micro Machines (USA)"), [0x62, 0x5e, 0x57]);
        assert_eq!(colour(Platform::Nes, "Micro Machines (Europe)"), [0x14, 0x14, 0x14]);
        // Nintendo's own Volleyball stays grey, though a Spanish one is black.
        assert_eq!(colour(Platform::Nes, "Volleyball (USA, Europe)"), grey);
        assert_eq!(colour(Platform::Nes, "Super Mario Bros. (World)"), grey);
        let nwc = home_shell(Platform::Nes, "Nintendo World Championships 1990 (USA)", "", "").unwrap();
        assert_eq!((nwc.colour, nwc.finish), (ZELDA_GOLD, ShellFinish::Glitter));
        // Red in the US only.
        assert_eq!(colour(Platform::Snes, "Doom (USA)"), [0xc9, 0x2b, 0x2b]);
        assert_eq!(colour(Platform::Snes, "Doom (Europe)"), HomeMould::Snes.art().colour);
        assert_eq!(colour(Platform::Snes, "Super Noah's Ark 3D (USA)"), [0x12, 0x12, 0x12]);
        assert_eq!(colour(Platform::Md, "Spider-Man - Venom - Maximum Carnage (World)"), [0xea, 0x03, 0x03]);
    }

    #[test]
    fn ea_mould_beyond_the_ea_header() {
        // EA's own, sold in Europe too, and other publishers in EA's cart.
        assert_eq!(mould(Platform::Md, "Road Rash (USA, Europe)", "", ""), HomeMould::MegaDriveEa);
        assert_eq!(mould(Platform::Md, "FIFA 98 - Road to World Cup (Europe)", "", ""), HomeMould::MegaDriveEa);
        assert_eq!(mould(Platform::Md, "Zool (World)", "", ""), HomeMould::MegaDriveEa);
        // Japan keeps its own mould; Sega's games keep Sega's.
        assert_eq!(mould(Platform::Md, "Road Rash (Japan)", "", ""), HomeMould::MegaDriveJp);
        assert_eq!(mould(Platform::Md, "Sonic The Hedgehog (USA, Europe)", "", ""), HomeMould::MegaDrive);
        // Carmen Sandiego came in EA's cart in the US only.
        assert_eq!(mould(Platform::Md, "Where in Time Is Carmen Sandiego (USA)", "", ""), HomeMould::MegaDriveEa);
        assert_eq!(mould(Platform::Md, "Where in Time Is Carmen Sandiego (Europe)", "", ""), HomeMould::MegaDrive);
    }

    #[test]
    fn publishers_own_mega_drive_moulds() {
        assert_eq!(mould(Platform::Md, "Bubsy II (USA, Europe)", "", ""), HomeMould::MegaDriveAccolade);
        assert_eq!(mould(Platform::Md, "Gods (Europe)", "", ""), HomeMould::MegaDriveAccolade);
        assert_eq!(mould(Platform::Md, "Gods (USA)", "", ""), HomeMould::MegaDrive);
        assert_eq!(
            mould(Platform::Md, "Micro Machines 2 - Turbo Tournament (Europe) (J-Cart)", "", ""),
            HomeMould::MegaDriveCodemasters
        );
        assert_eq!(mould(Platform::Md, "Virtua Racing (USA)", "", ""), HomeMould::MegaDriveVr);
        assert_eq!(mould(Platform::Md, "Sonic & Knuckles (World)", "", ""), HomeMould::MegaDriveSk);
        assert_eq!(mould(Platform::Md, "Virtua Racing (Japan)", "", ""), HomeMould::MegaDriveJp);
    }

    #[test]
    fn mould_names_are_the_shell_file_outlines() {
        for m in HomeMould::ALL {
            assert_eq!(m.name(), m.outline().name(), "{m:?}");
            assert_eq!(HomeMould::of_name(m.name()), Some(m));
            if !m.is_preview() {
                assert_eq!(HomeMould::default_for(m.platform()), Some(HomeMould::default_of(m.system())));
            }
        }
    }

    #[test]
    fn every_mould_decodes_at_its_size() {
        for m in HomeMould::ALL {
            let (w, h) = m.size();
            assert_eq!(neutral(m).len(), (w * h * 4) as usize, "{m:?}");
            assert_eq!(board_rgba(m, true).len(), (w * h * 4) as usize, "{m:?}");
            assert!(mask(m).iter().any(|a| *a == 255));
            assert_eq!(mask(m).len(), (w * h) as usize, "{m:?}");
            let (lx, ly, lw, lh) = m.art().label;
            assert!(lx + lw <= w && ly + lh <= h, "{m:?} label");
            for (x, y, fw, fh) in m.art().footprints {
                assert!(x + fw <= w as f32 && y + fh <= h as f32, "{m:?} footprint");
            }
        }
    }

    fn test_cart(m: HomeMould) -> Cart {
        Cart {
            platform: m.platform(),
            stem: "Test".into(),
            rom: format!("{TEST_CART_SCHEME}{}/1", m.name()).into(),
            label: None,
            title: "Test".into(),
            code: String::new(),
            shell: Some(ShellChoice { outline: m.outline(), colour: m.art().colour, finish: ShellFinish::Solid }),
            battery: false,
        }
    }

    #[test]
    fn only_test_carts_take_the_new_moulds() {
        for m in HomeMould::ALL.into_iter().filter(|m| m.is_preview()) {
            let cart = test_cart(m);
            assert!(is_test_cart(&cart));
            assert_eq!(home_mould_of(&cart), Some(m));
            // A real Mega Drive cart naming one of them keeps its own.
            let real = Cart { rom: "content://x/y.md".into(), ..cart };
            assert_eq!(home_mould_of(&real), Some(HomeMould::MegaDrive));
        }
        assert_eq!(board_cores(&test_cart(HomeMould::NeoGeoPocket)), [Core::Neopop, Core::Race]);
        assert_eq!(board_cores(&test_cart(HomeMould::GameGear)), [Core::GenesisPlusGx, Core::Gearsystem]);
        assert!(!cart_opens(&test_cart(HomeMould::WonderSwanColor)));
        assert!(cart_opens(&test_cart(HomeMould::Lynx)));
        assert!(cart_opens(&test_cart(HomeMould::Psx)));
        assert_eq!(board_cores(&test_cart(HomeMould::Psx)), [Core::SwanStation, Core::PcsxRearmed]);
    }

    #[test]
    fn master_system_and_game_gear_carts_take_their_own_shells() {
        use crate::home_art::{home_pick, HomeSystem as S};
        let pick = |s, stem| {
            let (m, c, _) = home_pick(s, stem, "", "");
            (m, c)
        };
        assert_eq!(pick(S::MasterSystem, "Hokuto no Ken (Japan)").0, HomeMould::MasterSystemJp);
        assert_eq!(pick(S::MasterSystem, "Super Boy 4 (Korea) (En)").0, HomeMould::MasterSystemJp);
        assert_eq!(pick(S::MasterSystem, "Wonder Boy (USA, Europe, Brazil)").0, HomeMould::MasterSystem);
        assert_eq!(pick(S::MasterSystem, "Great Golf (USA, Europe)").0, HomeMould::MasterSystem);
        assert_eq!(pick(S::MasterSystem, "Bomb Jack (World)"), (HomeMould::MasterSystemCard, [0xec, 0xec, 0xe8]));
        assert_eq!(pick(S::GameGear, "Micro Machines (USA, Europe)").0, HomeMould::GameGearCodemasters);
        assert_eq!(pick(S::GameGear, "Waternet (World)"), (HomeMould::GameGear, [0x96, 0, 0]));
        assert_eq!(pick(S::GameGear, "Sonic the Hedgehog (Japan)"), (HomeMould::GameGear, [20, 20, 20]));
        // A real Master System cart in the My Card stays shut; the others open.
        let real = |m: HomeMould| Cart {
            platform: m.platform(),
            stem: "Bomb Jack (World)".into(),
            rom: "content://x/y.sms".into(),
            label: None,
            title: "Bomb Jack".into(),
            code: String::new(),
            shell: Some(ShellChoice { outline: m.outline(), colour: m.art().colour, finish: ShellFinish::Solid }),
            battery: false,
        };
        assert_eq!(home_mould_of(&real(HomeMould::MasterSystemCard)), Some(HomeMould::MasterSystemCard));
        assert!(!cart_opens(&real(HomeMould::MasterSystemCard)));
        assert!(cart_opens(&real(HomeMould::MasterSystemJp)));
        assert!(cart_opens(&real(HomeMould::GameGearCodemasters)));
        assert_eq!(home_mould_of(&real(HomeMould::GameGearCodemasters)), Some(HomeMould::GameGearCodemasters));
    }
}
