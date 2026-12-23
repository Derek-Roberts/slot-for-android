use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use slot_gfx::ScreenEffect;
use slot_store::GbPalette;

/// Interface > Cart Shadow's levels: OFF, SOFT, MEDIUM, STRONG.
pub const CART_SHADOW_LEVELS: u8 = 4;
/// The menu's historical intensity values. SOFT uses the V6.5 cast instead.
const CART_SHADOW_STRENGTH: [f32; CART_SHADOW_LEVELS as usize] = [0.0, 0.5, 0.75, 1.0];

/// Full volume (#157), for a settings file from before the Volume hotkeys.
fn full_volume() -> u8 { 100 }

/// SOFT, for a settings file that has no Cart Shadow yet.
fn default_cart_shadow() -> u8 { 1 }

mod looks;
mod device;
pub use looks::*;
pub use device::*;

const NAME: &str = "slot-konkr-settings.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ff_speed: u8, pub ff_sound: bool, pub colour_correction: bool,
    pub rumble: bool,
    pub rumble_level: u8,
    pub shader_gba: Shader, pub shader_gb: Shader,
    pub shader_gbc: Shader,
    /// The home consoles' CRT shaders (new in 1.3.5: zfast-crt by default).
    pub shader_nes: Shader, pub shader_snes: Shader, pub shader_md: Shader,
    /// Master System (zfast-crt) and Game Gear (no shader: an LCD), 3.0.
    #[serde(default = "shader_sms_default")]
    pub shader_sms: Shader,
    /// The 3.0 handhelds' LCDs: LCD Grid V2 (Game Gear, Neo Geo Pocket,
    /// Lynx), LCD1x (WonderSwan), none for the Pokemon mini (Siham
    /// 2026-11-21).
    #[serde(default = "shader_gg_default")]
    pub shader_gg: Shader,
    #[serde(default = "shader_gg_default")]
    pub shader_ngp: Shader,
    #[serde(default = "shader_ws_default")]
    pub shader_ws: Shader,
    #[serde(default = "shader_gg_default")]
    pub shader_lynx: Shader,
    #[serde(default = "shader_off")]
    pub shader_pokemini: Shader,
    #[serde(default = "shader_off")]
    pub shader_pico8: Shader,
    /// The Neo Geo as the Mega Drive, the PC Engine as the Super Nintendo:
    /// zfast-crt (3.2.0).
    #[serde(default = "shader_sms_default")]
    pub shader_neogeo: Shader,
    #[serde(default = "shader_sms_default")]
    pub shader_pce: Shader,
    #[serde(default = "shader_sms_default")]
    pub shader_psx: Shader,
    // Retain legacy field for old RC1 Settings.json and old desktop Link code;
    // the three platform fields below are authoritative after migration.
    pub colour_correction_gba: bool,
    pub colour_correction_gb: bool,
    pub colour_correction_gbc: bool,
    pub bezel_gba: Bezel, pub bezel_gbc: Bezel, pub bezel_gb: Bezel,
    #[serde(default="bezel_nes_default")]
    pub bezel_nes: Bezel,
    #[serde(default="bezel_snes_default")]
    pub bezel_snes: Bezel,
    #[serde(default="bezel_md_default")]
    pub bezel_md: Bezel,
    #[serde(default="bezel_sms_default")]
    pub bezel_sms: Bezel,
    #[serde(default="bezel_gg_default")]
    pub bezel_gg: Bezel,
    #[serde(default="bezel_ngp_default")]
    pub bezel_ngp: Bezel,
    #[serde(default="bezel_ws_default")]
    pub bezel_ws: Bezel,
    #[serde(default="bezel_lynx_default")]
    pub bezel_lynx: Bezel,
    #[serde(default="bezel_pokemini_default")]
    pub bezel_pokemini: Bezel,
    #[serde(default="bezel_neogeo_default")]
    pub bezel_neogeo: Bezel,
    #[serde(default="bezel_pce_default")]
    pub bezel_pce: Bezel,
    #[serde(default="bezel_pico8_default")]
    pub bezel_pico8: Bezel,
    #[serde(default="bezel_none")]
    pub bezel_psx: Bezel,
    pub gb_palettes: bool, pub gb_palette: u8, pub rewind: bool,
    // Number of historical rewind snapshots restored per 100 ms of game time.
    // Prior Android builds captured 10/s and replayed 10/s (1x). Original
    // Slot captures ~30/s and replays ~60/s (2x). Optional 5x is faster.
    pub rewind_speed: u8,
    // X/Y Buttons: true = Slot's original Turbo, false = Y=A and X=B.
    // Existing persisted turbo=false now selects the alternative A/B mapping.
    pub turbo: bool, pub eject_save: bool,
    // Optional one-line FPS display.
    pub show_fps: bool,
    // Frame Pacing is always RetroArch's (display-clocked core, resampled
    // audio with rate control). false = NATIVE (swap-paced loop), true =
    // RESPONSIVE (Choreographer VSync loop, a little less lag, a little less
    // smooth).
    pub responsive_loop: bool,
    pub run_ahead_frames: u8,
    // Opt-in only. Old builds enabled these by default; the migration
    // below must not interpret those historical booleans as explicit consent.
    pub show_wifi: bool, pub show_bluetooth: bool,
    pub show_integrations: bool,
    /// Missing legacy field retains original 24h display.
    pub time_format: TimeFormat,
    /// Clock & Battery at the top of the shelf instead of on the bar.
    #[serde(default)]
    pub clock_on_top: bool,
    /// Wi-Fi, Bluetooth and app icons on the bar instead of at the top.
    #[serde(default)]
    pub icons_on_bottom: bool,
    /// Status Bar > Clock & Battery OFF (#154): not shown on the shelf.
    /// The game's blinking low battery sign stays (#87).
    #[serde(default)]
    pub clock_hidden: bool,
    /// Status Bar > Icons OFF (#154): no Wi-Fi, Bluetooth or app icons.
    #[serde(default)]
    pub icons_hidden: bool,
    /// Apps: only the running ones, instead of the stopped ones dimmed.
    #[serde(default)]
    pub apps_running_only: bool,
    /// Settings > Handheld (the RG Rotate only), what the closed
    /// Rotate shows: in a game, 0 the cart inserted, 1 the whole cart in the
    /// middle, 2 the game's last frame dimmed; with no game, 0 the drifting
    /// shelf, 1 the last cart played, 2 a cart at random each minute, 3
    /// nothing, 4 a digital clock, 5 an analog clock. By default Full Cart
    /// in a game and Drifting Shelf with none (Siham 2026-11-14).
    pub rotate_game_cover: u8,
    pub rotate_shelf_cover: u8,
    /// Dim after ROTATE_DIM_S[i], then sleep ROTATE_SLEEP_S[i] later.
    pub rotate_dim: u8,
    pub rotate_sleep: u8,
    /// No longer a setting: the lid always animates (Siham 2026-11-15).
    pub rotate_animations: bool,
    /// Playing's Game Info: 0 off, 1 the title and system, 2 the time
    /// played, 3 both (Siham 2026-11-15), the default since 3.5.0 (Siham
    /// 2026-12-11).
    #[serde(default = "rotate_game_info_default")]
    pub rotate_game_info: u8,
    /// Cart Studio's size step (SELECT), the same for every system; 0, two
    /// big carts, is the default (Siham 2026-11-10).
    #[serde(default)]
    pub cart_studio_size: u8,
    #[serde(default)]
    pub status_opt_in_v2: bool,
    // Slot v1.7 visual settings; independent of saved emulation profiles.
    pub wallpaper: WallpaperPick,
    /// Interface > Wallpaper: a shelf's own wallpaper, by its upstream name
    /// (wallpaper::SHELF_KEYS). A shelf left out shows `wallpaper`, General.
    /// A key of its own, so a version without it keeps every other setting.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub wallpaper_shelves: std::collections::BTreeMap<String, WallpaperPick>,
    /// General's Blur, Halo and Darken (2.5).
    pub wallpaper_look: WallpaperLook,
    /// A shelf's own, by the same names as wallpaper_shelves; a shelf showing
    /// General's wallpaper shows General's look.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub wallpaper_shelf_looks: std::collections::BTreeMap<String, WallpaperLook>,
    /// Read only: Wallpaper Tint became Darken (wallpaper_look) in 2.5.
    #[serde(skip_serializing)]
    pub wallpaper_tint: WallpaperTint,
    pub appearance: Appearance,
    /// Slot v1.7 GENERAL: Recents is off by default; persist its list regardless.
    pub show_recents: bool,
    pub show_titles: bool,
    /// slot.'s own volume (#157), 0 to 100 % in 5 % steps, from the
    /// Volume - / Volume + hotkeys: a gain on slot.'s sound, not Android's.
    #[serde(default = "full_volume")]
    pub volume: u8,
    /// Interface > Shelves (3.0.1-beta12): the shelves page scrolls
    /// sideways (Scroll, the default) or down as a grid.
    #[serde(default)]
    pub shelves_grid: bool,
    /// Interface > Shelves OFF (3.2.0-neogeo-pce2): B on the shelf no
    /// longer opens the shelves page.
    #[serde(default)]
    pub shelves_off: bool,
    /// Interface > 3.0 Test Shelf (3.0.0-cartes1): the 3.0 systems' carts
    /// on a shelf of their own, to put in and take out without a game.
    #[serde(default)]
    pub test_shelf: bool,
    /// The soft shadow under each cart: always 1 (SOFT) since 3.3.0, its
    /// Interface row removed (Siham 2026-12-06). Levels 0 (OFF), 2
    /// (MEDIUM) and 3 (STRONG) are kept for the renderer and its tests; a
    /// settings file's old choice is read past.
    #[serde(skip, default = "default_cart_shadow")]
    pub cart_shadow: u8,
    /// Touch on the shelf (runtime/touch.rs): on by default (Siham 2026-11-17).
    pub touchscreen: bool,
    /// Pokemon mini's LCD Filter, PokeMini's own: Dot Matrix, Scanlines,
    /// None (Siham 2026-11-21). Taken at the game's next start.
    #[serde(default)]
    pub pokemini_lcd_filter: u8,
    /// The 3.0 systems' own core options (Siham 2026-11-22), each off or
    /// at the core's own default so games start as on the real console:
    /// Master System and Game Gear's sprite limit removed, the Neo Geo
    /// Pocket's language, the WonderSwan's palette for black-and-white
    /// games, the Pokemon mini's palette and LCD mode.
    #[serde(default)]
    pub no_sprite_limit_sms: bool,
    #[serde(default)]
    pub no_sprite_limit_gg: bool,
    #[serde(default)]
    pub ngp_language: u8,
    #[serde(default)]
    pub ws_palette: u8,
    #[serde(default)]
    pub pokemini_palette: u8,
    #[serde(default)]
    pub pokemini_lcd_mode: u8,
    /// The Master System's left column hidden, its FM sound off, the
    /// WonderSwan's language, the Pokemon mini's screen shake off.
    #[serde(default)]
    pub hide_left_bar_sms: bool,
    /// The NES's left column hidden, and as much on the right so the
    /// picture stays centred (Siham 2026-11-22).
    #[serde(default)]
    pub hide_left_bar_nes: bool,
    #[serde(default)]
    pub fm_off_sms: bool,
    #[serde(default)]
    pub ws_language: u8,
    #[serde(default)]
    pub pokemini_no_shake: bool,
    /// Settings > Systems > Neo Geo > BIOS: Auto (AES with aes.zip, else
    /// MVS), AES, MVS or Universe BIOS (Siham 2026-11-27).
    #[serde(default)]
    pub neogeo_bios: u8,
    /// Settings > Systems > Neo Geo > Region: Europe, USA or Japan (Siham
    /// 2026-11-27). USA unless chosen, as in RetroArch: Geolith refuses a
    /// state made in another region, so RetroArch's states load as they are
    /// (Siham 2026-12-10). A settings file without it takes USA too.
    pub neogeo_region: u8,
    /// Settings > Systems > PC Engine > Pad: the 6-button Avenue Pad 6
    /// (III, IV, V, VI on Y, X, L1, R1) instead of the console's 2 buttons.
    #[serde(default)]
    pub pce_six_buttons: bool,
    /// Settings > Systems > Android (3.5.0): the apps Android files as
    /// games on its shelf, every app too, and whether a game is closed
    /// when its cart comes out (left in the background by default).
    pub android_auto: bool,
    pub android_all_apps: bool,
    pub android_close_on_eject: bool,
    /// Slot Cap Press (3.5.0-rc1): what a press of the handheld's slot cap
    /// does over an Android game, PRESS_NONE (nothing, as over a ROM),
    /// PRESS_KEEP_OPEN or PRESS_CLOSE_GAME (slot. back), PRESS_DEFAULT until
    /// chosen: KEEP OPEN on a centre button (RG Rotate, Retroid Pocket
    /// Classic), whose press would be the game's Back, which closes many
    /// Android games; NONE elsewhere (3.5.0-rc2, Siham 2026-12-12). Held, or
    /// SELECT+START, follow android_close_on_eject (Slot Cap Hold, On Eject
    /// elsewhere). Named anew in rc2: rc1's NONE for all is forgotten.
    pub android_slot_press: u8,
    /// The Android games slot. starts kept out of Android's recent apps
    /// (Settings > Systems > Android > In Recent Apps OFF; Android 13 and
    /// older, 3.5.0-beta22).
    pub android_hide_recents: bool,
    /// Vignette and Curvature of the home consoles' picture, one per
    /// CRT_PLATFORMS system, over every shader (Siham 2026-11-27): a code
    /// (crt_level) for one line from -10 to +10, 0 off, 1-10 GDV's at
    /// -1..-10 (as saved before 3.2), 11-20 crt-royale's at +1..+10
    /// (Siham 2026-11-28).
    #[serde(default)]
    pub crt_vignette: [u8; 6],
    #[serde(default)]
    pub crt_curvature: [u8; 6],
    /// PlayStation 1 Vignette and Curvature (stored separately so existing
    /// 6-element crt_vignette / crt_curvature arrays deserialize unchanged).
    #[serde(default)]
    pub crt_vignette_psx: u8,
    #[serde(default)]
    pub crt_curvature_psx: u8,
    /// Optional analogue audio colouring per system. Defaults match Libretro.
    #[serde(default)]
    pub nes_audio_filter: bool,
    #[serde(default)]
    pub md_fm_nuked: bool,
    #[serde(default)]
    pub ws_audio_filter: bool,
    /// Set once the home consoles' 3:2 default (no overlay) was applied.
    #[serde(default)]
    pub home_bezel_three_two: bool,
    /// One-time move of the old GBC Green default to TWB64 Game.com.
    #[serde(default)]
    pub gb_palette_twb64: bool,
    /// One-time move of GB/GBC overlays left OFF to Watomsk's frames.
    #[serde(default)]
    pub gb_overlays_watomsk: bool,
    /// One-time Color Correction ON for a GBA Simpletex chosen before 2.2.1,
    /// when the shader still had its own GBA Color.
    #[serde(default)]
    pub simpletex_gba_colour: bool,
    /// Set once the 3.0 handhelds' LCD shaders were given to settings the
    /// 3.0 betas saved with none.
    #[serde(default)]
    pub lcd_3_0: bool,
    /// Set once rc1's LCD Grid v2 / LCD1x handheld defaults became LCD3x.
    #[serde(default)]
    pub lcd3x_3_0: bool,
    /// Set once the NES's side bars and the Master System's left bar were
    /// hidden by default (Siham 2026-11-23, 3.0.0-rc6).
    #[serde(default)]
    pub side_bars_3_0: bool,
    /// Set once the 3.0 systems whose overlay has thin bars on this screen
    /// were started without it (Siham 2026-11-21).
    #[serde(default)]
    pub own_bezels_room: bool,
    /// Set once Watomsk's Master System overlay replaced slot.'s own as the
    /// default and the Neo Geo, PC Engine and Master System overlays with
    /// thin bars on this screen were started OFF (Siham 2026-11-27, 3.2).
    #[serde(default)]
    pub bezels_3_2: bool,
    /// Set once the 3.0 systems whose overlay fits only an Integer picture
    /// on this screen (the NGP on the RG Rotate) got it back ON (3.2.2).
    #[serde(default)]
    pub bezels_3_2_2: bool,
    /// The player's own overlay chosen for a system (its folder's name ->
    /// the file's name), over the Bezel above (kept for when it goes):
    /// custom_overlay.rs. This handheld's, as the bezels (3.2.3).
    #[serde(default)]
    pub custom_overlays: std::collections::BTreeMap<String, String>,
    /// The player's own shader per system (system folder name -> file name
    /// in Shaders/CRT or Shaders/LCD), see custom_shader.rs. It travels
    /// with the settings, as the Shader rows (3.2.3).
    #[serde(default)]
    pub custom_shaders: std::collections::BTreeMap<String, String>,
    /// Set once 3.2.1's defaults were given (Siham 2026-11-29): the Game
    /// Boy Pocket overlay in place of the Game Boy one, Vignette +5 on NES,
    /// SNES, Mega Drive, Master System and PC Engine where it was off.
    #[serde(default)]
    pub defaults_3_2_1: bool,
    /// Frame Blending of each system (Systems > [system] > Frame Blending).
    #[serde(default)]
    pub blending_gba: Blending,
    #[serde(default)]
    pub blending_gbc: Blending,
    #[serde(default)]
    pub blending_gb: Blending,
    #[serde(default)]
    pub blending_nes: Blending,
    #[serde(default)]
    pub blending_snes: Blending,
    #[serde(default)]
    pub blending_md: Blending,
    #[serde(default)]
    pub blending_sms: Blending,
    #[serde(default)]
    pub blending_gg: Blending,
    #[serde(default)]
    pub blending_ngp: Blending,
    /// The WonderSwan mixes each picture with the one before, as its slow
    /// LCD showed the sprites its games flicker (Siham 2026-11-21).
    #[serde(default = "blending_ws_default")]
    pub blending_ws: Blending,
    #[serde(default)]
    pub blending_lynx: Blending,
    #[serde(default)]
    pub blending_pokemini: Blending,
    #[serde(default)]
    pub blending_pico8: Blending,
    #[serde(default)]
    pub blending_neogeo: Blending,
    #[serde(default)]
    pub blending_pce: Blending,
    #[serde(default)]
    pub blending_psx: Blending,
    /// LCD Effect of each supported handheld (Systems > [system] > LCD Effect).
    #[serde(default)]
    pub lcd_effect_gba: LcdEffect,
    #[serde(default)]
    pub lcd_effect_gbc: LcdEffect,
    #[serde(default)]
    pub lcd_effect_gb: LcdEffect,
    #[serde(default)]
    pub lcd_effect_gg: LcdEffect,
    #[serde(default)]
    pub lcd_effect_ngp: LcdEffect,
    #[serde(default)]
    pub lcd_effect_ws: LcdEffect,
    #[serde(default)]
    pub lcd_effect_lynx: LcdEffect,
    /// Mega Drive: Sp00kyFox's GDAPT blends the dithering games used for
    /// transparency (Systems > Mega Drive > Dither Blending).
    #[serde(default)]
    pub dither_blend_md: bool,
    /// GBA Video carts (game code M...) have their own Screen: Shader,
    /// Upscaler, Color Correction, and no LCD Effect or Frame Blending
    /// (Siham 2026-11-10).
    #[serde(default = "shader_gbav_default")]
    pub shader_gbav: Shader,
    #[serde(default)]
    pub upscaler_gbav: Upscaler,
    #[serde(default)]
    pub colour_correction_gbav: bool,
    /// One-time move of 2.3.0-beta7's Anime4K Fast default to FSR.
    #[serde(default)]
    pub gbav_fsr: bool,
}
fn shader_gbav_default() -> Shader { Shader::Lcd3x }
fn shader_sms_default() -> Shader { Shader::ZfastCrt }
fn shader_gg_default() -> Shader { Shader::Lcd3x }
fn shader_ws_default() -> Shader { Shader::Lcd3x }
fn shader_off() -> Shader { Shader::Off }
fn bezel_none() -> Bezel { Bezel::None }
fn blending_ws_default() -> Blending { Blending::Mix }
/// A 3.0 handheld's LCD shader on a fresh install.
fn lcd_3_0_default(platform: slot_store::Platform) -> Shader {
    match platform {
        slot_store::Platform::Pokemini => Shader::Off,
        // LCD3x on every LCD handheld (Siham 2026-11-21).
        _ => Shader::Lcd3x,
    }
}
/// Game Info's ALL: the title, system and time played (Siham 2026-12-11).
fn rotate_game_info_default() -> u8 { 3 }

