//! How things look and play, as Settings stores them: wallpapers, the
//! appearance, blending, upscalers, LCD effects, bezels, shaders, speeds.
use super::*;

/// Matches Slot v1.7.0's canonical WallpaperPick semantics, while storing
/// the user's choice in the existing Android JSON settings file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperPick {
    None,
    Random,
    /// Upstream Slot v1.13: Wallpapers/GBA.png, GB.png, GBC.png,
    /// Recents.png or Favorites.png follow the shelf on screen. Read only:
    /// load turns it into each shelf's own wallpaper (wallpaper_shelves).
    Shelf,
    /// 2.5: Siham's mosaic for the shelf on screen, in the theme's colours
    /// (slot_ui::mosaic), softened by its Blur and lit by its Halo.
    #[default]
    Default,
    /// Read only, from 2.5's first betas: load turns Default Blur, Default
    /// Halo and slot. Blur into Default or slot. with a Blur or a Halo
    /// (WallpaperLook, Siham 2026-11-19).
    Blur,
    Halo,
    /// The wood with stickers that was Default until 2.5.
    Slot,
    SlotBlur,
    File(String),
}
impl WallpaperPick {
    /// None, Default, slot., Random, then the images (Siham 2026-11-19).
    pub fn choices(root: &Path) -> Vec<Self> {
        let mut choices=vec![Self::None, Self::Default, Self::Slot, Self::Random];
        choices.extend(crate::wallpaper::list(root).into_iter().map(Self::File));
        choices
    }
    /// A shelf's choices (Interface > Wallpaper, Shelf on a system, Recents
    /// or Favorites): None stands for General, the shelf showing General's
    /// wallpaper; then the fixed ones, the images, and the shelf's own
    /// Wallpapers/<shelf>.png (upstream's name) when there is one. No Random:
    /// General deals it.
    pub fn shelf_choices(root: &Path, shelf: usize) -> Vec<Option<Self>> {
        let mut choices=vec![None, Some(Self::None), Some(Self::Default), Some(Self::Slot)];
        choices.extend(crate::wallpaper::list(root).into_iter().map(|f| Some(Self::File(f))));
        if let Some(own)=crate::wallpaper::for_shelf(root, shelf) {
            choices.push(Some(Self::File(own)));
        }
        choices
    }
    pub fn shelf_step(current: Option<&Self>, root: &Path, shelf: usize, right: bool) -> Option<Self> {
        let choices=Self::shelf_choices(root, shelf);
        let at=choices.iter().position(|v| v.as_ref()==current).unwrap_or(0);
        let n=choices.len();
        choices[if right {(at+1)%n}else{(at+n-1)%n}].clone()
    }
    pub fn step(&self, root: &Path, right: bool) -> Self {
        let choices=Self::choices(root);
        // An unknown or retired pick (Shelf, a deleted image) steps from Default.
        let at=choices.iter().position(|v| v==self).unwrap_or(1);
        let n=choices.len();
        choices[if right {(at+1)%n}else{(at+n-1)%n}].clone()
    }
    /// Default (and the retired Default Blur and Halo): each shelf shows its
    /// own mosaic.
    pub fn is_mosaic(&self) -> bool {
        matches!(self, Self::Default | Self::Blur | Self::Halo)
    }
    pub fn label(&self) -> String {
        match self {
            Self::None=>"None".into(),
            Self::Random=>"Random".into(),
            Self::Shelf=>"Shelf".into(),
            Self::Default=>"Default".into(),
            Self::Blur=>"Default Blur".into(),
            Self::Halo=>"Default Halo".into(),
            Self::Slot=>"slot.".into(),
            Self::SlotBlur=>"slot. Blur".into(),
            // The imported image reads "User", like the other values.
            Self::File(name)=>match name.rsplit_once('.').map(|(a,_)|a).unwrap_or(name) {
                stem if stem.eq_ignore_ascii_case("user") => "User".into(),
                stem => stem.into(),
            }
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperTint { #[default] Off, Low, Medium, High }
impl WallpaperTint {
    #[cfg(test)]
    pub const ALL: [Self; 4]=[Self::Off, Self::Low, Self::Medium, Self::High];
    #[cfg(test)]
    pub fn step(self, right: bool) -> Self {
        let at=Self::ALL.iter().position(|v|*v==self).unwrap_or(0);
        let n=Self::ALL.len();
        Self::ALL[if right {(at+1)%n}else{(at+n-1)%n}]
    }
    #[cfg(test)]
    pub fn alpha(self)->f32 {
        // Exact Slot v1.7.0 app.rs tint_alpha().
        match self { Self::Off=>0.0, Self::Low=>0.25, Self::Medium=>0.45, Self::High=>0.65 }
    }
    /// The Darken that keeps a tinted image as dark as it was.
    pub fn darken(self)->u8 {
        match self { Self::Off=>0, Self::Low=>30, Self::Medium=>50, Self::High=>70 }
    }
}

/// Interface > Wallpaper's Blur, Halo and Tint (`darken`) for General or a shelf, in
/// percent, 0 (OFF) to 100 by tens (Siham 2026-11-19). Blur softens every
/// wallpaper, Halo lights Default's lines, Tint shades an image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperLook { pub blur: u8, pub halo: u8, pub darken: u8 }
impl WallpaperLook {
    /// Default Blur and slot. Blur as they were, and Default Halo.
    pub const OLD_DEFAULT_BLUR: u8 = 30;
    pub const OLD_SLOT_BLUR: u8 = 40;
    pub const OLD_HALO: u8 = 70;
    /// Right adds 10 %, left takes 10 % away; they stop at 100 % and OFF.
    pub fn step(value: u8, right: bool) -> u8 {
        let value = value.min(100) / 10 * 10;
        if right { (value + 10).min(100) } else { value.saturating_sub(10) }
    }
    /// How much black covers the image: 100 % leaves a trace of it.
    pub fn darken_alpha(self) -> f32 { self.darken.min(100) as f32 * 0.009 }
    pub fn mosaic(self) -> slot_ui::MosaicLook {
        slot_ui::MosaicLook { halo: self.halo, blur: self.blur }
    }
}

/// Settings.json's own key for the OLED appearance (Settings::save).
pub(super) const OLED_KEY: &str = "appearance_oled";
/// 2.4.0-menus6's Theme wallpaper, now None, which shows the theme's
/// colour: read only.
pub(super) const THEME_WALLPAPER_KEY: &str = "wallpaper_theme";

/// Where a theme other than Dark, Light and Original is saved (save keeps
/// Dark in "appearance" for the versions that know only those three).
pub(super) const THEME_KEY: &str = "theme";

/// The theme: the name of its file in crates/slot-ui/themes/, whose
/// colours slot_ui::themes reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance(&'static str);

impl Default for Appearance {
    fn default() -> Self { Self::DARK }
}

impl Appearance {
    pub const DARK: Self = Self("dark");
    pub const OLED: Self = Self("oled");
    pub const LIGHT: Self = Self("light");
    pub const ORIGINAL: Self = Self("original");
    /// The themes every version knows; save writes the others as Dark, plus
    /// their own key, so an older version keeps every other setting.
    pub(super) const EVERY_VERSION_KNOWS: [Self; 3] = [Self::DARK, Self::LIGHT, Self::ORIGINAL];

    /// The theme whose file is `id`, if there is one.
    pub fn of(id: &str) -> Option<Self> {
        slot_ui::themes::named(id).map(|theme| Self(theme.id.as_str()))
    }

    pub fn id(self) -> &'static str { self.0 }

    /// Its colours, as its file gives them.
    pub fn def(self) -> &'static slot_ui::themes::ThemeDef {
        slot_ui::themes::named(self.0).unwrap_or_else(|| slot_ui::themes::get(0))
    }

    /// Right walks the themes in their files' order (Dark, OLED, Light,
    /// Original, then any other); left the same ring backwards, as every
    /// other setting (Siham 2026-11-14).
    pub fn step(self, right: bool) -> Self {
        let all = slot_ui::themes::all();
        let at = all.iter().position(|theme| theme.id == self.0).unwrap_or(0);
        let next = if right { (at + 1) % all.len() } else { (at + all.len() - 1) % all.len() };
        Self(all[next].id.as_str())
    }

    /// Which set of console bars `slot_ui::bitmaps::home_slot` draws.
    pub fn bar_theme(self) -> usize { self.def().bars.index() }
}

impl Serialize for Appearance {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

/// A theme this version doesn't have reads as Dark.
impl<'de> Deserialize<'de> for Appearance {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Ok(Self::of(&id).unwrap_or_default())
    }
}

/// Original PR #2 by Its-TroyM: persisted optional 12/24-hour shelf clock.
/// Frame Blending: each picture mixed with the one before, as the slow
/// LCDs of the Game Boys showed sprites a game flickers every other frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blending {
    #[default]
    Off,
    Mix,
    /// Mix plus the fading trail of an LCD.
    Ghosting,
}

/// The upscaler of GBA Video carts, drawn before their shader: Bilinear,
/// AMD's FSR 1 or bloc97's Anime4K (Siham 2026-11-10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Upscaler {
    Off,
    Bilinear,
    #[default]
    Fsr,
    Anime4kFast,
    Anime4k,
}

impl Upscaler {
    pub const ALL: [Upscaler; 5] = [Upscaler::Off, Upscaler::Bilinear, Upscaler::Fsr,
        Upscaler::Anime4kFast, Upscaler::Anime4k];
    pub fn step(self, right: bool) -> Upscaler {
        let n = Self::ALL.len();
        let at = Self::ALL.iter().position(|u| *u == self).unwrap_or(0);
        Self::ALL[if right { (at + 1) % n } else { (at + n - 1) % n }]
    }
    pub fn gpu(self) -> slot_gfx::Upscaler {
        match self {
            Upscaler::Off => slot_gfx::Upscaler::Off,
            Upscaler::Bilinear => slot_gfx::Upscaler::Bilinear,
            Upscaler::Fsr => slot_gfx::Upscaler::Fsr,
            Upscaler::Anime4kFast => slot_gfx::Upscaler::Anime4kFast,
            Upscaler::Anime4k => slot_gfx::Upscaler::Anime4k,
        }
    }
}

/// LCD Effect of the Game Boy family: Matt Akins' Pixel Transparency or
/// Sunlight Shimmer over the shader (Siham 2026-11-09).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LcdEffect {
    #[default]
    Off,
    Transparency,
    Sunlight,
}