impl Default for Settings {
    fn default() -> Self {
        // Historical defaults for serde's partial legacy JSON. Do not change:
        // old installs may omit fields and still need their prior values.
        Self { ff_speed: 2, ff_sound: true, colour_correction: false,
            rumble: true, rumble_level: 3, shader_gba: Shader::Off, shader_gb: Shader::Off,
            shader_gbc: Shader::Off,
            shader_nes: Shader::ZfastCrt, shader_snes: Shader::ZfastCrt,
            shader_md: Shader::ZfastCrt,
            shader_sms: Shader::ZfastCrt, shader_gg: Shader::Lcd3x,
            shader_ngp: Shader::Lcd3x, shader_ws: Shader::Lcd3x,
            shader_lynx: Shader::Lcd3x, shader_pokemini: Shader::Off, shader_pico8: Shader::Off,
            shader_neogeo: Shader::ZfastCrt, shader_pce: Shader::ZfastCrt,
            shader_psx: Shader::ZfastCrt,
            colour_correction_gba: false, colour_correction_gb: false,
            colour_correction_gbc: false,
            bezel_gba: Bezel::None, bezel_gbc: Bezel::Default, bezel_gb: Bezel::Default,
            bezel_nes: Bezel::Nes, bezel_snes: Bezel::Snes, bezel_md: Bezel::GenesisClassic,
            bezel_sms: Bezel::WatomskMasterSystem, bezel_gg: Bezel::GameGear, bezel_ngp: Bezel::NgpAuto,
            bezel_ws: Bezel::WsAuto, bezel_lynx: Bezel::Lynx, bezel_pokemini: Bezel::PokemonMini,
            bezel_neogeo: Bezel::NeoGeo, bezel_pce: Bezel::PceAuto, bezel_pico8: Bezel::Pico8Pocket,
            bezel_psx: Bezel::None,
            gb_palettes: false, gb_palette: 1, rewind: true,
            rewind_speed: 2,
            turbo: true, eject_save: true,
            show_fps: false, responsive_loop: false,
            run_ahead_frames: 0,
            show_wifi: false, show_bluetooth: false, show_integrations: false,
            time_format: TimeFormat::TwentyFourHour,
            clock_on_top: false, icons_on_bottom: false, clock_hidden: false, icons_hidden: false, apps_running_only: false,
            rotate_game_cover: 1, rotate_shelf_cover: 0, rotate_dim: 2, rotate_sleep: 1,
            rotate_animations: true,
            rotate_game_info: rotate_game_info_default(),
            cart_studio_size: 0,
            status_opt_in_v2: true, wallpaper: WallpaperPick::Default,
            wallpaper_shelves: Default::default(),
            wallpaper_look: WallpaperLook::default(),
            wallpaper_shelf_looks: Default::default(),
            wallpaper_tint: WallpaperTint::Off, appearance: Appearance::DARK,
            show_recents: false, show_titles: false, volume: 100, shelves_grid: false, shelves_off: false, test_shelf: false, cart_shadow: 1, touchscreen: true, home_bezel_three_two: false,
            pokemini_lcd_filter: 0,
            no_sprite_limit_sms: false, no_sprite_limit_gg: false, ngp_language: 0,
            ws_palette: 0, pokemini_palette: 0, pokemini_lcd_mode: 0,
            hide_left_bar_sms: false, hide_left_bar_nes: false, fm_off_sms: false, ws_language: 0,
            pokemini_no_shake: false, neogeo_bios: 0, neogeo_region: 1, pce_six_buttons: false,
            android_auto: true, android_all_apps: false, android_close_on_eject: false,
            android_slot_press: PRESS_DEFAULT,
            android_hide_recents: false,
            crt_vignette: [0; 6], crt_curvature: [0; 6],
            crt_vignette_psx: 0, crt_curvature_psx: 0,
            nes_audio_filter: false, md_fm_nuked: false, ws_audio_filter: false,
            gb_palette_twb64: false, gb_overlays_watomsk: false,
            simpletex_gba_colour: false, lcd_3_0: false, lcd3x_3_0: false, side_bars_3_0: false,
            own_bezels_room: false, bezels_3_2: false, bezels_3_2_2: false, custom_overlays: Default::default(), custom_shaders: Default::default(), defaults_3_2_1: false,
            blending_gba: Blending::Off, blending_gbc: Blending::Off, blending_gb: Blending::Off,
            blending_nes: Blending::Off, blending_snes: Blending::Off, blending_md: Blending::Off,
            blending_sms: Blending::Off, blending_gg: Blending::Off,
            blending_ngp: Blending::Off, blending_ws: Blending::Mix,
            blending_lynx: Blending::Off, blending_pokemini: Blending::Off,
            blending_pico8: Blending::Off,
            blending_neogeo: Blending::Off, blending_pce: Blending::Off,
            blending_psx: Blending::Off,
            lcd_effect_gba: LcdEffect::Off, lcd_effect_gbc: LcdEffect::Off, lcd_effect_gb: LcdEffect::Off,
            lcd_effect_gg: LcdEffect::Off, lcd_effect_ngp: LcdEffect::Off,
            lcd_effect_ws: LcdEffect::Off, lcd_effect_lynx: LcdEffect::Off,
            dither_blend_md: false,
            shader_gbav: Shader::Lcd3x, upscaler_gbav: Upscaler::Fsr,
            colour_correction_gbav: false, gbav_fsr: false }
    }
}
impl Settings {
    /// How strong the cart shadow is: 0.0 for OFF up to 1.0 for STRONG.
    pub fn cart_shadow_strength(&self) -> f32 {
        CART_SHADOW_STRENGTH[usize::from(self.cart_shadow.min(CART_SHADOW_LEVELS - 1))]
    }
    /// Defaults for a truly fresh KONKR install only. The serde Default above
    /// is intentionally the legacy baseline for existing, sometimes partial,
    /// settings JSON. Changing it would silently reset old users' choices.
    pub fn first_install_defaults() -> Self {
        Self {
            wallpaper: WallpaperPick::None,
            // The clock and battery at the top with the icons, like a phone
            // (Siham 2026-11-09); upgrades keep theirs on the bar.
            clock_on_top: true,
            shader_gba: Shader::Lcd3x,
            shader_gbc: Shader::Lcd3x,
            shader_gb: Shader::Lcd3x,
            // Watomsk's frames, wherever the screen leaves room beside the
            // picture (3:2, 4:3, 16:9; Siham 2026-11-04).
            bezel_gbc: Bezel::Color,
            bezel_gb: Bezel::Pocket,
            // Shown only where the GBA picture leaves room (not the KONKR).
            bezel_gba: Bezel::GbaClassic,
            gb_palettes: true,
            gb_palette: GB_PALETTE_TWB64_GAME_COM,
            ff_speed: 3,
            rewind_speed: 3,
            turbo: false,
            // Frame Pacing NATIVE: RetroArch's loop, smoother than RetroArch
            // itself on the KONKR (1.2.3 beta22 captures).
            responsive_loop: false,
            run_ahead_frames: 0,
            home_bezel_three_two: true,
            gb_palette_twb64: true,
            gb_overlays_watomsk: true,
            crt_vignette: VIGNETTE_3_2_1,
            crt_vignette_psx: 15,
            defaults_3_2_1: true,
            simpletex_gba_colour: true,
            lcd_3_0: true,
            lcd3x_3_0: true,
            // Leave NES side bars and Master System left bar visible by default.
            // These are user choices, not automatic cropping.
            hide_left_bar_nes: false,
            hide_left_bar_sms: false,
            side_bars_3_0: true,
            gbav_fsr: true,
            ..Self::default()
        }
    }
    /// Device-local first-install defaults: LCD3x on every screen (Siham
    /// 2026-11-04); Frame Pacing RESPONSIVE everywhere but on the KONKR,
    /// which keeps NATIVE (Siham 2026-11-05): with RESPONSIVE every shader
    /// keeps up on the weaker GPUs (Retroid Pocket Classic and others).
    pub fn first_install_defaults_for_device(device: Device) -> Self {
        let mut defaults = Self::first_install_defaults();
        defaults.responsive_loop = !device.konkr;
        if device.three_two { defaults.home_bezels_off(); }
        defaults
    }
    /// NES, SNES and Mega Drive without an overlay.
    fn home_bezels_off(&mut self) {
        self.bezel_nes = Bezel::None;
        self.bezel_snes = Bezel::None;
        self.bezel_md = Bezel::None;
    }
    /// Existing Settings.json always wins, including an explicit NATIVE choice.
    /// Only a missing or unreadable first-install configuration gets a
    /// model-specific default; never rewrite the file just to apply a default.
    pub fn load_for_device(dir: &Path, device: Device) -> Self {
        let main = fs::read(dir.join(NAME)).ok();
        // This handheld's own values go in first, so the migrations below
        // see them as they would have before 2.5.
        let s = main.map(|b| DeviceSettings::merged(dir, b))
            .and_then(|b| {
                let old_json=serde_json::from_slice::<serde_json::Value>(&b).ok();
                let had_wallpaper_choice=old_json.as_ref()
                    .is_some_and(|v|v.get("wallpaper").is_some());
                Self::lenient(&b).map(|mut s| {
                    // Critical: prior U1/RC1 stored a shared GB/GBC shader and
                    // shared color correction. Copy those values *once* into
                    // independent fields, never reset the user's preferences.
                    if let Some(json)=old_json.as_ref() {
                        if json.get("shader_gbc").is_none() {s.shader_gbc=s.shader_gb;}
                        for (name,platform) in [
                            ("colour_correction_gba", slot_store::Platform::Gba),
                            ("colour_correction_gb", slot_store::Platform::Gb),
                            ("colour_correction_gbc", slot_store::Platform::Gbc),
                        ] {
                            if json.get(name).is_none() {
                                s.set_colour_for(platform,s.colour_correction);
                            }
                        }
                        if legacy_pacing_is_native(json) { s.responsive_loop=false; }
                        if s.appearance == Appearance::DARK {
                            if let Some(theme) = json.get(THEME_KEY).and_then(serde_json::Value::as_str)
                                .and_then(Appearance::of) {
                                s.appearance = theme;
                            } else if json.get(OLED_KEY).and_then(serde_json::Value::as_bool) == Some(true) {
                                s.appearance = Appearance::OLED;
                            }
                        }
                        if s.wallpaper == WallpaperPick::Default
                            && json.get(THEME_WALLPAPER_KEY).and_then(serde_json::Value::as_bool) == Some(true) {
                            s.wallpaper = WallpaperPick::None;
                        }
                    }
                    // Beta RC1 imported user.png but lacked an option to turn
                    // it off. Preserve that picture on update to U1 instead
                    // of silently replacing it with Slot's bundled default.
                    if !had_wallpaper_choice &&
                        dir.join("Wallpapers/user.png").is_file() {
                        s.wallpaper=WallpaperPick::File("user.png".into());
                    }
                    s.adopt_shelf_wallpapers(dir);
                    s.adopt_wallpaper_looks();
                    s
                })
            })
            .map(|mut s| {
                if !SPEEDS.contains(&s.ff_speed) { s.ff_speed = 2; }
                if s.shader_gba == Shader::Grid { s.shader_gba = Shader::LcdGridV2; }
                if !Shader::GBA.contains(&s.shader_gba) { s.shader_gba = Shader::Off; }
                if !Shader::GBA.contains(&s.shader_gbav) { s.shader_gbav = Shader::Lcd3x; }
                if !Shader::DMG.contains(&s.shader_gb) { s.shader_gb = Shader::Off; }
                if !Shader::GBC.contains(&s.shader_gbc) { s.shader_gbc = Shader::Off; }
                for shader in [&mut s.shader_nes, &mut s.shader_snes, &mut s.shader_md,
                    &mut s.shader_sms, &mut s.shader_neogeo, &mut s.shader_pce] {
                    if !Shader::HOME.contains(shader) { *shader = Shader::ZfastCrt; }
                }
                use slot_store::Platform as P;
                for platform in [P::Gg, P::Ngp, P::Ws, P::Lynx, P::Pokemini, P::Pico8] {
                    if !Shader::list_3_0(platform).contains(&s.shader_for(platform)) {
                        s.set_shader_for(platform, Shader::Off);
                    }
                }
                // Once: the 3.0 betas' handhelds left with no shader take
                // their LCD defaults (Siham 2026-11-21).
                if !s.lcd_3_0 {
                    for platform in [P::Gg, P::Ngp, P::Ws, P::Lynx] {
                        if s.shader_for(platform) == Shader::Off {
                            s.set_shader_for(platform, lcd_3_0_default(platform));
                        }
                    }
                    if s.blending_ws == Blending::Off { s.blending_ws = Blending::Mix; }
                    s.lcd_3_0 = true;
                }
                // Once: rc1's defaults (LCD Grid v2, LCD1x on the WonderSwan)
                // become LCD3x (Siham 2026-11-21); any other choice stays.
                if !s.lcd3x_3_0 {
                    for platform in [P::Gg, P::Ngp, P::Lynx] {
                        if s.shader_for(platform) == Shader::LcdGridV2 {
                            s.set_shader_for(platform, Shader::Lcd3x);
                        }
                    }
                    if s.shader_ws == Shader::Lcd1x { s.shader_ws = Shader::Lcd3x; }
                    s.lcd3x_3_0 = true;
                }
                // Mark the historical side-bar migration complete, but never
                // change what an existing user chose (including rc5 installs).
                // New installs already default to visible side bars.
                if !s.side_bars_3_0 { s.side_bars_3_0 = true; }
                if s.gb_palette as usize >= GbPalette::COUNT { s.gb_palette = 1; }
                if !REWIND_SPEEDS.contains(&s.rewind_speed) { s.rewind_speed = 2; }
                if s.run_ahead_frames > 2 { s.run_ahead_frames = 0; }
                // Before this version all three toggles defaulted ON.
                // A previously written settings file therefore isn't proof
                // that the user chose to permit status probing. One-time
                // safe migration, without touching any other preference.
                if !s.status_opt_in_v2 {
                    s.show_wifi = false;
                    s.show_bluetooth = false;
                    s.show_integrations = false;
                    s.status_opt_in_v2 = true;
                }
                // Once: on 3:2 the home consoles' overlays were on by
                // default in the betas; they now start without one.
                if !s.home_bezel_three_two {
                    if device.three_two { s.home_bezels_off(); }
                    s.home_bezel_three_two = true;
                }
                // Once: Game Boy carts that still wore the old default
                // (GBC Green) move to the new one, TWB64 Game.com.
                if !s.gb_palette_twb64 {
                    if s.gb_palette == GB_PALETTE_GBC_GREEN {
                        s.gb_palette = GB_PALETTE_TWB64_GAME_COM;
                    }
                    s.gb_palette_twb64 = true;
                }
                // Once: GBA Video's Upscaler default is FSR, not 2.3.0-beta7's
                // Anime4K Fast (Siham 2026-11-10); a game's own choice stays.
                if !s.gbav_fsr {
                    s.upscaler_gbav = Upscaler::Fsr;
                    s.gbav_fsr = true;
                }
                // Once: GB/GBC overlays left OFF take Watomsk's frames, the
                // new default; a later OFF is kept.
                if !s.gb_overlays_watomsk {
                    if s.bezel_gb == Bezel::None { s.bezel_gb = Bezel::Gb; }
                    if s.bezel_gbc == Bezel::None { s.bezel_gbc = Bezel::Color; }
                    s.gb_overlays_watomsk = true;
                }
                // Once (3.2.1): the Game Boy Pocket overlay is the Game
                // Boy's default, Vignette +5 the home consoles' (not the Neo
                // Geo's); another choice already made stays.
                if !s.defaults_3_2_1 {
                    if s.bezel_gb == Bezel::Gb { s.bezel_gb = Bezel::Pocket; }
                    for (now, new) in s.crt_vignette.iter_mut().zip(VIGNETTE_3_2_1) {
                        if *now == 0 { *now = new; }
                    }
                    s.defaults_3_2_1 = true;
                }
                // Once: Simpletex on the GBA no longer has its own GBA
                // Color; a player who used it keeps colours close to before.
                if !s.simpletex_gba_colour {
                    if s.shader_gba == Shader::SimpletexGba {
                        s.colour_correction_gba = true;
                    }
                    s.simpletex_gba_colour = true;
                }
                s
            }).unwrap_or_else(|| Self::first_install_defaults_for_device(device));
        // What belongs to this handheld (its screen, chip and buttons) is
        // its own, whatever the slot. folder brought (Siham 2026-11-16).
        match DeviceSettings::load(dir) {
            Some(_) => {}
            None => {
                // First 2.5 start on this handheld: its values so far are its own.
                let _ = DeviceSettings::of(&s).save(dir);
                crate::emulation::EmulationProfile::keep_device_fields_once(dir);
            }
        }
        s
    }
    /// The old Shelf wallpaper becomes each shelf's own: a shelf with its
    /// Wallpapers/<shelf>.png keeps it, the others show Default, as they did.
    fn adopt_shelf_wallpapers(&mut self, root: &Path) {
        if self.wallpaper != WallpaperPick::Shelf { return; }
        for (index, key) in crate::wallpaper::SHELF_KEYS.iter().enumerate() {
            if let Some(file) = crate::wallpaper::for_shelf(root, index) {
                self.wallpaper_shelves.entry((*key).to_string())
                    .or_insert(WallpaperPick::File(file));
            }
        }
        self.wallpaper = WallpaperPick::Default;
    }
    /// The settings in `bytes`, each on its own: a value this version does
    /// not know (written by a newer one on a handheld sharing the slot.
    /// folder) goes back to its default alone, every other value kept.
    fn lenient(bytes: &[u8]) -> Option<Self> {
        if let Ok(whole) = serde_json::from_slice::<Self>(bytes) { return Some(whole); }
        let serde_json::Value::Object(fields) = serde_json::from_slice::<serde_json::Value>(bytes).ok()?
            else { return None };
        let mut kept = serde_json::Map::new();
        let mut dropped = Vec::new();
        for (key, value) in fields {
            let alone = serde_json::Value::Object([(key.clone(), value.clone())].into_iter().collect());
            if serde_json::from_value::<Self>(alone).is_ok() { kept.insert(key, value); }
            else { dropped.push(key); }
        }
        crate::log_warn(&format!("Settings: unknown values back to their defaults: {}", dropped.join(", ")));
        serde_json::from_value(serde_json::Value::Object(kept)).ok()
    }

    /// Default Blur, Default Halo and slot. Blur become Default or slot. with
    /// that Blur or Halo, and Wallpaper Tint each image's Darken, for General
    /// and every shelf (2.5, Siham 2026-11-19).
    fn adopt_wallpaper_looks(&mut self) {
        fn retire(pick: &mut WallpaperPick, look: &mut WallpaperLook) {
            let (to, blur, halo) = match pick {
                WallpaperPick::Blur => (WallpaperPick::Default, WallpaperLook::OLD_DEFAULT_BLUR, 0),
                WallpaperPick::Halo => (WallpaperPick::Default, 0, WallpaperLook::OLD_HALO),
                WallpaperPick::SlotBlur => (WallpaperPick::Slot, WallpaperLook::OLD_SLOT_BLUR, 0),
                _ => return,
            };
            *pick = to;
            if look.blur == 0 { look.blur = blur; }
            if look.halo == 0 { look.halo = halo; }
        }
        let darken = self.wallpaper_tint.darken();
        self.wallpaper_tint = WallpaperTint::Off;
        retire(&mut self.wallpaper, &mut self.wallpaper_look);
        if darken > 0 && self.wallpaper_look.darken == 0 { self.wallpaper_look.darken = darken; }
        let Self { wallpaper_shelves, wallpaper_shelf_looks, .. } = self;
        for (key, pick) in wallpaper_shelves.iter_mut() {
            let look = wallpaper_shelf_looks.entry(key.clone()).or_default();
            retire(pick, look);
            if darken > 0 && look.darken == 0 && matches!(pick, WallpaperPick::File(_)) {
                look.darken = darken;
            }
        }
        wallpaper_shelf_looks.retain(|_, look| *look != WallpaperLook::default());
    }
    /// The look shelf `shelf` shows: its own with a wallpaper of its own,
    /// else General's.
    pub fn look_on(&self, shelf: usize) -> WallpaperLook {
        if self.shelf_wallpaper(shelf).is_none() { return self.wallpaper_look; }
        crate::wallpaper::SHELF_KEYS.get(shelf)
            .and_then(|key| self.wallpaper_shelf_looks.get(*key)).copied().unwrap_or_default()
    }
    /// General's look (None) or a shelf's own, to change.
    pub fn set_look(&mut self, shelf: Option<usize>, look: WallpaperLook) {
        let Some(shelf) = shelf else { self.wallpaper_look = look; return };
        let Some(key) = crate::wallpaper::SHELF_KEYS.get(shelf) else { return };
        if look == WallpaperLook::default() { self.wallpaper_shelf_looks.remove(*key); }
        else { self.wallpaper_shelf_looks.insert((*key).to_string(), look); }
    }
    /// A shelf's own wallpaper, None when it shows General's.
    pub fn shelf_wallpaper(&self, shelf: usize) -> Option<&WallpaperPick> {
        crate::wallpaper::SHELF_KEYS.get(shelf).and_then(|key| self.wallpaper_shelves.get(*key))
    }
    /// Slot Cap Press as it acts: the player's choice, else KEEP OPEN on a
    /// centre button, NONE on another slot cap (3.5.0-rc2).
    pub fn android_press(&self, centre_button: bool) -> u8 {
        match self.android_slot_press {
            PRESS_NONE | PRESS_KEEP_OPEN | PRESS_CLOSE_GAME => self.android_slot_press,
            _ if centre_button => PRESS_KEEP_OPEN,
            _ => PRESS_NONE,
        }
    }
    /// What shelf `shelf` shows: its own wallpaper, else General's.
    pub fn wallpaper_on(&self, shelf: usize) -> &WallpaperPick {
        self.shelf_wallpaper(shelf).unwrap_or(&self.wallpaper)
    }
    pub fn set_shelf_wallpaper(&mut self, shelf: usize, pick: Option<WallpaperPick>) {
        let Some(key) = crate::wallpaper::SHELF_KEYS.get(shelf) else { return };
        match pick {
            Some(pick) => { self.wallpaper_shelves.insert((*key).to_string(), pick); }
            None => { self.wallpaper_shelves.remove(*key); }
        }
    }
    #[cfg(test)]
    pub fn load(dir: &Path) -> Self {
        Self::load_for_device(dir, Device::KONKR)
    }
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        DeviceSettings::of(self).save(dir)?;
        // A version from before OLED reads the whole file or none of it: an
        // appearance it doesn't know would reset every setting. Any theme
        // but Dark, Light and Original is written as Dark plus a key such a
        // version ignores, so it keeps every setting and shows Dark. OLED
        // also keeps its own key, which the versions from 2.4 to 3.3 read.
        let bytes = if !Appearance::EVERY_VERSION_KNOWS.contains(&self.appearance) {
            let older = Self { appearance: Appearance::DARK, ..self.clone() };
            let mut json = serde_json::to_value(&older).map_err(io::Error::other)?;
            json[THEME_KEY] = serde_json::json!(self.appearance.id());
            if self.appearance == Appearance::OLED { json[OLED_KEY] = serde_json::json!(true); }
            serde_json::to_vec_pretty(&json)
        } else {
            serde_json::to_vec_pretty(&self)
        }.map_err(io::Error::other)?;
        // Durable like battery saves: a power cut must never leave an empty
        // Settings.json that silently resets every preference.
        slot_store::atomic_write(&dir.join(NAME), &bytes)
    }
    pub fn shader_for(&self, platform: slot_store::Platform)->Shader {
        match platform {
            slot_store::Platform::Gba=>self.shader_gba,
            slot_store::Platform::Gbc=>self.shader_gbc,
            slot_store::Platform::Gb=>self.shader_gb,
            slot_store::Platform::Nes=>self.shader_nes,
            slot_store::Platform::Snes=>self.shader_snes,
            slot_store::Platform::Md=>self.shader_md,
            slot_store::Platform::Sms=>self.shader_sms,
            slot_store::Platform::Gg=>self.shader_gg,
            slot_store::Platform::Ngp=>self.shader_ngp,
            slot_store::Platform::Ws=>self.shader_ws,
            slot_store::Platform::Lynx=>self.shader_lynx,
            slot_store::Platform::Pokemini=>self.shader_pokemini,
            slot_store::Platform::Pico8=>self.shader_pico8,
            slot_store::Platform::NeoGeo=>self.shader_neogeo,
            slot_store::Platform::Pce=>self.shader_pce,
            slot_store::Platform::Psx=>self.shader_psx,
            // An Android game draws itself: slot. puts no shader on it.
            slot_store::Platform::Android=>Shader::Off,
        }
    }
    pub fn set_shader_for(&mut self,platform:slot_store::Platform,shader:Shader) {
        match platform {
            slot_store::Platform::Gba=>self.shader_gba=shader,
            slot_store::Platform::Gbc=>self.shader_gbc=shader,
            slot_store::Platform::Gb=>self.shader_gb=shader,
            slot_store::Platform::Nes=>self.shader_nes=shader,
            slot_store::Platform::Snes=>self.shader_snes=shader,
            slot_store::Platform::Md=>self.shader_md=shader,
            slot_store::Platform::Sms=>self.shader_sms=shader,
            slot_store::Platform::Gg=>self.shader_gg=shader,
            slot_store::Platform::Ngp=>self.shader_ngp=shader,
            slot_store::Platform::Ws=>self.shader_ws=shader,
            slot_store::Platform::Lynx=>self.shader_lynx=shader,
            slot_store::Platform::Pokemini=>self.shader_pokemini=shader,
            slot_store::Platform::Pico8=>self.shader_pico8=shader,
            slot_store::Platform::NeoGeo=>self.shader_neogeo=shader,
            slot_store::Platform::Pce=>self.shader_pce=shader,
            slot_store::Platform::Psx=>self.shader_psx=shader,
            slot_store::Platform::Android=>{}
        }
    }
    /// The Shader row's key of a home console (47 NES, 48 SNES, 49 MD,
    /// 110 Master System, 111 Game Gear, 115 Neo Geo Pocket, 116 WonderSwan,
    /// 120 Lynx, 121 Pokemon mini).
    /// A home console's Vignette (`curve` false) or Curvature row key.
    pub fn crt_key(platform: slot_store::Platform, curve: bool) -> Option<usize> {
        if platform == slot_store::Platform::Psx {
            return Some(if curve { CURVATURE_PSX_KEY } else { VIGNETTE_PSX_KEY });
        }
        let at = CRT_PLATFORMS.iter().position(|p| *p == platform)?;
        Some(if curve { CURVATURE_NES_KEY } else { VIGNETTE_NES_KEY } + at)
    }
    pub fn crt_platform(key: usize) -> Option<(slot_store::Platform, bool)> {
        match key {
            VIGNETTE_NES_KEY..=CURVATURE_PCE_KEY => {
                let at = key - VIGNETTE_NES_KEY;
                Some((CRT_PLATFORMS[at % 6], at >= 6))
            }
            VIGNETTE_PSX_KEY => Some((slot_store::Platform::Psx, false)),
            CURVATURE_PSX_KEY => Some((slot_store::Platform::Psx, true)),
            _ => None,
        }
    }
    /// Vignette or Curvature's saved code (crt_level reads it).
    pub fn crt_look(&self, platform: slot_store::Platform, curve: bool) -> u8 {
        if platform == slot_store::Platform::Psx {
            return (if curve { self.crt_curvature_psx } else { self.crt_vignette_psx }).min(20);
        }
        let Some(at) = CRT_PLATFORMS.iter().position(|p| *p == platform) else { return 0 };
        (if curve { self.crt_curvature[at] } else { self.crt_vignette[at] }).min(20)
    }
    pub fn set_crt_look(&mut self, platform: slot_store::Platform, curve: bool, value: u8) {
        let value = value.min(20);
        if platform == slot_store::Platform::Psx {
            if curve { self.crt_curvature_psx = value } else { self.crt_vignette_psx = value }
            return;
        }
        let Some(at) = CRT_PLATFORMS.iter().position(|p| *p == platform) else { return };
        if curve { self.crt_curvature[at] = value } else { self.crt_vignette[at] = value }
    }
    pub fn home_shader_key(platform:slot_store::Platform)->Option<usize> {
        match platform {
            slot_store::Platform::Nes=>Some(47),
            slot_store::Platform::Snes=>Some(48),
            slot_store::Platform::Md=>Some(49),
            slot_store::Platform::Sms=>Some(SHADER_SMS_KEY),
            slot_store::Platform::Gg=>Some(SHADER_GG_KEY),
            slot_store::Platform::Ngp=>Some(SHADER_NGP_KEY),
            slot_store::Platform::Ws=>Some(SHADER_WS_KEY),
            slot_store::Platform::Lynx=>Some(SHADER_LYNX_KEY),
            slot_store::Platform::Pokemini=>Some(SHADER_POKEMINI_KEY),
            slot_store::Platform::Pico8=>Some(SHADER_PICO8_KEY),
            slot_store::Platform::NeoGeo=>Some(SHADER_NEOGEO_KEY),
            slot_store::Platform::Pce=>Some(SHADER_PCE_KEY),
            slot_store::Platform::Psx=>Some(SHADER_PSX_KEY),
            _=>None,
        }
    }
    /// What a game played on PokeDaisy starts from (Siham 2026-11-27,
    /// from her KPA's pages): Simpletex on the Game Boy and Game Boy Color,
    /// LCD3x on the GBA, Pixel Transparency, no Frame Blending nor Color
    /// Correction, the Game Boy's palette on. What the game is given in its
    /// own pause menu stays its own; Settings > Systems is the other cores'.
    pub fn apply_pokedaisy_defaults(&mut self, platform: slot_store::Platform) {
        use slot_store::Platform::*;
        match platform {
            Gb => { self.shader_gb = Shader::Simpletex; self.gb_palettes = true; }
            Gbc => self.shader_gbc = Shader::Simpletex,
            Gba => self.shader_gba = Shader::Lcd3x,
            _ => return,
        }
        self.set_lcd_effect_for(platform, POKEDAISY_LCD_EFFECT);
        self.set_colour_for(platform, false);
        match platform {
            Gb => self.blending_gb = Blending::Off,
            Gbc => self.blending_gbc = Blending::Off,
            _ => self.blending_gba = Blending::Off,
        }
    }
    pub fn colour_for(&self,platform:slot_store::Platform)->bool {
        match platform {
            slot_store::Platform::Gba=>self.colour_correction_gba,
            slot_store::Platform::Gbc=>self.colour_correction_gbc,
            slot_store::Platform::Gb=>self.colour_correction_gb,
            _=>false,
        }
    }
    /// The Settings key of a system's Frame Blending row (60..=65, then
    /// 112 Master System, 113 Game Gear, 117 Neo Geo Pocket, 118 WonderSwan,
    /// 122 Lynx, 123 Pokemon mini).
    pub fn blending_key(platform: slot_store::Platform) -> usize {
        use slot_store::Platform::*;
        match platform { Gba => 60, Gbc => 61, Gb => 62, Nes => 63, Snes => 64, Md => 65,
            Sms => BLENDING_SMS_KEY, Gg => BLENDING_GG_KEY,
            Ngp => BLENDING_NGP_KEY, Ws => BLENDING_WS_KEY,
            Lynx => BLENDING_LYNX_KEY, Pokemini => BLENDING_POKEMINI_KEY,
            Pico8 => BLENDING_PICO8_KEY,
            NeoGeo => BLENDING_NEOGEO_KEY, Pce => BLENDING_PCE_KEY,
            Psx => BLENDING_PSX_KEY,
            // No Frame Blending row: a key no row has.
            Android => usize::MAX }
    }

    /// The system a Frame Blending key belongs to.
    pub fn blending_platform(key: usize) -> Option<slot_store::Platform> {
        slot_store::Platform::ALL.into_iter().find(|p| Self::blending_key(*p) == key)
    }

    pub(crate) fn blending_mut(&mut self, platform: slot_store::Platform) -> &mut Blending {
        use slot_store::Platform::*;
        match platform {
            Gba => &mut self.blending_gba, Gbc => &mut self.blending_gbc, Gb => &mut self.blending_gb,
            Nes => &mut self.blending_nes, Snes => &mut self.blending_snes, Md => &mut self.blending_md,
            Sms => &mut self.blending_sms, Gg => &mut self.blending_gg,
            Ngp => &mut self.blending_ngp, Ws => &mut self.blending_ws,
            Lynx => &mut self.blending_lynx, Pokemini => &mut self.blending_pokemini,
            Pico8 => &mut self.blending_pico8,
            NeoGeo => &mut self.blending_neogeo, Pce => &mut self.blending_pce,
            Psx => &mut self.blending_psx,
            // Never shown for Android: PICO-8's, which no Android game reads.
            Android => &mut self.blending_pico8,
        }
    }

    /// LCD Effects apply only to the handhelds using slot.'s LCD shaders.
    /// PokeMini already simulates its own LCD in the core.
    pub fn lcd_effect_key(platform: slot_store::Platform) -> Option<usize> {
        use slot_store::Platform::*;
        match platform {
            Gba => Some(66), Gbc => Some(67), Gb => Some(68),
            Gg => Some(LCD_EFFECT_GG_KEY), Ngp => Some(LCD_EFFECT_NGP_KEY),
            Ws => Some(LCD_EFFECT_WS_KEY), Lynx => Some(LCD_EFFECT_LYNX_KEY),
            _ => None,
        }
    }

    pub fn lcd_effect_platform(key: usize) -> Option<slot_store::Platform> {
        use slot_store::Platform::*;
        match key {
            66 => Some(Gba), 67 => Some(Gbc), 68 => Some(Gb),
            LCD_EFFECT_GG_KEY => Some(Gg), LCD_EFFECT_NGP_KEY => Some(Ngp),
            LCD_EFFECT_WS_KEY => Some(Ws), LCD_EFFECT_LYNX_KEY => Some(Lynx),
            _ => None,
        }
    }

    /// LCD Effect, or Mega Drive's Dither Blending.
    pub fn look_key(platform: slot_store::Platform) -> Option<usize> {
        if platform == slot_store::Platform::Md { Some(69) }
        else { Self::lcd_effect_key(platform) }
    }

    pub fn lcd_effect_for(&self, platform: slot_store::Platform) -> LcdEffect {
        use slot_store::Platform::*;
        match platform {
            Gba => self.lcd_effect_gba, Gbc => self.lcd_effect_gbc, Gb => self.lcd_effect_gb,
            Gg => self.lcd_effect_gg, Ngp => self.lcd_effect_ngp,
            Ws => self.lcd_effect_ws, Lynx => self.lcd_effect_lynx,
            _ => LcdEffect::Off,
        }
    }

    pub fn set_lcd_effect_for(&mut self, platform: slot_store::Platform, value: LcdEffect) {
        use slot_store::Platform::*;
        match platform {
            Gba => self.lcd_effect_gba = value, Gbc => self.lcd_effect_gbc = value,
            Gb => self.lcd_effect_gb = value,
            Gg => self.lcd_effect_gg = value, Ngp => self.lcd_effect_ngp = value,
            Ws => self.lcd_effect_ws = value, Lynx => self.lcd_effect_lynx = value,
            _ => {}
        }
    }

    pub fn blending_for(&self, platform: slot_store::Platform) -> Blending {
        use slot_store::Platform::*;
        match platform {
            Gba => self.blending_gba, Gbc => self.blending_gbc, Gb => self.blending_gb,
            Nes => self.blending_nes, Snes => self.blending_snes, Md => self.blending_md,
            Sms => self.blending_sms, Gg => self.blending_gg,
            Ngp => self.blending_ngp, Ws => self.blending_ws,
            Lynx => self.blending_lynx, Pokemini => self.blending_pokemini,
            Pico8 => self.blending_pico8,
            NeoGeo => self.blending_neogeo, Pce => self.blending_pce,
            Psx => self.blending_psx,
            Android => Blending::default(),
        }
    }

    /// What a GBA Video cart plays with: its own Shader and Color
    /// Correction in the GBA fields, no LCD Effect, no Frame Blending.
    pub fn as_gba_video(&self) -> Settings {
        let mut video = self.clone();
        video.shader_gba = self.shader_gbav;
        // A GBA Video cart keeps slot.'s own shaders (its Upscaler).
        video.set_custom_shader_for(slot_store::Platform::Gba, None);
        video.set_colour_for(slot_store::Platform::Gba, self.colour_correction_gbav);
        video.lcd_effect_gba = LcdEffect::Off;
        video.blending_gba = Blending::Off;
        video
    }
    pub fn set_colour_for(&mut self,platform:slot_store::Platform,value:bool) {
        match platform {
            slot_store::Platform::Gba=>{
                self.colour_correction_gba=value;
                self.colour_correction=value; // compatibility with old JSON
            },
            slot_store::Platform::Gbc=>self.colour_correction_gbc=value,
            slot_store::Platform::Gb=>self.colour_correction_gb=value,
            _=>{}
        }
    }
    pub fn bezel_for(&self,platform:slot_store::Platform)->Bezel {
        match platform {
            // GBA's old ON is its classic Watomsk frame.
            slot_store::Platform::Gba=>match self.bezel_gba {
                Bezel::Default=>Bezel::GbaClassic, bezel=>bezel,
            },
            slot_store::Platform::Gbc=>self.bezel_gbc,
            slot_store::Platform::Gb=>self.bezel_gb,
            slot_store::Platform::Nes=>self.bezel_nes,
            slot_store::Platform::Snes=>self.bezel_snes,
            slot_store::Platform::Md=>self.bezel_md,
            slot_store::Platform::Sms=>self.bezel_sms,
            slot_store::Platform::Gg=>self.bezel_gg,
            slot_store::Platform::Ngp=>self.bezel_ngp,
            slot_store::Platform::Ws=>self.bezel_ws,
            slot_store::Platform::Lynx=>self.bezel_lynx,
            slot_store::Platform::Pokemini=>self.bezel_pokemini,
            slot_store::Platform::Pico8=>self.bezel_pico8,
            slot_store::Platform::NeoGeo=>self.bezel_neogeo,
            slot_store::Platform::Pce=>self.bezel_pce,
            slot_store::Platform::Psx=>self.bezel_psx,
            slot_store::Platform::Android=>Bezel::None,
        }
    }
    pub fn set_bezel_for(&mut self,platform:slot_store::Platform,value:Bezel) {
        match platform {
            slot_store::Platform::Gba=>self.bezel_gba=value,
            slot_store::Platform::Gbc=>self.bezel_gbc=value,
            slot_store::Platform::Gb=>self.bezel_gb=value,
            slot_store::Platform::Nes=>self.bezel_nes=value,
            slot_store::Platform::Snes=>self.bezel_snes=value,
            slot_store::Platform::Md=>self.bezel_md=value,
            slot_store::Platform::Sms=>self.bezel_sms=value,
            slot_store::Platform::Gg=>self.bezel_gg=value,
            slot_store::Platform::Ngp=>self.bezel_ngp=value,
            slot_store::Platform::Ws=>self.bezel_ws=value,
            slot_store::Platform::Lynx=>self.bezel_lynx=value,
            slot_store::Platform::Pokemini=>self.bezel_pokemini=value,
            slot_store::Platform::Pico8=>self.bezel_pico8=value,
            slot_store::Platform::NeoGeo=>self.bezel_neogeo=value,
            slot_store::Platform::Pce=>self.bezel_pce=value,
            slot_store::Platform::Psx=>self.bezel_psx=value,
            slot_store::Platform::Android=>{}
        }
    }
    /// The Bezel row's settings key for each system.
    pub fn bezel_key(platform:slot_store::Platform)->usize {
        match platform {
            slot_store::Platform::Gba=>25, slot_store::Platform::Gbc=>26,
            slot_store::Platform::Gb=>27, slot_store::Platform::Nes=>44,
            slot_store::Platform::Snes=>45, slot_store::Platform::Md=>46,
            slot_store::Platform::Sms=>BEZEL_SMS_KEY, slot_store::Platform::Gg=>BEZEL_GG_KEY,
            slot_store::Platform::Ngp=>BEZEL_NGP_KEY, slot_store::Platform::Ws=>BEZEL_WS_KEY,
            slot_store::Platform::Lynx=>BEZEL_LYNX_KEY,
            slot_store::Platform::Pokemini=>BEZEL_POKEMINI_KEY,
            slot_store::Platform::Pico8=>BEZEL_PICO8_KEY,
            slot_store::Platform::NeoGeo=>BEZEL_NEOGEO_KEY,
            slot_store::Platform::Pce=>BEZEL_PCE_KEY,
            slot_store::Platform::Psx=>BEZEL_PSX_KEY,
            // No Bezel row for Android: a key no row has.
            slot_store::Platform::Android=>usize::MAX,
        }
    }
    /// Once per handheld: a 3.0 system whose overlay would only have thin
    /// bars on this screen starts with it OFF (the Master System on 3:2,
    /// the Pokemon mini on 5:3), as NES, SNES and Mega Drive on 3:2.
    pub fn own_bezels_by_room(&mut self, panel: (u32, u32)) {
        if self.own_bezels_room { return; }
        use slot_store::Platform as P;
        for platform in [P::Sms, P::Gg, P::Ngp, P::Ws, P::Lynx, P::Pokemini] {
            if crate::video_mode::own_room(platform, panel) < crate::video_mode::OWN_ROOM_ON {
                self.set_bezel_for(platform, Bezel::None);
            }
        }
        self.own_bezels_room = true;
    }
    /// Once per handheld (3.2): the Master System takes Watomsk's overlay
    /// in place of slot.'s own, and the Neo Geo, PC Engine and Master
    /// System overlays whose bars are thin on this screen start OFF.
    pub fn bezels_3_2_by_room(&mut self, panel: (u32, u32)) {
        if self.bezels_3_2 { return; }
        use slot_store::Platform as P;
        if self.bezel_sms == Bezel::MasterSystem { self.bezel_sms = Bezel::WatomskMasterSystem; }
        for platform in [P::NeoGeo, P::Pce, P::Sms] {
            let bezel = self.bezel_for(platform);
            if bezel != Bezel::None
                && crate::video_mode::home_room(bezel, platform, panel) < crate::video_mode::OWN_ROOM_ON {
                self.set_bezel_for(platform, Bezel::None);
            }
        }
        self.bezels_3_2 = true;
    }
    /// Once per handheld (3.2.2): the overlay rule now holds for the
    /// picture shown, so a 3.0 system whose overlay fitted no Original Ratio
    /// picture here (its row was hidden, own_bezels_by_room turned it OFF)
    /// but fits its Integer one takes its default overlay back.
    pub fn bezels_3_2_2_by_room(&mut self, panel: (u32, u32)) {
        if self.bezels_3_2_2 { return; }
        use slot_store::Platform as P;
        let defaults = Settings::default();
        for platform in [P::Gg, P::Ngp, P::Ws, P::Lynx, P::Pokemini] {
            if self.bezel_for(platform) == Bezel::None
                && !crate::video_mode::own_fits_original_ratio(platform, panel)
                && crate::video_mode::own_room_shown(platform, panel) >= crate::video_mode::OWN_ROOM_ON {
                self.set_bezel_for(platform, defaults.bezel_for(platform));
            }
        }
        self.bezels_3_2_2 = true;
    }
    /// The system a Bezel row's key belongs to.
    pub fn bezel_platform(key:usize)->Option<slot_store::Platform> {
        slot_store::Platform::ALL.into_iter().find(|p| Self::bezel_key(*p)==key)
    }
    /// The player's own overlay chosen for `platform`, by file name (it may
    /// be gone: custom_overlay::find says).
    pub fn custom_overlay_for(&self,platform:slot_store::Platform)->Option<&str> {
        self.custom_overlays.get(platform.dir_name()).map(String::as_str)
    }
    pub fn set_custom_overlay_for(&mut self,platform:slot_store::Platform,name:Option<String>) {
        match name {
            Some(name)=>{self.custom_overlays.insert(platform.dir_name().to_owned(),name);}
            None=>{self.custom_overlays.remove(platform.dir_name());}
        }
    }
    /// The player's own shader chosen for `platform`, by file name (it may
    /// be gone: custom_shader::find says).
    pub fn custom_shader_for(&self,platform:slot_store::Platform)->Option<&str> {
        self.custom_shaders.get(platform.dir_name()).map(String::as_str)
    }
    pub fn set_custom_shader_for(&mut self,platform:slot_store::Platform,name:Option<String>) {
        match name {
            Some(name)=>{self.custom_shaders.insert(platform.dir_name().to_owned(),name);}
            None=>{self.custom_shaders.remove(platform.dir_name());}
        }
    }
    /// The shader of slot.'s the picture goes through: OFF under one of
    /// the player's own (which draws instead), else the row's.
    pub fn look_shader(&self,platform:slot_store::Platform)->Shader {
        if crate::custom_shader::family(platform).is_some() && self.custom_shader_for(platform).is_some() {
            Shader::Off
        } else { self.shader_for(platform) }
    }
    /// A Shader row's system (0 GBA, 1 Game Boy, 21 Game Boy Color, the
    /// home consoles' and 3.0 systems' own keys).
    pub fn shader_platform(key:usize)->Option<slot_store::Platform> {
        match key {
            0=>Some(slot_store::Platform::Gba),
            1=>Some(slot_store::Platform::Gb),
            21=>Some(slot_store::Platform::Gbc),
            _=>slot_store::Platform::ALL.into_iter().find(|p| Self::home_shader_key(*p)==Some(key)),
        }
    }
    /// Through OFF, slot.'s shaders and the player's own in the order of
    /// the family's list.txt (custom_shader::ordered), round.
    fn step_shader(&mut self,platform:slot_store::Platform,right:bool) {
        use crate::custom_shader::{self, Choice};
        let mut choices=vec![Choice::Ours(Shader::Off)];
        choices.extend(custom_shader::ordered(platform,Shader::list_for(platform)));
        let count=choices.len();
        let at=match self.custom_shader_for(platform) {
            Some(name)=>choices.iter().position(|c| matches!(c, Choice::Theirs(e) if e.name.eq_ignore_ascii_case(name))),
            None=>None,
        }.or_else(|| choices.iter().position(|c| *c==Choice::Ours(self.shader_for(platform)))).unwrap_or(0);
        let next=if right {(at+1)%count} else {(at+count-1)%count};
        match &choices[next] {
            Choice::Ours(shader)=>{
                self.set_custom_shader_for(platform,None);
                self.set_shader_for(platform,*shader);
            }
            Choice::Theirs(entry)=>self.set_custom_shader_for(platform,Some(entry.name.clone())),
        }
    }
    /// Through OFF, then slot.'s overlays and the player's own in the
    /// order of the system's list.txt (custom_overlay::ordered), round.
    fn step_bezel(&mut self,platform:slot_store::Platform,right:bool) {
        use crate::custom_overlay::{self, Choice};
        let mut choices=vec![Choice::Ours(Bezel::None)];
        choices.extend(custom_overlay::ordered(platform));
        let count=choices.len();
        let at=match self.custom_overlay_for(platform) {
            Some(name)=>choices.iter().position(|c| matches!(c, Choice::Theirs(e) if e.name.eq_ignore_ascii_case(name))),
            None=>None,
        }.or_else(|| choices.iter().position(|c| *c==Choice::Ours(self.bezel_for(platform)))).unwrap_or(0);
        let next=if right {(at+1)%count} else {(at+count-1)%count};
        match &choices[next] {
            Choice::Ours(bezel)=>{
                self.set_custom_overlay_for(platform,None);
                self.set_bezel_for(platform,*bezel);
            }
            Choice::Theirs(entry)=>self.set_custom_overlay_for(platform,Some(entry.name.clone())),
        }
    }
    // Screen: 0 GBA shader, 1 GB shader, 2 legacy GBA correction, 3 palettes.
    // 21 GBC shader, 22/23/24 independent corrections, 25/26/27 bezels.
    // Gameplay: keys 4..9.
    // Faithful to Slot quick_menu.rs except Date & Time (owned by Android).
    pub fn change(&mut self, key: usize, right: bool) -> bool {
        let before = self.clone();
        match key {
            0 => self.step_shader(slot_store::Platform::Gba, right),
            1 => self.step_shader(slot_store::Platform::Gb, right),
            2 | 22 => self.set_colour_for(slot_store::Platform::Gba,
                !self.colour_correction_gba),
            23 => self.set_colour_for(slot_store::Platform::Gbc,
                !self.colour_correction_gbc),
            24 => self.set_colour_for(slot_store::Platform::Gb,
                !self.colour_correction_gb),
            21 => self.step_shader(slot_store::Platform::Gbc,right),
            60..=65 | BLENDING_SMS_KEY | BLENDING_GG_KEY | BLENDING_NGP_KEY | BLENDING_WS_KEY
            | BLENDING_LYNX_KEY | BLENDING_POKEMINI_KEY | BLENDING_PICO8_KEY
            | BLENDING_NEOGEO_KEY | BLENDING_PCE_KEY | BLENDING_PSX_KEY => {
                let Some(platform) = Self::blending_platform(key) else { return false };
                let blending = self.blending_mut(platform);
                *blending = blending.step(right);
            }
            66..=68 | LCD_EFFECT_GG_KEY | LCD_EFFECT_NGP_KEY | LCD_EFFECT_WS_KEY | LCD_EFFECT_LYNX_KEY => {
                let Some(platform) = Self::lcd_effect_platform(key) else { return false };
                self.set_lcd_effect_for(platform, self.lcd_effect_for(platform).step(right));
            }
            80 => self.rotate_game_cover = step_index(self.rotate_game_cover, 3, right),
            // Drifting Shelf, Last Played, Random Cart, Black, Digital
            // Clock, Analog Clock.
            81 => self.rotate_shelf_cover = step_index(self.rotate_shelf_cover, 6, right),
            82 => self.rotate_dim = step_index(self.rotate_dim, ROTATE_DIM_S.len() as u8, right),
            83 => self.rotate_sleep = step_index(self.rotate_sleep, ROTATE_SLEEP_S.len() as u8, right),
            // Game Info: Off, Title, Time, All.
            84 => self.rotate_game_info = step_index(self.rotate_game_info, 4, right),
            70 => self.upscaler_gbav = self.upscaler_gbav.step(right),
            69 => self.dither_blend_md = !self.dither_blend_md,
            25 => self.step_bezel(slot_store::Platform::Gba,right),
            26 => self.step_bezel(slot_store::Platform::Gbc,right),
            27 => self.step_bezel(slot_store::Platform::Gb,right),
            44 => self.step_bezel(slot_store::Platform::Nes,right),
            45 => self.step_bezel(slot_store::Platform::Snes,right),
            46 => self.step_bezel(slot_store::Platform::Md,right),
            POKEMINI_FILTER_KEY => self.pokemini_lcd_filter = step_index(self.pokemini_lcd_filter, 3, right),
            SPRITE_LIMIT_SMS_KEY => self.no_sprite_limit_sms = !self.no_sprite_limit_sms,
            SPRITE_LIMIT_GG_KEY => self.no_sprite_limit_gg = !self.no_sprite_limit_gg,
            NGP_LANGUAGE_KEY => self.ngp_language = step_index(self.ngp_language, 2, right),
            WS_PALETTE_KEY => self.ws_palette = step_index(self.ws_palette, WS_PALETTES.len() as u8, right),
            POKEMINI_PALETTE_KEY => self.pokemini_palette =
                step_index(self.pokemini_palette, POKEMINI_PALETTES.len() as u8, right),
            POKEMINI_LCD_MODE_KEY => self.pokemini_lcd_mode =
                step_index(self.pokemini_lcd_mode, POKEMINI_LCD_MODES.len() as u8, right),
            LEFT_BAR_SMS_KEY => self.hide_left_bar_sms = !self.hide_left_bar_sms,
            LEFT_BAR_NES_KEY => self.hide_left_bar_nes = !self.hide_left_bar_nes,
            FM_SMS_KEY => self.fm_off_sms = !self.fm_off_sms,
            NES_AUDIO_FILTER_KEY => self.nes_audio_filter = !self.nes_audio_filter,
            MD_FM_SOUND_KEY => self.md_fm_nuked = !self.md_fm_nuked,
            WS_AUDIO_FILTER_KEY => self.ws_audio_filter = !self.ws_audio_filter,
            WS_LANGUAGE_KEY => self.ws_language = step_index(self.ws_language, 2, right),
            POKEMINI_SHAKE_KEY => self.pokemini_no_shake = !self.pokemini_no_shake,
            BEZEL_SMS_KEY..=BEZEL_POKEMINI_KEY | BEZEL_NEOGEO_KEY | BEZEL_PCE_KEY
            | BEZEL_PICO8_KEY | BEZEL_PSX_KEY => {
                let Some(platform) = Self::bezel_platform(key) else { return false };
                self.step_bezel(platform,right);
            }
            47 | 48 | 49 | SHADER_SMS_KEY | SHADER_GG_KEY | SHADER_NGP_KEY | SHADER_WS_KEY
            | SHADER_LYNX_KEY | SHADER_POKEMINI_KEY | SHADER_PICO8_KEY | SHADER_NEOGEO_KEY
            | SHADER_PCE_KEY | SHADER_PSX_KEY => {
                let Some(platform) = Self::shader_platform(key) else { return false };
                self.step_shader(platform, right);
            }
            NEOGEO_BIOS_KEY => self.neogeo_bios = step_index(self.neogeo_bios, 4, right),
            NEOGEO_REGION_KEY => self.neogeo_region = step_index(self.neogeo_region, 3, right),
            PCE_PAD_KEY => self.pce_six_buttons = !self.pce_six_buttons,
            ANDROID_AUTO_KEY => self.android_auto = !self.android_auto,
            ANDROID_ALL_APPS_KEY => self.android_all_apps = !self.android_all_apps,
            ANDROID_EJECT_KEY => self.android_close_on_eject = !self.android_close_on_eject,
            ANDROID_RECENTS_KEY => self.android_hide_recents = !self.android_hide_recents,
            ANDROID_PRESS_KEY => self.android_slot_press = step_android_press(self.android_press(false), right, true),
            VIGNETTE_NES_KEY..=CURVATURE_PCE_KEY | VIGNETTE_PSX_KEY | CURVATURE_PSX_KEY => {
                let Some((platform, curve)) = Self::crt_platform(key) else { return false };
                let next = step_crt_level(crt_level(self.crt_look(platform, curve)), right);
                self.set_crt_look(platform, curve, crt_code(next));
            }
            3 => step_palette(&mut self.gb_palettes, &mut self.gb_palette, right),
            4 => {
                let at = SPEEDS.iter().position(|x| *x == self.ff_speed).unwrap_or(0);
                let n = SPEEDS.len();
                self.ff_speed = SPEEDS[if right { (at + 1) % n } else { (at + n - 1) % n }];
            }
            5 => self.ff_sound = !self.ff_sound,
            6 => cycle_rewind_setting(&mut self.rewind, &mut self.rewind_speed, right),
            7 => self.turbo = !self.turbo,
            8 => {
                let at = if self.rumble { self.rumble_level.clamp(1, 4) } else { 0 };
                let next = if right { (at + 1) % 5 } else { (at + 4) % 5 };
                self.rumble = next != 0;
                if next != 0 { self.rumble_level = next; }
            },
            9 => self.eject_save = !self.eject_save,
            10 => self.show_fps = !self.show_fps,
            11 => self.responsive_loop = !self.responsive_loop,
            12 => self.run_ahead_frames = cycle_u8(self.run_ahead_frames, 2, right),
            // Wi-Fi & Bluetooth: BOTH, WI-FI, BLUETOOTH, OFF.
            13 => {
                const RADIOS: [(bool, bool); 4] = [(true, true), (true, false), (false, true), (false, false)];
                let at = RADIOS.iter().position(|r| *r == (self.show_wifi, self.show_bluetooth)).unwrap_or(3);
                (self.show_wifi, self.show_bluetooth) = RADIOS[if right { (at + 1) % 4 } else { (at + 3) % 4 }];
            }
            14 => self.show_bluetooth = !self.show_bluetooth,
            // Apps: ALL, RUNNING, OFF.
            15 => {
                const APPS: [(bool, bool); 3] = [(true, false), (true, true), (false, false)];
                let now = if self.show_integrations { (true, self.apps_running_only) } else { (false, false) };
                let at = APPS.iter().position(|a| *a == now).unwrap_or(2);
                (self.show_integrations, self.apps_running_only) =
                    APPS[if right { (at + 1) % 3 } else { (at + 2) % 3 }];
            }
            // TOP > BOTTOM > OFF, the other way on Left (#154).
            32 => {
                let at = if self.clock_hidden { 2 } else if self.clock_on_top { 0 } else { 1 };
                let next = if right { (at + 1) % 3 } else { (at + 2) % 3 };
                self.clock_hidden = next == 2;
                if next != 2 { self.clock_on_top = next == 0; }
            }
            33 => {
                let at = if self.icons_hidden { 2 } else if self.icons_on_bottom { 1 } else { 0 };
                let next = if right { (at + 1) % 3 } else { (at + 2) % 3 };
                self.icons_hidden = next == 2;
                if next != 2 { self.icons_on_bottom = next == 1; }
            }
            28 => self.time_format = self.time_format.toggle(),
            _ => return false,
        }
        *self != before
    }
    #[cfg(test)]
    pub fn palette_label(&self) -> &'static str {
        GbPalette::all().nth(self.gb_palette as usize)
            .unwrap_or(GbPalette::DEFAULT).label()
    }
    pub fn palette_name(&self) -> &'static str {
        GbPalette::all().nth(self.gb_palette as usize)
            .unwrap_or(GbPalette::DEFAULT).core_name()
    }
}
/// Settings keys of the 3.0 systems' rows (2.5 used up to 107): Default
/// Core, Shader and Frame Blending of the Master System and the Game Gear.
pub const CORE_SMS_KEY: usize = 108;
pub const CORE_GG_KEY: usize = 109;
pub const SHADER_SMS_KEY: usize = 110;
pub const SHADER_GG_KEY: usize = 111;
pub const BLENDING_SMS_KEY: usize = 112;
pub const BLENDING_GG_KEY: usize = 113;
/// Neo Geo Pocket (Default Core, Shader, Frame Blending) and WonderSwan
/// (Shader, Frame Blending: one core only), 3.0.
pub const CORE_NGP_KEY: usize = 114;
pub const SHADER_NGP_KEY: usize = 115;
pub const SHADER_WS_KEY: usize = 116;
pub const BLENDING_NGP_KEY: usize = 117;
pub const BLENDING_WS_KEY: usize = 118;
/// Lynx (Default Core, Shader, Frame Blending) and Pokemon mini (Shader,
/// Frame Blending: one core only), 3.0.
pub const CORE_LYNX_KEY: usize = 119;
pub const SHADER_LYNX_KEY: usize = 120;
pub const SHADER_POKEMINI_KEY: usize = 121;
pub const BLENDING_LYNX_KEY: usize = 122;
pub const BLENDING_POKEMINI_KEY: usize = 123;
/// The 3.0 systems' Bezel rows (slot.'s own overlays, 3.0.0-overlays1).
pub const BEZEL_SMS_KEY: usize = 124;
pub const BEZEL_GG_KEY: usize = 125;
pub const BEZEL_NGP_KEY: usize = 126;
pub const BEZEL_WS_KEY: usize = 127;
pub const BEZEL_LYNX_KEY: usize = 128;
pub const BEZEL_POKEMINI_KEY: usize = 129;
/// Settings > Systems > Pokemon mini > LCD Filter.
pub const POKEMINI_FILTER_KEY: usize = 130;