impl LcdEffect {
    pub fn step(self, right: bool) -> LcdEffect {
        const ALL: [LcdEffect; 3] = [LcdEffect::Off, LcdEffect::Transparency, LcdEffect::Sunlight];
        let at = ALL.iter().position(|b| *b == self).unwrap_or(0);
        ALL[if right { (at + 1) % 3 } else { (at + 2) % 3 }]
    }
    pub fn gpu(self) -> slot_gfx::LcdEffect {
        match self {
            LcdEffect::Off => slot_gfx::LcdEffect::Off,
            LcdEffect::Transparency => slot_gfx::LcdEffect::PixelTransparency,
            LcdEffect::Sunlight => slot_gfx::LcdEffect::SunlightShimmer,
        }
    }
}

impl Blending {
    pub fn step(self, right: bool) -> Blending {
        const ALL: [Blending; 3] = [Blending::Off, Blending::Mix, Blending::Ghosting];
        let at = ALL.iter().position(|b| *b == self).unwrap_or(0);
        ALL[if right { (at + 1) % 3 } else { (at + 2) % 3 }]
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[default]
    #[serde(rename = "24h")]
    TwentyFourHour,
    #[serde(rename = "12h")]
    TwelveHour,
}
impl TimeFormat {
    pub fn toggle(self) -> Self {
        match self {
            Self::TwentyFourHour => Self::TwelveHour,
            Self::TwelveHour => Self::TwentyFourHour,
        }
    }