/// The 3.0 systems' own core options (3.0.0-materials3), as Settings keys.
pub const SPRITE_LIMIT_SMS_KEY: usize = 131;
pub const SPRITE_LIMIT_GG_KEY: usize = 132;
pub const NGP_LANGUAGE_KEY: usize = 133;
pub const WS_PALETTE_KEY: usize = 134;
pub const POKEMINI_PALETTE_KEY: usize = 135;
pub const POKEMINI_LCD_MODE_KEY: usize = 136;
pub const LEFT_BAR_SMS_KEY: usize = 137;
pub const FM_SMS_KEY: usize = 138;
pub const WS_LANGUAGE_KEY: usize = 139;
pub const POKEMINI_SHAKE_KEY: usize = 140;
/// Settings > Systems > NES > Hide Left Bar.
pub const LEFT_BAR_NES_KEY: usize = 141;
/// Settings > Systems: optional audio character, OFF/MAME by default.
pub const NES_AUDIO_FILTER_KEY: usize = 142;
pub const MD_FM_SOUND_KEY: usize = 143;
pub const WS_AUDIO_FILTER_KEY: usize = 144;
pub const LCD_EFFECT_GG_KEY: usize = 145;
pub const LCD_EFFECT_NGP_KEY: usize = 146;
pub const LCD_EFFECT_WS_KEY: usize = 147;
pub const LCD_EFFECT_LYNX_KEY: usize = 148;
/// PICO-8's Shader and Frame Blending rows; its Bezel key never shows (no
/// overlay), but every system has one.
pub const SHADER_PICO8_KEY: usize = 149;
pub const BLENDING_PICO8_KEY: usize = 150;
pub const BEZEL_PICO8_KEY: usize = 151;
/// Settings > Systems > PICO-8 > Default Core: fake-08 or your own PICO-8.
pub const CORE_PICO8_KEY: usize = 152;
/// The Neo Geo and the PC Engine (3.2.0): the PC Engine's Default Core
/// (the Neo Geo's file decides), Shader, Frame Blending, Bezel (no overlay
/// yet, but every system has one), and the Neo Geo's BIOS.
pub const CORE_PCE_KEY: usize = 153;
pub const SHADER_NEOGEO_KEY: usize = 154;
pub const SHADER_PCE_KEY: usize = 155;
pub const BLENDING_NEOGEO_KEY: usize = 156;
pub const BLENDING_PCE_KEY: usize = 157;
pub const BEZEL_NEOGEO_KEY: usize = 158;
pub const BEZEL_PCE_KEY: usize = 159;
pub const NEOGEO_BIOS_KEY: usize = 162;
/// The Neo Geo's Region and the PC Engine's Pad (3.2.0).
pub const NEOGEO_REGION_KEY: usize = 163;
pub const PCE_PAD_KEY: usize = 164;
/// Settings > Systems > Android (3.5.0): Auto Detection, Show All Apps,
/// On Eject, then two rows that open Android's own settings: the MODE
/// button's service and the Home screen (no value of slot.'s).
pub const ANDROID_AUTO_KEY: usize = 180;
pub const ANDROID_ALL_APPS_KEY: usize = 181;
pub const ANDROID_EJECT_KEY: usize = 182;
pub const ANDROID_MODE_KEY: usize = 183;
pub const ANDROID_HOME_KEY: usize = 184;
/// In Recent Apps (3.5.0-beta22), shown after On Eject.
pub const ANDROID_RECENTS_KEY: usize = 185;
/// Slot Cap Press (3.5.0-rc1), on the handhelds with a slot cap; their Slot
/// Cap Hold is On Eject's key.
pub const ANDROID_PRESS_KEY: usize = 186;
/// PlayStation 1 settings keys: Default Core (reserved for Phase 2), Shader,
/// Frame Blending, Bezel (custom overlays), Vignette, Curvature.
pub const CORE_PSX_KEY: usize = 187;
pub const SHADER_PSX_KEY: usize = 188;
pub const BLENDING_PSX_KEY: usize = 189;
pub const BEZEL_PSX_KEY: usize = 190;
pub const VIGNETTE_PSX_KEY: usize = 191;
pub const CURVATURE_PSX_KEY: usize = 192;
/// Slot Cap Press's values (Settings::android_press).
pub const PRESS_NONE: u8 = 0;
pub const PRESS_KEEP_OPEN: u8 = 1;
pub const PRESS_CLOSE_GAME: u8 = 2;
/// Not chosen yet: the handheld's default (Settings::android_press).
pub const PRESS_DEFAULT: u8 = 3;