    /// Android supplies local time as ASCII HH:mm, independent of the choice.
    pub fn format_clock(self, clock: &str) -> String {
        if self == Self::TwentyFourHour { return clock.to_owned(); }
        let time = clock.split_once(':').and_then(|(hour, minute)| {
            Some((hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?))
        });
        match time {
            Some((hour, minute)) if hour < 24 && minute < 60 => {
                let period = if hour < 12 { "AM" } else { "PM" };
                let display_hour = if hour % 12 == 0 { 12 } else { hour % 12 };
                format!("{display_hour}:{minute:02} {period}")
            }
            _ => clock.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Bezel {
    None,
    #[default]
    Default,
    // Watomsk's overlays (github.com/Watomsk/Overlays, used with his
    // permission), recomposed for each screen shape. His dark grey versions
    // were dropped (Siham, 2026-11-04): a saved grey reads as the black one.
    #[serde(alias="gb_grey")] Gb,
    #[serde(alias="pocket_grey")] Pocket,
    #[serde(alias="color_grey")] Color,
    #[serde(alias="gba_classic_grey")] GbaClassic,
    #[serde(alias="gba_grey")] Gba,
    #[serde(alias="gba_sp_grey")] GbaSp,
    #[serde(alias="gba_alt_grey")] GbaAlt,
    #[serde(alias="nes_grey")] Nes,
    #[serde(alias="nes_gray_logo_grey")] NesGrayLogo,
    #[serde(alias="snes_grey")] Snes,
    #[serde(alias="snes_alt_grey")] SnesAlt,
    #[serde(alias="snes_gray_logo_grey")] SnesGrayLogo,
    #[serde(alias="snes_gray_logo_alt_grey")] SnesGrayLogoAlt,
    #[serde(alias="genesis_classic_grey")] GenesisClassic,
    #[serde(alias="genesis_grey")] Genesis,
    #[serde(alias="mega_drive_grey")] MegaDrive,
    // slot.'s own overlays for the 3.0 systems, in Watomsk's style (Siham
    // 2026-11-21). Neo Geo Pocket and WonderSwan: AUTO shows the Color
    // logo for a Color game, the plain one otherwise.
    MasterSystem, GameGear,
    NgpAuto, Ngp, NgpColor,
    WsAuto, Ws, WsColor,
    Lynx, LynxGold,
    PokemonMini,
    // 3.2: Watomsk's Neo Geo, Master System (the Master System's default,
    // slot.'s own staying a choice), PC Engine and TurboGrafx-16. PCE AUTO:
    // TurboGrafx-16 for an American game, PC Engine otherwise.
    NeoGeo, WatomskMasterSystem,
    PceAuto, PcEngine, TurboGrafx,
    // 3.2: PICO-8's own (Siham 2026-11-28): the PICO Pocket pack's look
    // (AnotherGlossy's), slot.'s colour logo, PICO-8's palette on black.
    Pico8Pocket, Pico8Colour, Pico8Palette,
}
impl Bezel {
    /// GB and GBC also keep the slot. bezel; every system's own Watomsk
    /// designs follow, the classic one first (Siham, 2026-11-03).
    pub const GB: [Bezel; 4] = [Bezel::None, Bezel::Default, Bezel::Gb, Bezel::Pocket];
    pub const GBC: [Bezel; 3] = [Bezel::None, Bezel::Default, Bezel::Color];
    pub const GBA: [Bezel; 5] = [Bezel::None, Bezel::GbaClassic, Bezel::Gba, Bezel::GbaSp,
        Bezel::GbaAlt];
    pub const NES: [Bezel; 3] = [Bezel::None, Bezel::Nes, Bezel::NesGrayLogo];
    pub const SNES: [Bezel; 5] = [Bezel::None, Bezel::Snes, Bezel::SnesAlt,
        Bezel::SnesGrayLogo, Bezel::SnesGrayLogoAlt];
    pub const MD: [Bezel; 4] = [Bezel::None, Bezel::GenesisClassic, Bezel::Genesis,
        Bezel::MegaDrive];
    pub const SMS: [Bezel; 3] = [Bezel::None, Bezel::WatomskMasterSystem, Bezel::MasterSystem];
    pub const GG: [Bezel; 2] = [Bezel::None, Bezel::GameGear];
    pub const NGP: [Bezel; 4] = [Bezel::None, Bezel::NgpAuto, Bezel::Ngp, Bezel::NgpColor];
    pub const WS: [Bezel; 4] = [Bezel::None, Bezel::WsAuto, Bezel::Ws, Bezel::WsColor];
    pub const LYNX: [Bezel; 3] = [Bezel::None, Bezel::Lynx, Bezel::LynxGold];
    pub const POKEMINI: [Bezel; 2] = [Bezel::None, Bezel::PokemonMini];
    /// PICO-8's three, Pocket first (its default).
    pub const PICO8: [Bezel; 4] = [Bezel::None, Bezel::Pico8Pocket, Bezel::Pico8Colour,
        Bezel::Pico8Palette];
    pub const NEOGEO: [Bezel; 2] = [Bezel::None, Bezel::NeoGeo];
    pub const PCE: [Bezel; 4] = [Bezel::None, Bezel::PceAuto, Bezel::PcEngine, Bezel::TurboGrafx];
    pub fn list(platform: slot_store::Platform) -> &'static [Bezel] {
        use slot_store::Platform;
        match platform {
            Platform::Gb => &Self::GB,
            Platform::Gbc => &Self::GBC,
            Platform::Gba => &Self::GBA,
            Platform::Nes => &Self::NES,
            Platform::Snes => &Self::SNES,
            Platform::Md => &Self::MD,
            Platform::Sms => &Self::SMS,
            Platform::Gg => &Self::GG,
            Platform::Ngp => &Self::NGP,
            Platform::Ws => &Self::WS,
            Platform::Lynx => &Self::LYNX,
            Platform::Pokemini => &Self::POKEMINI,
            Platform::Pico8 => &Self::PICO8,
            Platform::NeoGeo => &Self::NEOGEO,
            Platform::Pce => &Self::PCE,
            // PlayStation 1 uses custom overlays when present; no built-in bezel yet.
            Platform::Psx => &[Bezel::None],
            // An Android game draws itself: no overlay.
            Platform::Android => &[Bezel::None],
        }
    }
    /// Its name in the menus, and in an Overlays/<system>/list.txt.
    pub fn list_name(self)->&'static str {
        use Bezel::*;
        match self {
            None=>"OFF", Default=>"SLOT.", Gb=>"GAME BOY", Pocket=>"POCKET", Color=>"COLOR",
            GbaClassic=>"GBA CLASSIC", Gba=>"GBA", GbaSp=>"GBA SP", GbaAlt=>"GBA ALT",
            Nes=>"NES", NesGrayLogo=>"NES SILVER",
            Snes=>"SNES", SnesAlt=>"SNES ALT", SnesGrayLogo=>"SNES SILVER",
            SnesGrayLogoAlt=>"SNES SILVER ALT",
            GenesisClassic=>"GENESIS CLASSIC", Genesis=>"GENESIS", MegaDrive=>"MEGA DRIVE",
            NgpAuto|WsAuto|PceAuto=>"AUTO",
            MasterSystem=>"SLOT.", GameGear=>"GAME GEAR",
            Ngp=>"NEO GEO POCKET", NgpColor=>"NGP COLOR",
            Ws=>"WONDERSWAN", WsColor=>"WONDERSWAN COLOR",
            Lynx=>"LYNX", LynxGold=>"LYNX GOLD", PokemonMini=>"POKEMON MINI",
            WatomskMasterSystem=>"MASTER SYSTEM",
            NeoGeo=>"NEO GEO", PcEngine=>"PC ENGINE", TurboGrafx=>"TURBOGRAFX-16",
            Pico8Pocket=>"POCKET", Pico8Colour=>"COLOR", Pico8Palette=>"PALETTE",
        }
    }
    /// Which Watomsk design.
    pub fn watomsk(self) -> Option<slot_ui::watomsk::Design> {
        use slot_ui::watomsk::Design as D;
        Some(match self {
            Bezel::None | Bezel::Default => return None,
            Bezel::MasterSystem | Bezel::GameGear | Bezel::NgpAuto | Bezel::Ngp
            | Bezel::NgpColor | Bezel::WsAuto | Bezel::Ws | Bezel::WsColor
            | Bezel::Lynx | Bezel::LynxGold | Bezel::PokemonMini
            | Bezel::Pico8Pocket | Bezel::Pico8Colour | Bezel::Pico8Palette => return None,
            Bezel::Gb => D::Gb, Bezel::Pocket => D::Pocket, Bezel::Color => D::Color,
            Bezel::GbaClassic => D::GbaClassic, Bezel::Gba => D::Gba,
            Bezel::GbaSp => D::GbaSp, Bezel::GbaAlt => D::GbaAlt,
            Bezel::Nes => D::Nes, Bezel::NesGrayLogo => D::NesGrayLogo,
            Bezel::Snes => D::Snes, Bezel::SnesAlt => D::SnesAlt,
            Bezel::SnesGrayLogo => D::SnesGrayLogo, Bezel::SnesGrayLogoAlt => D::SnesGrayLogoAlt,
            Bezel::GenesisClassic => D::GenesisClassic, Bezel::Genesis => D::Genesis,
            Bezel::MegaDrive => D::MegaDrive,
            Bezel::NeoGeo => D::NeoGeo,
            Bezel::WatomskMasterSystem => D::MasterSystem,
            // AUTO is resolved for the game played (runtime game_bezel).
            Bezel::PceAuto | Bezel::PcEngine => D::PcEngine,
            Bezel::TurboGrafx => D::TurboGrafx,
        })
    }
    /// Which of slot.'s own 3.0 overlays; `colour`: the game is a Neo Geo
    /// Pocket Color or WonderSwan Color one (for AUTO).
    pub fn own(self, colour: bool) -> Option<slot_ui::own_overlay::Design> {
        use slot_ui::own_overlay::Design as D;
        Some(match self {
            Bezel::MasterSystem => D::MasterSystem,
            Bezel::GameGear => D::GameGear,
            Bezel::NgpAuto if colour => D::NeoGeoPocketColor,
            Bezel::NgpAuto | Bezel::Ngp => D::NeoGeoPocket,
            Bezel::NgpColor => D::NeoGeoPocketColor,
            Bezel::WsAuto if colour => D::WonderSwanColor,
            Bezel::WsAuto | Bezel::Ws => D::WonderSwan,
            Bezel::WsColor => D::WonderSwanColor,
            Bezel::Lynx => D::Lynx,
            Bezel::LynxGold => D::LynxGold,
            Bezel::PokemonMini => D::PokemonMini,
            Bezel::Pico8Pocket => D::Pico8Pocket,
            Bezel::Pico8Colour => D::Pico8Colour,
            Bezel::Pico8Palette => D::Pico8Palette,
            _ => return None,
        })
    }
}

pub(super) fn bezel_nes_default() -> Bezel { Bezel::Nes }
pub(super) fn bezel_snes_default() -> Bezel { Bezel::Snes }
pub(super) fn bezel_md_default() -> Bezel { Bezel::GenesisClassic }
// The 3.0 systems start with their overlay, where it has room.
pub(super) fn bezel_sms_default() -> Bezel { Bezel::WatomskMasterSystem }
pub(super) fn bezel_gg_default() -> Bezel { Bezel::GameGear }
pub(super) fn bezel_ngp_default() -> Bezel { Bezel::NgpAuto }
pub(super) fn bezel_ws_default() -> Bezel { Bezel::WsAuto }
pub(super) fn bezel_lynx_default() -> Bezel { Bezel::Lynx }
pub(super) fn bezel_pokemini_default() -> Bezel { Bezel::PokemonMini }
pub(super) fn bezel_neogeo_default() -> Bezel { Bezel::NeoGeo }
pub(super) fn bezel_pce_default() -> Bezel { Bezel::PceAuto }
pub(super) fn bezel_pico8_default() -> Bezel { Bezel::Pico8Pocket }

pub const REWIND_SPEEDS: [u8; 4] = [1, 2, 3, 5];

/// Port: 1x means ten stored snapshots/sec, 2x (upstream feel) means twenty,
/// and 5x means fifty. Upstream captures 30/s, not 10/s.
/// Hold L2 continuously; the memory meter indicates occupied history, not progress.
pub fn rewind_step_seconds(speed: u8) -> f32 {
    0.1 / f32::from(if REWIND_SPEEDS.contains(&speed) { speed } else { 2 })
}

pub(super) fn cycle_rewind_setting(enabled: &mut bool, speed: &mut u8, right: bool) {
    // Five values on the existing six-row Gameplay screen: OFF, 1x, 2x, 3x, 5x.
    // No new row means original Slot's menu geometry and keycaps are preserved.
    let at = if !*enabled { 0 } else {
        REWIND_SPEEDS.iter().position(|v| *v == *speed).map_or(4, |i| i + 1)
    };
    let next = if right { (at + 1) % 5 } else { (at + 4) % 5 };
    *enabled = next != 0;
    if *enabled { *speed = REWIND_SPEEDS[next-1]; }
}

/// Index of "GBC Green" in slot_store's palette list (the default before
/// TWB64 Game.com).
pub(super) const GB_PALETTE_GBC_GREEN: u8 = 13;
/// Index of "TWB64 028 Game.com Ver.", the Game Boy default since 1.3.5.
pub(super) const GB_PALETTE_TWB64_GAME_COM: u8 = 48;
/// A PokeDaisy game's LCD Effect unless changed in game (apply_pokedaisy_defaults).
pub const POKEDAISY_LCD_EFFECT: LcdEffect = LcdEffect::Transparency;

/// Original Slot 1.8.1 (#123): 0 means Fast Forward Off.
/// Fast Forward MAX: as fast as the handheld goes (Siham 2026-11-11).
pub const FF_MAX: u8 = u8::MAX;
pub const SPEEDS: [u8; 6] = [0, 2, 3, 4, 6, FF_MAX];


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shader {
    Off, Lcd3x, Grid, Dot, Simpletex,
    LcdGridV2, LcdGridV2Gba, ZfastLcd, Lcd1x, SimpletexGba,
    Agb001, Ags001, SharpBilinear,
    // NES, Super Nintendo and Mega Drive (Siham 2026-11-04).
    ZfastCrt, CrtGdvTrinitron, CrtGeomDeluxe, CrtPi,
    // Light ones for the weaker GPUs (Siham 2026-11-05).
    Fakelottes, CrtAperture,
    // Game Boy Dot Matrix, the player's palette (Siham 2026-11-09).
    DotMatrix,
    // Five more for NES, Super Nintendo and Mega Drive (Siham 2026-11-09).
    CrtEasymode,
    CrtHyllian,
    Sabr,
    SuperEagle,
    XbrLv2,
    // Game Boy Color only: Dot Matrix in the game's colours (Siham
    // 2026-11-10).
    DotMatrixColor,
    // crt-royale (fast), flat, for NES, Super Nintendo and Mega Drive
    // (Siham 2026-11-11).
    CrtRoyale,
}
impl Shader {
    // Siham's order (2026-11-11): Off, then the lightest and the most used
    // first, the heaviest last. LCD3x stays the first-install default.
    // Choices are saved by name, so a new order changes nobody's.
    pub const GBA: [Self; 11] = [
        Self::Off, Self::SharpBilinear, Self::Lcd1x, Self::Lcd3x, Self::ZfastLcd,
        Self::SimpletexGba, Self::Dot, Self::LcdGridV2, Self::LcdGridV2Gba,
        Self::Agb001, Self::Ags001,
    ];
    // GB/GBC: their own Grid among the GBA presets without GBA colours.
    #[cfg(test)]
    pub const GB: [Self; 9] = [
        Self::Off, Self::SharpBilinear, Self::Grid, Self::Lcd1x, Self::Lcd3x,
        Self::ZfastLcd, Self::Simpletex, Self::Dot, Self::LcdGridV2,
    ];
    /// Game Boy Color: the GB/GBC list plus Dot Matrix Color, the Dot
    /// Matrix in the game's own colours (Siham 2026-11-10).
    pub const GBC: [Self; 10] = [
        Self::Off, Self::SharpBilinear, Self::Grid, Self::Lcd1x, Self::Lcd3x,
        Self::ZfastLcd, Self::Simpletex, Self::Dot, Self::LcdGridV2,
        Self::DotMatrixColor,
    ];
    /// Game Boy (DMG) only: the GB/GBC list plus Dot Matrix, a shader made
    /// for the original Game Boy's greens (Siham 2026-11-09).
    pub const DMG: [Self; 10] = [
        Self::Off, Self::SharpBilinear, Self::Grid, Self::Lcd1x, Self::Lcd3x,
        Self::ZfastLcd, Self::Simpletex, Self::Dot, Self::LcdGridV2,
        Self::DotMatrix,
    ];
    /// NES / Super Nintendo / Mega Drive: Off, the CRTs from the lightest
    /// to the heaviest (zfast-crt, the default, first), then the pixel art
    /// smoothers (Siham 2026-11-11).
    pub const HOME: [Self; 13] = [
        Self::Off, Self::ZfastCrt, Self::Fakelottes, Self::CrtPi,
        Self::CrtEasymode, Self::CrtHyllian, Self::CrtAperture,
        Self::CrtGdvTrinitron, Self::CrtGeomDeluxe, Self::CrtRoyale,
        Self::SuperEagle, Self::XbrLv2, Self::Sabr,
    ];
    /// The 3.0 handhelds' LCDs (Game Gear, Neo Geo Pocket, WonderSwan,
    /// Lynx): the Game Boys' LCD shaders without their own colours (Siham
    /// 2026-11-21).
    pub const LCD: [Self; 8] = [
        Self::Off, Self::SharpBilinear, Self::Lcd1x, Self::Lcd3x, Self::ZfastLcd,
        Self::Simpletex, Self::Dot, Self::LcdGridV2,
    ];
    /// Pokemon mini: PokeMini draws its own LCD (Dot Matrix), no shader.
    pub const POKEMINI: [Self; 2] = [Self::Off, Self::SharpBilinear];
    /// The 3.0 systems' choices; the Master System keeps the CRT ones.
    pub fn list_3_0(platform: slot_store::Platform) -> &'static [Self] {
        use slot_store::Platform::*;
        match platform {
            Gg | Ngp | Ws | Lynx => &Self::LCD,
            Pokemini => &Self::POKEMINI,
            // PICO-8 takes the handhelds' LCD shaders, Off first (Siham 2026-11-27).
            Pico8 => &Self::LCD,
            _ => &Self::HOME,
        }
    }
    pub fn effect(self) -> ScreenEffect {
        match self {
            Self::Off => ScreenEffect::None,
            Self::Lcd3x => ScreenEffect::Lcd3x,
            Self::Grid => ScreenEffect::Grid,
            Self::Dot => ScreenEffect::Dot,
            Self::Simpletex => ScreenEffect::Simpletex,
            Self::LcdGridV2 => ScreenEffect::LcdGridV2,
            Self::LcdGridV2Gba => ScreenEffect::LcdGridV2Gba,
            Self::ZfastLcd => ScreenEffect::ZfastLcd,
            Self::Lcd1x => ScreenEffect::Lcd1x,
            Self::SimpletexGba => ScreenEffect::SimpletexGba,
            Self::Agb001 => ScreenEffect::Agb001,
            Self::Ags001 => ScreenEffect::Ags001,
            Self::SharpBilinear => ScreenEffect::SharpBilinear,
            Self::ZfastCrt => ScreenEffect::ZfastCrt,
            Self::CrtGdvTrinitron => ScreenEffect::CrtGdvMiniUltra,
            Self::CrtGeomDeluxe => ScreenEffect::CrtGeomDeluxe,
            Self::CrtPi => ScreenEffect::CrtPi,
            Self::Fakelottes => ScreenEffect::Fakelottes,
            Self::CrtAperture => ScreenEffect::CrtAperture,
            Self::DotMatrix => ScreenEffect::DotMatrix,
            Self::CrtEasymode => ScreenEffect::CrtEasymode,
            Self::CrtHyllian => ScreenEffect::CrtHyllian,
            Self::Sabr => ScreenEffect::Sabr,
            Self::SuperEagle => ScreenEffect::SuperEagle,
            Self::XbrLv2 => ScreenEffect::XbrLv2,
            Self::DotMatrixColor => ScreenEffect::DotMatrixColour,
            Self::CrtRoyale => ScreenEffect::CrtRoyale,
        }
    }
    /// A system's Shader row: its choices, OFF first.
    pub fn list_for(platform: slot_store::Platform) -> &'static [Self] {
        use slot_store::Platform::*;
        match platform {
            Gba => &Self::GBA,
            Gb => &Self::DMG,
            Gbc => &Self::GBC,
            _ => Self::list_3_0(platform),
        }
    }
    /// Its name in the menus and in the Shaders folders' list.txt.
    pub fn list_name(self) -> &'static str {
        match self {
            Self::Off => "OFF", Self::Lcd3x => "LCD3x", Self::Grid => "Grid", Self::Dot => "Dot",
            Self::Simpletex | Self::SimpletexGba => "Simpletex",
            Self::LcdGridV2 => "LCD Grid V2", Self::LcdGridV2Gba => "Grid V2 + GBA",
            Self::ZfastLcd => "zfast LCD", Self::Lcd1x => "LCD1x",
            Self::Agb001 => "AGB-001", Self::Ags001 => "AGS-001", Self::SharpBilinear => "Sharp Bilinear",
            Self::ZfastCrt => "zfast-crt", Self::CrtGdvTrinitron => "GDV Trinitron",
            Self::CrtGeomDeluxe => "CRT Geom Deluxe", Self::CrtPi => "crt-pi",
            Self::Fakelottes => "fakelottes", Self::CrtAperture => "crt-aperture",
            Self::DotMatrix => "Dot Matrix", Self::CrtEasymode => "crt-easymode",
            Self::CrtHyllian => "crt-hyllian", Self::Sabr => "SABR", Self::SuperEagle => "Super Eagle",
            Self::XbrLv2 => "xBR-lv2", Self::DotMatrixColor => "Dot Matrix Color",
            Self::CrtRoyale => "crt-royale",
        }
    }
    pub fn includes_gba_color(self) -> bool {
        // Simpletex on the GBA lost its own GBA Color in 2.2.1: Color
        // Correction is an option there too (Siham 2026-11-10).
        matches!(self, Self::LcdGridV2Gba)
    }
    pub fn core_colour(self, requested: bool) -> bool {
        // GBA Color is already in the shader; avoid applying it twice
        // through mGBA/gpSP core options when user enables correction.
        requested && !self.includes_gba_color()
    }
}