/// Slot Cap Press one step: KEEP OPEN, CLOSE GAME, NONE; CLOSE GAME left
/// out where slot. can stop no game (Android 14 and later).
pub fn step_android_press(press: u8, right: bool, closable: bool) -> u8 {
    let order: &[u8] = if closable { &[PRESS_KEEP_OPEN, PRESS_CLOSE_GAME, PRESS_NONE] }
        else { &[PRESS_KEEP_OPEN, PRESS_NONE] };
    let at = order.iter().position(|v| *v == press).unwrap_or(0);
    let n = order.len();
    order[if right { (at + 1) % n } else { (at + n - 1) % n }]
}

/// What the Android app reads of them (MainAndroidGames, SlotModeService):
/// bit 0 Auto Detection, 1 Show All Apps, 2 close when the slot cap is held
/// or SELECT+START pressed, 3 out of the recent apps, 4-5 the slot cap's press
/// (PRESS_NONE, PRESS_KEEP_OPEN, PRESS_CLOSE_GAME). Without a slot cap the
/// slot. button's press does as SELECT+START (On Eject).
pub fn android_options(s: &Settings, slot_cap: bool, centre_button: bool) -> i32 {
    let press = if slot_cap { s.android_press(centre_button) }
        else if s.android_close_on_eject { PRESS_CLOSE_GAME } else { PRESS_KEEP_OPEN };
    i32::from(s.android_auto) | i32::from(s.android_all_apps) << 1 | i32::from(s.android_close_on_eject) << 2
        | i32::from(s.android_hide_recents) << 3 | i32::from(press) << 4
}
/// Vignette of NES, SNES, Mega Drive, Master System, Neo Geo, PC Engine
/// (CRT_PLATFORMS order), then their Curvature.
pub const VIGNETTE_NES_KEY: usize = 165;
pub const CURVATURE_NES_KEY: usize = 171;
pub const CURVATURE_PCE_KEY: usize = 176;
/// Vignette's default codes in CRT_PLATFORMS order (3.2.1): +5 (code 15)
/// on NES, SNES, Mega Drive, Master System and PC Engine, off on the Neo Geo.
pub const VIGNETTE_3_2_1: [u8; 6] = [15, 15, 15, 15, 0, 15];
/// The home consoles whose picture takes Vignette and Curvature.
pub const CRT_PLATFORMS: [slot_store::Platform; 6] = [slot_store::Platform::Nes,
    slot_store::Platform::Snes, slot_store::Platform::Md, slot_store::Platform::Sms,
    slot_store::Platform::NeoGeo, slot_store::Platform::Pce];

/// Beetle Cygne's palettes for black-and-white WonderSwan games: its own
/// grey first, then the three consoles' screens.
pub const WS_PALETTES: [&str; 4] = ["default", "wonderswan", "wondeswan_color", "swancrystal"];
/// PokeMini's palettes, its Default (the real console's) first.
pub const POKEMINI_PALETTES: [&str; 7] = ["Default", "Old", "Monochrome", "Green", "Red", "Blue", "Sepia"];
/// PokeMini's LCD modes: Analog (the real LCD's ghosting) first.
pub const POKEMINI_LCD_MODES: [&str; 3] = ["analog", "3shades", "2shades"];

/// The Pokemon mini's LCD Filter for the next game started (the settings
/// stay with the runtime; the core options are set in game.rs).
pub static POKEMINI_LCD_FILTER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The 3.0 systems' core options a game starts with, kept by the runtime
/// whenever Settings change (as POKEMINI_LCD_FILTER).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoreExtras {
    pub no_sprite_limit_sms: bool,
    pub no_sprite_limit_gg: bool,
    pub ngp_language: u8,
    pub ws_palette: u8,
    pub pokemini_filter: u8,
    pub pokemini_palette: u8,
    pub pokemini_lcd_mode: u8,
    pub hide_left_bar_sms: bool,
    pub fm_off_sms: bool,
    pub ws_language: u8,
    pub pokemini_no_shake: bool,
    pub hide_left_bar_nes: bool,
    pub nes_audio_filter: bool,
    pub md_fm_nuked: bool,
    pub ws_audio_filter: bool,
    pub neogeo_bios: u8,
    pub neogeo_region: u8,
    pub pce_six_buttons: bool,
}
pub static CORE_EXTRAS: std::sync::Mutex<CoreExtras> = std::sync::Mutex::new(CoreExtras {
    no_sprite_limit_sms: false, no_sprite_limit_gg: false, ngp_language: 0,
    ws_palette: 0, pokemini_filter: 0, pokemini_palette: 0, pokemini_lcd_mode: 0,
    hide_left_bar_sms: false, fm_off_sms: false, ws_language: 0, pokemini_no_shake: false,
    hide_left_bar_nes: false,
    nes_audio_filter: false, md_fm_nuked: false, ws_audio_filter: false, neogeo_bios: 0,
    neogeo_region: 1, pce_six_buttons: false });

impl CoreExtras {
    pub fn of(s: &Settings) -> Self {
        Self { no_sprite_limit_sms: s.no_sprite_limit_sms, no_sprite_limit_gg: s.no_sprite_limit_gg,
            ngp_language: s.ngp_language, ws_palette: s.ws_palette,
            pokemini_filter: s.pokemini_lcd_filter, pokemini_palette: s.pokemini_palette,
            pokemini_lcd_mode: s.pokemini_lcd_mode, hide_left_bar_sms: s.hide_left_bar_sms,
            fm_off_sms: s.fm_off_sms, ws_language: s.ws_language, pokemini_no_shake: s.pokemini_no_shake,
            hide_left_bar_nes: s.hide_left_bar_nes,
            nes_audio_filter: s.nes_audio_filter,
            md_fm_nuked: s.md_fm_nuked,
            ws_audio_filter: s.ws_audio_filter, neogeo_bios: s.neogeo_bios,
            neogeo_region: s.neogeo_region, pce_six_buttons: s.pce_six_buttons }
    }
    pub fn store(s: &Settings) {
        POKEMINI_LCD_FILTER.store(s.pokemini_lcd_filter, std::sync::atomic::Ordering::Release);
        *CORE_EXTRAS.lock().unwrap_or_else(|e| e.into_inner()) = Self::of(s);
    }
    pub fn current() -> Self { *CORE_EXTRAS.lock().unwrap_or_else(|e| e.into_inner()) }
    /// The same choices for a game played by two consoles at once: what
    /// changes how the console runs is the same on both (Siham 2026-12-10),
    /// the Mega Drive's FM chip, the Master System's FM and the sprite limit
    /// (the two would drift apart); the rest stays each player's own.
    pub fn for_netplay(&self) -> Self {
        Self { md_fm_nuked: false, fm_off_sms: false, no_sprite_limit_sms: false,
            no_sprite_limit_gg: false, ..*self }
    }
    /// The core options these choices set for a system's core.
    pub fn options(&self, platform: slot_store::Platform, core: slot_store::Core) -> Vec<(&'static str, &'static str)> {
        use slot_store::{Core, Platform};
        let pick = |list: &[&'static str], at: u8| list[(at as usize).min(list.len() - 1)];
        let nes_bar = if self.hide_left_bar_nes { "8" } else { "0" };
        match (platform, core) {
            (Platform::Nes, Core::Fceumm) => vec![
                ("fceumm_overscan_h_left", nes_bar), ("fceumm_overscan_h_right", nes_bar),
                ("fceumm_sndlowpass", if self.nes_audio_filter { "enabled" } else { "disabled" }),
            ],
            // Nestopia's analogue-output filter is not the RF modulator:
            // map the core's own closest equivalent instead of doing nothing.
            (Platform::Nes, Core::Nestopia) => vec![
                ("nestopia_overscan_h_left", nes_bar), ("nestopia_overscan_h_right", nes_bar),
                ("nestopia_audio_filter", if self.nes_audio_filter { "enabled" } else { "disabled" }),
            ],
            (Platform::Md, Core::GenesisPlusGx) => vec![
                ("genesis_plus_gx_ym2612",
                    if self.md_fm_nuked { "nuked (ym2612)" } else { "mame (ym2612)" }),
            ],
            (Platform::Sms, Core::GenesisPlusGx) => vec![
                ("genesis_plus_gx_no_sprite_limit", if self.no_sprite_limit_sms { "enabled" } else { "disabled" }),
                ("genesis_plus_gx_left_border", if self.hide_left_bar_sms { "left border" } else { "disabled" }),
                ("genesis_plus_gx_ym2413", if self.fm_off_sms { "disabled" } else { "auto" }),
            ],
            (Platform::Gg, Core::GenesisPlusGx) => vec![
                ("genesis_plus_gx_no_sprite_limit", if self.no_sprite_limit_gg { "enabled" } else { "disabled" }),
            ],
            (Platform::Sms, Core::Gearsystem) => vec![
                ("gearsystem_no_sprite_limit", if self.no_sprite_limit_sms { "Enabled" } else { "Disabled" }),
                ("gearsystem_hide_left_bar", if self.hide_left_bar_sms { "Always" } else { "No" }),
                ("gearsystem_ym2413", if self.fm_off_sms { "Disabled" } else { "Auto" }),
            ],
            (Platform::Gg, Core::Gearsystem) => vec![
                ("gearsystem_no_sprite_limit", if self.no_sprite_limit_gg { "Enabled" } else { "Disabled" }),
            ],
            (Platform::Ngp, Core::Neopop) =>
                vec![("ngp_language", if self.ngp_language == 1 { "japanese" } else { "english" })],
            (Platform::Ngp, Core::Race) =>
                vec![("race_language", if self.ngp_language == 1 { "japanese" } else { "english" })],
            (Platform::Ws, _) => vec![
                ("wswan_mono_palette", pick(&WS_PALETTES, self.ws_palette)),
                ("wswan_language", if self.ws_language == 1 { "japanese" } else { "english" }),
                ("wswan_sound_low_pass", if self.ws_audio_filter { "enabled" } else { "disabled" }),
            ],
            (Platform::Pokemini, _) => vec![
                ("pokemini_lcdfilter", pokemini_lcd_filter_option(self.pokemini_filter)),
                ("pokemini_palette", pick(&POKEMINI_PALETTES, self.pokemini_palette)),
                ("pokemini_lcdmode", pick(&POKEMINI_LCD_MODES, self.pokemini_lcd_mode)),
                ("pokemini_screen_shake_lv", if self.pokemini_no_shake { "0" } else { "3" }),
            ],
            // The Neo Geo's Region: FinalBurn Neo's is its BIOS (game.rs).
            (Platform::NeoGeo, Core::Geolith) =>
                vec![("geolith_region", pick(&["eu", "us", "jp"], self.neogeo_region))],
            (Platform::Pce, Core::BeetlePceFast) => {
                let pad = if self.pce_six_buttons { "6 Buttons" } else { "2 Buttons" };
                vec![("pce_fast_default_joypad_type_p1", pad), ("pce_fast_default_joypad_type_p2", pad)]
            }
            (Platform::Pce, Core::BeetlePce) => {
                let pad = if self.pce_six_buttons { "6 Buttons" } else { "2 Buttons" };
                vec![("pce_default_joypad_type_p1", pad), ("pce_default_joypad_type_p2", pad)]
            }
            _ => Vec::new(),
        }
    }
}

/// FinalBurn Neo's Neo-Geo mode for a BIOS choice (0 Auto, 1 AES, 2 MVS,
/// 3 Universe BIOS) and Region (0 Europe, 1 USA, 2 Japan). FinalBurn Neo
/// has no American AES BIOS: the AES in English is its Europe/Asia one.
/// Auto without aes.zip keeps the set's own BIOS switch in Europe, as
/// before, else the MVS of that region.
pub fn fbneo_neogeo_mode(bios: u8, region: u8, aes: bool) -> &'static str {
    let aes_mode = if region == 2 { "AES_JAP" } else { "AES_EUR" };
    let mvs_mode = match region { 1 => "MVS_USA", 2 => "MVS_JAP", _ => "MVS_EUR" };
    match bios {
        0 if aes => aes_mode,
        0 if region == 0 => "DIPSWITCH",
        0 => mvs_mode,
        1 => aes_mode,
        2 => mvs_mode,
        _ => "UNIBIOS",
    }
}

/// PokeMini's pokemini_lcdfilter value for a Settings choice.
pub fn pokemini_lcd_filter_option(choice: u8) -> &'static str {
    match choice { 1 => "scanline", 2 => "none", _ => "dotmatrix" }
}

/// RG Rotate closed: seconds before it dims, then before it sleeps (0 never).
pub const ROTATE_DIM_S: [u16; 4] = [5, 10, 15, 30];
pub const ROTATE_SLEEP_S: [u16; 5] = [30, 60, 120, 300, 0];

/// A Vignette or Curvature code's place on its line: 0 off, -1..-10
/// GDV Mini Ultra's (codes 1-10, as saved before 3.2), +1..+10
/// crt-royale's (codes 11-20).
pub fn crt_level(code: u8) -> i8 {
    match code.min(20) {
        0 => 0,
        c @ 1..=10 => -(c as i8),
        c => c as i8 - 10,
    }
}

pub fn crt_code(level: i8) -> u8 {
    match level.clamp(-10, 10) {
        0 => 0,
        l if l < 0 => (-l) as u8,
        l => l as u8 + 10,
    }
}

/// One step along the line, round: -10 .. OFF .. +10, Vignette and
/// Curvature alike (Curvature's crt-royale side, 3.2.0).
fn step_crt_level(level: i8, right: bool) -> i8 {
    let level = level.clamp(-10, 10);
    match (right, level) {
        (true, 10) => -10,
        (false, -10) => 10,
        (true, l) => l + 1,
        (false, l) => l - 1,
    }
}

/// The next of `count` choices, round.
fn step_index(value: u8, count: u8, right: bool) -> u8 {
    let value = value.min(count - 1);
    if right { (value + 1) % count } else { (value + count - 1) % count }
}

impl Settings {
    pub fn rotate_delays(&self) -> (u16, u16) {
        (ROTATE_DIM_S[usize::from(self.rotate_dim).min(ROTATE_DIM_S.len() - 1)],
         ROTATE_SLEEP_S[usize::from(self.rotate_sleep).min(ROTATE_SLEEP_S.len() - 1)])
    }
}

/// One live Palette row, as slot. 1.8.1: OFF, then every palette in order,
/// then OFF again. Left walks the same ring backwards.
fn step_palette(on: &mut bool, index: &mut u8, right: bool) {
    let last = (GbPalette::COUNT - 1) as u8;
    match (*on, right) {
        (false, true) => { *on = true; *index = 0; }
        (false, false) => { *on = true; *index = last; }
        (true, true) if *index >= last => *on = false,
        (true, false) if *index == 0 => *on = false,
        (true, true) => *index += 1,
        (true, false) => *index -= 1,
    }
}
/// Frame Pacing has two options, both RetroArch pacing (display-clocked
/// core, resampled audio with rate control): NATIVE runs RetroArch's
/// swap-paced loop, RESPONSIVE the Choreographer VSync loop. Up to 1.2.3 the
/// JSON also stored older modes (STANDARD, DISPLAY SYNC, SYNC LAB, RA CLOCK
/// LAB) as `retroarch_sync_pacing: false`; every one of them loads as NATIVE.
pub fn legacy_pacing_is_native(json: &serde_json::Value) -> bool {
    json.get("retroarch_sync_pacing").and_then(serde_json::Value::as_bool) == Some(false)
}

/// RA CLOCK: accumulate fractional GBA time from Choreographer VSync
/// deltas, not jitter between GL callbacks. Used by RetroArch pacing when
/// the panel cannot clock the core. Still one real frame per callback.
pub fn frame_debt_ra_clock(prev: f64, elapsed: f64, speed: f64, period: f64) -> f64 {
    (prev + elapsed * speed).clamp(0.0, period * 4.0)
}

pub fn cycle_u8(value: u8, max: u8, right: bool) -> u8 {
    if right { if value >= max { 0 } else { value + 1 } }
    else if value == 0 || value > max { max } else { value - 1 }
}

/// Wall-clock frame debt for fast-forward and linked sessions, the only
/// paths not clocked by the display.
pub fn frame_debt(prev: f64, elapsed: f64, speed: f64, fast: bool) -> f64 {
    let max = if fast { 0.40 } else { 0.10 };
    (prev + elapsed * speed).min(max)
}

/// A11: linked mGBA Cable can legitimately stall while awaiting a real
/// remote input frame. Its lost emulation time must not be discarded, or
/// the PCM producer permanently falls behind AudioTrack.
/// The 2.5-frame cap avoids runaway catch-up after a long AVD/Wi-Fi hitch.
/// The runtime may emulate at most TWO frames in one GL callback and each
/// still requires confirmed local AND peer inputs: never predict link traffic.
pub fn frame_debt_mgba_cable(prev: f64, elapsed: f64, period: f64) -> f64 {
    (prev + elapsed.max(0.0)).min(period * 2.5)
}

/// Home multiplayer follows the core's native clock, retaining a short
/// network stall without allowing an unbounded catch-up burst.
pub fn frame_debt_home_netplay(prev: f64, elapsed: f64, period: f64) -> f64 {
    (prev + elapsed.max(0.0)).clamp(0.0, period * 3.0)
}

#[cfg(test)]
mod home_netplay_pacing_tests {
    use super::*;
    #[test]
    fn home_netplay_retains_short_debt_but_caps_long_stalls() {
        let p = 1.0 / 59.1856;
        assert!((frame_debt_home_netplay(p, p, p) - 2.0 * p).abs() < 1e-10);
        assert_eq!(frame_debt_home_netplay(p, 1.0, p), 3.0 * p);
        assert_eq!(frame_debt_home_netplay(0.0, -p, p), 0.0);
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;

    #[test]
    fn a_handhelds_screen_chip_and_button_settings_stay_its_own() {
        let root = std::env::temp_dir().join(format!("slot-settings-device-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // This handheld: Responsive, touch on.
        let mut here = Settings::load_for_device(&root, Device::RPC);
        here.touchscreen = true;
        here.responsive_loop = true;
        here.save(&root).unwrap();
        // Another handheld's settings arrive through the slot. folder.
        let mut other = here.clone();
        other.touchscreen = false;
        other.responsive_loop = false;
        other.bezel_snes = Bezel::None;
        other.show_titles = true;
        std::fs::write(root.join(NAME), serde_json::to_vec(&other).unwrap()).unwrap();
        let mixed = Settings::load_for_device(&root, Device::RPC);
        assert!(mixed.touchscreen && mixed.responsive_loop, "this handheld's own");
        assert_eq!(mixed.bezel_snes, here.bezel_snes);
        assert!(mixed.show_titles, "a taste follows");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod tests;



/// Audio preferences belong to the portable slot. folder, not the device.
#[cfg(test)]
mod audio_parity_tests {
    use super::*;
    use slot_store::{Core, Platform};

    fn value(options: &[(&str, &str)], key: &str) -> Option<String> {
        options.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_string())
    }

    #[test]
    fn defaults_match_libretro_audio_and_survive_older_settings_json() {
        let s = Settings::default();
        assert!(!s.nes_audio_filter && !s.md_fm_nuked && !s.ws_audio_filter);
        let extras = CoreExtras::of(&s);
        assert_eq!(value(&extras.options(Platform::Nes, Core::Fceumm), "fceumm_sndlowpass"), Some("disabled".into()));
        assert_eq!(value(&extras.options(Platform::Nes, Core::Nestopia), "nestopia_audio_filter"), Some("disabled".into()));
        assert_eq!(value(&extras.options(Platform::Md, Core::GenesisPlusGx), "genesis_plus_gx_ym2612"), Some("mame (ym2612)".into()));
        assert_eq!(value(&extras.options(Platform::Ws, Core::BeetleCygne), "wswan_sound_low_pass"), Some("disabled".into()));

        let mut json = serde_json::to_value(s).expect("settings serialized");
        let object = json.as_object_mut().expect("object");
        for field in ["nes_audio_filter", "md_fm_nuked", "ws_audio_filter"] {
            object.remove(field);
        }
        let restored: Settings = serde_json::from_value(json).expect("older settings");
        assert!(!restored.nes_audio_filter && !restored.md_fm_nuked && !restored.ws_audio_filter);
    }

    #[test]
    fn two_consoles_share_what_changes_how_the_console_runs() {
        let mut s = Settings::default();
        s.md_fm_nuked = true;
        s.fm_off_sms = true;
        s.no_sprite_limit_sms = true;
        s.no_sprite_limit_gg = true;
        s.hide_left_bar_sms = true;
        s.nes_audio_filter = true;
        let own = CoreExtras::of(&s);
        let shared = own.for_netplay();
        let md = shared.options(Platform::Md, Core::GenesisPlusGx);
        assert_eq!(value(&md, "genesis_plus_gx_ym2612"), Some("mame (ym2612)".into()));
        let sms = shared.options(Platform::Sms, Core::GenesisPlusGx);
        assert_eq!(value(&sms, "genesis_plus_gx_no_sprite_limit"), Some("disabled".into()));
        assert_eq!(value(&sms, "genesis_plus_gx_ym2413"), Some("auto".into()));
        // Only the picture and the sound's filter stay each player's own.
        assert_eq!(value(&sms, "genesis_plus_gx_left_border"), Some("left border".into()));
        assert_eq!(value(&shared.options(Platform::Nes, Core::Fceumm), "fceumm_sndlowpass"), Some("enabled".into()));
        let gg = shared.options(Platform::Gg, Core::GenesisPlusGx);
        assert_eq!(value(&gg, "genesis_plus_gx_no_sprite_limit"), Some("disabled".into()));
        // The settings the multiplayer check already matches stay as chosen.
        let mut s = Settings::default();
        s.neogeo_region = 2;
        s.pce_six_buttons = true;
        let own = CoreExtras::of(&s);
        assert_eq!(own.for_netplay().neogeo_region, 2);
        assert!(own.for_netplay().pce_six_buttons);
        // Nothing to change for a player on the defaults: no frame is run.
        let own = CoreExtras::of(&Settings::default());
        assert_eq!(own.for_netplay().options(Platform::Md, Core::GenesisPlusGx),
            own.options(Platform::Md, Core::GenesisPlusGx));
    }

    #[test]
    fn audio_rows_toggle_and_apply_only_to_supported_cores() {
        let mut s = Settings::default();
        s.change(NES_AUDIO_FILTER_KEY, true);
        s.change(MD_FM_SOUND_KEY, true);
        s.change(WS_AUDIO_FILTER_KEY, true);
        assert!(s.nes_audio_filter && s.md_fm_nuked && s.ws_audio_filter);
        let extras = CoreExtras::of(&s);
        assert_eq!(value(&extras.options(Platform::Nes, Core::Fceumm), "fceumm_sndlowpass"), Some("enabled".into()));
        assert_eq!(value(&extras.options(Platform::Nes, Core::Nestopia), "nestopia_audio_filter"), Some("enabled".into()));
        assert_eq!(value(&extras.options(Platform::Md, Core::GenesisPlusGx), "genesis_plus_gx_ym2612"), Some("nuked (ym2612)".into()));
        assert!(value(&extras.options(Platform::Md, Core::Picodrive), "genesis_plus_gx_ym2612").is_none());
        assert_eq!(value(&extras.options(Platform::Ws, Core::BeetleCygne), "wswan_sound_low_pass"), Some("enabled".into()));

        let stored = serde_json::to_string(&s).expect("serialized");
        let loaded: Settings = serde_json::from_str(&stored).expect("reloaded");
        assert!(loaded.nes_audio_filter && loaded.md_fm_nuked && loaded.ws_audio_filter);
    }
}
