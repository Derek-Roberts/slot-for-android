use std::path::Path;

use slot_gfx::{ScreenEffect, SRC_H, SRC_W, WHOLE_TEXTURE};
use slot_store::{ini, Platform};

use slot_ui::own_overlay::{self, Place};
use slot_ui::watomsk::{self, Shape};

use crate::settings::{Bezel, Shader};

pub const VIDEO_MODE_FILE: &str = "Config/video_mode.ini";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VideoMode {
    #[default]
    Actual,
    /// Non-integer: the full panel height at the platform's own aspect ratio.
    Aspect,
    Stretch,
}

impl VideoMode {
    pub fn as_str(self) -> &'static str {
        match self {
            VideoMode::Actual => "actual",
            VideoMode::Aspect => "aspect",
            VideoMode::Stretch => "stretch",
        }
    }

    pub fn parse(s: &str) -> Option<VideoMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "actual" => Some(VideoMode::Actual),
            "aspect" => Some(VideoMode::Aspect),
            "stretch" => Some(VideoMode::Stretch),
            _ => None,
        }
    }

    /// L1: one size up, Actual -> Aspect -> Stretch.
    #[cfg(test)]
    pub fn bigger(self) -> VideoMode {
        match self {
            VideoMode::Actual => VideoMode::Aspect,
            VideoMode::Aspect | VideoMode::Stretch => VideoMode::Stretch,
        }
    }

    /// R1: one size down, Stretch -> Aspect -> Actual.
    #[cfg(test)]
    pub fn smaller(self) -> VideoMode {
        match self {
            VideoMode::Stretch => VideoMode::Aspect,
            VideoMode::Aspect | VideoMode::Actual => VideoMode::Actual,
        }
    }
    /// One size up on this panel: Original Ratio is left out where it is
    /// the Integer picture itself (Siham 2026-11-22: Integer is kept).
    pub fn bigger_on(self, platform: Platform, panel: (u32, u32)) -> VideoMode {
        mode_choices(platform, panel).step(self, true)
    }
    /// One size down on this panel, as bigger_on.
    pub fn smaller_on(self, platform: Platform, panel: (u32, u32)) -> VideoMode {
        mode_choices(platform, panel).step(self, false)
    }
    /// This size on this panel: Original Ratio is Integer where the two
    /// are the same picture.
    pub fn on(self, platform: Platform, panel: (u32, u32)) -> VideoMode {
        mode_choices(platform, panel).canonical(self)
    }
    /// One size up, Original Ratio left out when `same` (it is the Integer
    /// picture): in a game, `same` is the running game's own picture.
    #[cfg(test)]
    pub fn bigger_when(self, same: bool) -> VideoMode {
        let next = self.on_when(same).bigger();
        if next == VideoMode::Aspect && same { VideoMode::Stretch } else { next }
    }
    #[cfg(test)]
    pub fn smaller_when(self, same: bool) -> VideoMode {
        let next = self.on_when(same).smaller();
        if next == VideoMode::Aspect && same { VideoMode::Actual } else { next }
    }
    #[cfg(test)]
    pub fn on_when(self, same: bool) -> VideoMode {
        if self == VideoMode::Aspect && same { VideoMode::Actual } else { self }
    }
    /// The size a game starts at: a home console keeps its mode as it is
    /// (its game may change resolution after its first frame, where the
    /// two would differ); the menus still merge them while they match.
    pub fn at_launch(self, platform: Platform, panel: (u32, u32)) -> VideoMode {
        if home_console(platform) || matches!(platform, Platform::Ws | Platform::Lynx) { self }
        else { self.on(platform, panel) }
    }
}

/// Distinct picture sizes, keeping Integer before Original Ratio and
/// Original Ratio before Stretch. Compare actual dimensions, not a 1%
/// aspect-ratio tolerance. Do not rewrite a saved mode just by showing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeChoices {
    pub integer_ratio: bool,
    pub ratio_stretch: bool,
}
impl ModeChoices {
    pub fn canonical(self, mode: VideoMode) -> VideoMode {
        match mode {
            VideoMode::Stretch if self.ratio_stretch => self.canonical(VideoMode::Aspect),
            VideoMode::Aspect if self.integer_ratio => VideoMode::Actual,
            _ => mode,
        }
    }
    pub fn offered(self) -> bool { !(self.integer_ratio && self.ratio_stretch) }
    pub fn step(self, mode: VideoMode, bigger: bool) -> VideoMode {
        let now = self.canonical(mode);
        let all = [VideoMode::Actual, VideoMode::Aspect, VideoMode::Stretch];
        let at = all.iter().position(|&m| m == now).unwrap_or(0);
        if bigger {
            all[at+1..].iter().copied().find(|&m| self.canonical(m) == m).unwrap_or(now)
        } else {
            all[..at].iter().rev().copied().find(|&m| self.canonical(m) == m).unwrap_or(now)
        }
    }
}
pub fn mode_choices(platform: Platform, panel: (u32, u32)) -> ModeChoices {
    if home_console(platform) {
        let square = square_pixels(platform, panel);
        return home_mode_choices(platform, 4.0 / 3.0, default_frame(platform, square), square, panel);
    }
    let a = picture_rect(platform, VideoMode::Actual, panel);
    let b = picture_rect(platform, VideoMode::Aspect, panel);
    let c = picture_rect(platform, VideoMode::Stretch, panel);
    ModeChoices {
        integer_ratio: same_size((a[2], a[3]), (b[2], b[3])),
        ratio_stretch: same_size((b[2], b[3]), (c[2], c[3])),
    }
}
fn same_size(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5
}

/// Whether Integer and Original Ratio show the very same picture on this
/// panel (the Lynx's 160x102 six times on the KPA's 960x640). A home
/// console by its usual gameplay picture (Settings > Systems); in a game,
/// home_mode_choices with the game's own.
pub fn integer_is_ratio(platform: Platform, panel: (u32, u32)) -> bool {
    mode_choices(platform, panel).integer_ratio
}

/// The official Slot bezel's window is cut for integer scale only, the
/// Watomsk overlays' for the full-height picture (integer fits inside it);
/// nothing can frame a stretched picture.
pub fn bezel_fits(bezel: Bezel, mode: VideoMode) -> bool {
    match bezel {
        Bezel::None => true,
        Bezel::Default => mode == VideoMode::Actual,
        _ => mode != VideoMode::Stretch,
    }
}

/// Why `bezel` is hidden in `mode`, for the short Android message.
pub fn bezel_hidden_message(bezel: Bezel, mode: VideoMode) -> Option<&'static str> {
    // Stretch: the overlay just goes, no message (Siham, 3.2.1-beta5).
    if bezel_fits(bezel, mode) || mode == VideoMode::Stretch {
        return None;
    }
    Some("The slot. bezel needs Integer scale.")
}

/// Original Ratio is not a whole multiple of the Game Boy picture: plain
/// pixels would come out 4 or 5 screen pixels wide, so a sprite or a scroll
/// moving one pixel per frame would advance unevenly. With no shader picked,
/// draw it with RetroArch's sharp-bilinear instead, which keeps every pixel
/// the same size and the motion regular.
pub fn screen_effect(shader: Shader, platform: Platform, mode: VideoMode) -> ScreenEffect {
    // A home console's picture is never a whole multiple of the panel in
    // both directions once its aspect is applied: always sharp-bilinear.
    if shader == Shader::Off && !platform.handheld() {
        return ScreenEffect::SharpBilinear;
    }
    if shader == Shader::Off && platform != Platform::Gba && mode == VideoMode::Aspect {
        ScreenEffect::SharpBilinear
    } else {
        shader.effect()
    }
}

/// A game's size: its own, else its system's setting, else the automatic
/// default for the actual launch geometry. No automatic choice is persisted.
pub fn video_mode_for(root: &Path, stem: &str, platform: Platform, panel: (u32, u32), square: bool,
    frame: (u32, u32)) -> VideoMode
{
    let read = |key: &str| ini::value(root, VIDEO_MODE_FILE, key).as_deref().and_then(VideoMode::parse);
    read(stem)
        .or_else(|| read(&system_key(platform)))
        .unwrap_or_else(|| game_default_mode(platform, panel, square, frame))
        .at_launch(platform, panel)
}

/// Settings > Systems' Screen Size: the size a system's games start at
/// until one is given its own with L1/R1 or the pause menu. Kept in the
/// same file as the games', under a key no ROM name starts with.
fn system_key(platform: Platform) -> String {
    format!("*{}", platform.dir_name().to_ascii_lowercase())
}

pub fn system_mode(root: &Path, platform: Platform, panel: (u32, u32)) -> VideoMode {
    ini::value(root, VIDEO_MODE_FILE, &system_key(platform))
        .as_deref()
        .and_then(VideoMode::parse)
        .unwrap_or_else(|| default_mode(platform, panel))
        .on(platform, panel)
}

pub fn write_system_mode(root: &Path, platform: Platform, mode: VideoMode) -> std::io::Result<()> {
    ini::write(root, VIDEO_MODE_FILE, &system_key(platform), mode.as_str())
}

/// Whether the panel already has this system's shape (within 1%): the
/// picture then fills it and neither Screen Size nor a bezel is offered,
/// as GBA on the KONKR's 3:2 screen.
pub fn screen_fits(platform: Platform, panel: (u32, u32)) -> bool {
    // The handhelds' LCDs: the picture's own shape.
    let shape = if platform.handheld() || matches!(platform,
        Platform::Gg | Platform::Ngp | Platform::Ws | Platform::Lynx | Platform::Pokemini | Platform::Pico8) {
        let (w, h) = platform.picture();
        w as f32 / h as f32
    } else {
        4.0 / 3.0
    };
    let panel = panel.0.max(1) as f32 / panel.1.max(1) as f32;
    (panel / shape - 1.0).abs() < 0.01
}

/// Whether Screen Size is offered for this system on this panel: hidden
/// only where the panel has the system's shape AND Integer is the very
/// same picture (GBA on the KONKR, 4x). PICO-8 on the RG Rotate's 720x720:
/// Integer is 6x with its edges cut, Original Ratio the whole screen, so
/// both are offered (issue #140, Siham 2026-11-29).
pub fn sizes_offered(platform: Platform, panel: (u32, u32)) -> bool {
    mode_choices(platform, panel).offered()
}

/// PokeMini's own LCD scale (1x..6x of 96x64) for this panel: the largest
/// whose picture the panel then shows at a whole multiple, so its dot
/// matrix stays even; 4x, PokeMini's default, when no scale does.
pub fn pokemini_scale(panel: (u32, u32)) -> u32 {
    let (w, h) = panel;
    let fit = (w / 96).min(h / 64);
    // Whole only when the limiting side is filled exactly.
    let exact = fit > 0 && ((w / 96 <= h / 64 && w % 96 == 0) || (h / 64 <= w / 96 && h % 64 == 0));
    if !exact { return 4; }
    (1..=6).rev().find(|s| fit % s == 0).unwrap_or(4)
}

pub fn home_mode_choices(platform: Platform, aspect: f32, frame: (u32, u32), square: bool,
    panel: (u32, u32)) -> ModeChoices
{
    let out = (panel.0.max(1) as f32, panel.1.max(1) as f32);
    let size = |fit: slot_gfx::Fit| match fit {
        slot_gfx::Fit::SmartInteger(a, logical, crop) => slot_gfx::smart_integer_size(logical, a, out, crop),
        slot_gfx::Fit::Aspect(a) => if out.1 * a <= out.0 { (out.1 * a, out.1) } else { (out.0, out.0 / a) },
        _ => out,
    };
    let a = size(home_fit(platform, VideoMode::Actual, aspect, frame, square));
    let b = size(home_fit(platform, VideoMode::Aspect, aspect, frame, square));
    ModeChoices { integer_ratio: same_size(a, b), ratio_stretch: same_size(b, out) }
}

/// The consoles a television showed: the Neo Geo as the Mega Drive, the
/// PC Engine as the Super Nintendo (3.2.0), and PlayStation 1 as 4:3.
pub fn home_console(platform: Platform) -> bool {
    matches!(platform, Platform::Nes | Platform::Snes | Platform::Md | Platform::Sms
        | Platform::NeoGeo | Platform::Pce | Platform::Psx)
}

/// Representative gameplay geometry for the system settings, before a core
/// is loaded. At launch use the core's dimensions instead.
fn default_frame(platform: Platform, square: bool) -> (u32, u32) {
    // NES with Hide Side Bars: the cores hand over 240 columns, so the
    // settings offer the sizes a game then has (issue #156: on the RG
    // Rotate, Integer 3x of 240x224 is Original Ratio itself).
    default_frame_for(platform, square, crate::settings::CoreExtras::current().hide_left_bar_nes)
}

fn default_frame_for(platform: Platform, square: bool, nes_bars_hidden: bool) -> (u32, u32) {
    let nes_w = if nes_bars_hidden { 240 } else { 256 };
    match platform {
        Platform::Nes if square => (nes_w, 224),
        Platform::Nes => (nes_w, 240),
        Platform::Md if square => (256, 224),
        _ => platform.picture(),
    }
}

/// The frame a game's automatic Screen Size is chosen for, from what its
/// core reports at launch. The Mega Drive's is its VDP's reset (Genesis
/// Plus GX: 256x192), not the game's: on the RG Rotate that chose Integer,
/// then every game played 320x224 at 2x (Siham 2026-11-25). Its width comes
/// from the list of 256-wide games, its height from its region. The Super
/// Nintendo's height too comes from its region, its width is always 256
/// (hi-res games start at 256 and logical_frame halves 512). The PC
/// Engine's height is the 224 lines slot. asks its cores for (scanlines 11
/// to 234), not the 243 they announce before their first frame: Settings >
/// Systems' Integer then is the game's (EmxPop on the RPC, 2026-12-06).
pub fn launch_frame(platform: Platform, frame: (u32, u32), square: bool, pal: bool) -> (u32, u32) {
    match platform {
        Platform::Md => (if square { 256 } else { 320 }, if pal { 240 } else { 224 }),
        Platform::Snes => (256, if pal { 239 } else { 224 }),
        Platform::Pce => (frame.0, PCE_LINES),
        _ => frame,
    }
}

/// The PC Engine's lines, as game.rs asks Beetle PCE (Fast) for them.
pub const PCE_LINES: u32 = 224;

/// Where a game's Screen Size comes from, for the launch's log line.
pub fn video_mode_source(root: &Path, stem: &str, platform: Platform) -> &'static str {
    let has = |key: &str| ini::value(root, VIDEO_MODE_FILE, key).as_deref().and_then(VideoMode::parse).is_some();
    if has(stem) { "game" } else if has(&system_key(platform)) { "system" } else { "auto" }
}

pub fn default_mode(platform: Platform, panel: (u32, u32)) -> VideoMode {
    let square = square_pixels(platform, panel);
    game_default_mode(platform, panel, square, default_frame(platform, square))
}

/// Home consoles prefer Integer only if the existing crop policy admits
/// the next whole scale (or the picture fits exactly). A smaller Integer
/// picture is not a good automatic default: use Original Ratio instead.
/// Portable systems keep their existing Original Ratio default.
pub fn game_default_mode(platform: Platform, panel: (u32, u32), square: bool,
    frame: (u32, u32)) -> VideoMode
{
    // PICO-8's 128x128 starts at Integer: every pixel the same size. On a
    // screen of its own shape where Integer isn't the whole screen (the RG
    // Rotate: 6x, edges cut), at Original Ratio: the screen filled, nothing
    // cut (issue #140, Siham 2026-11-29).
    if platform == Platform::Pico8 {
        return if screen_fits(platform, panel) && !integer_is_ratio(platform, panel) {
            VideoMode::Aspect
        } else { VideoMode::Actual };
    }
    // Neo Geo and PlayStation 1 games start at Original Ratio (4:3), keeping
    // the full height steady across resolution switches.
    if !home_console(platform) || matches!(platform, Platform::NeoGeo | Platform::Psx) {
        return VideoMode::Aspect;
    }
    let mut frame = if frame.0 == 0 || frame.1 == 0 {
        default_frame(platform, square)
    } else { frame };
    // Listed Mega Drive games can boot in a 320-wide title/menu before
    // entering H32 gameplay. Choose for the intended 256-wide gameplay;
    // home_fit still draws those wide screens at 4:3 without crop.
    if square && matches!(platform, Platform::Md | Platform::Sms) && !narrow_frame(frame) {
        frame.0 = 256;
    }
    let slot_gfx::Fit::SmartInteger(aspect, logical, crop) =
        home_fit(platform, VideoMode::Actual, 4.0 / 3.0, frame, square)
    else { return VideoMode::Aspect; };
    let (ow, oh) = (panel.0.max(1) as f32, panel.1.max(1) as f32);
    let h = logical.1.max(1) as f32;
    let fit = (oh / h).min(ow / (h * aspect));
    if fit < 1.0 { return VideoMode::Aspect; }
    let (_, integer_h) = slot_gfx::smart_integer_size(logical, aspect, (ow, oh), crop);
    if integer_h + 1e-4 >= h * fit { VideoMode::Actual } else { VideoMode::Aspect }
}

fn narrow(panel: (u32, u32)) -> bool {
    panel_aspect(panel) < 4.0 / 3.0 * 0.99
}

/// NES and SNES on screens narrower than 4:3 (the Retroid Pocket Classic,
/// the 1:1 screens) show square pixels, 8:7 for a 256x224 picture: Integer
/// is overscale (the next whole multiple up, a few pixels cut at the
/// edges), then Original Ratio and Stretch (Siham, 2026-11-03).
pub fn square_pixels(platform: Platform, panel: (u32, u32)) -> bool {
    matches!(platform, Platform::Nes | Platform::Snes | Platform::Pce) && narrow(panel)
}

/// A frame 256 pixels wide (248 with the Master System's left bar hidden):
/// the Mega Drive's H32 mode, a Master System game's.
pub fn narrow_frame(frame: (u32, u32)) -> bool {
    matches!(frame.0, 248 | 256)
}

/// Square pixels for the game played: NES and SNES as above, and the
/// Master System and Mega Drive games played 256 pixels wide (`listed`:
/// square_games), on screens narrower than 4:3 (Siham 2026-11-23). Their
/// 256-wide screens show 8:7 with Integer overscale, their 320-wide ones
/// (logos, titles, menus) 4:3. Every other game keeps 4:3.
pub fn square_game(platform: Platform, panel: (u32, u32), listed: bool) -> bool {
    square_pixels(platform, panel)
        || (matches!(platform, Platform::Sms | Platform::Md) && listed && narrow(panel))
}

/// A square-pixel game's shape, for its overlay: a listed Master System or
/// Mega Drive game is an 8:7 game, its 320-wide screens too.
fn square_shape(platform: Platform, frame: (u32, u32)) -> f32 {
    if matches!(platform, Platform::Sms | Platform::Md) && !narrow_frame(frame) {
        8.0 / 7.0
    } else {
        square_aspect(frame)
    }
}

/// NES on screens narrower than 4:3: the cores hide 8 lines at the top and
/// 8 at the bottom, as a television did, so the square-pixel picture is
/// 256x224, 8:7 like the SNES (Siham, 2026-11-12). Wider screens keep all
/// 240 lines, shown at 4:3.
pub fn nes_overscan_lines(panel: (u32, u32)) -> Option<&'static str> {
    square_pixels(Platform::Nes, panel).then_some("8")
}

/// A frame's shape in its console's own pixels: SNES hi-res and interlaced
/// frames (512 wide, 448 tall) count their pixels double.
pub fn square_aspect(frame: (u32, u32)) -> f32 {
    let w = if frame.0 >= 400 { frame.0 / 2 } else { frame.0 };
    let h = if frame.1 >= 400 { frame.1 / 2 } else { frame.1 };
    w.max(1) as f32 / h.max(1) as f32
}

/// The shape a home console's picture is shown at: 4:3 for NES, SNES and
/// Mega Drive, whatever aspect the core reports (FCEUmm and Nestopia report
/// 8:7 PAR, bsnes and Genesis Plus GX their own), except NES and SNES on
/// screens narrower than 4:3, which keep square pixels (Siham, 2026-11-12).
pub fn home_aspect(platform: Platform, core: f32, frame: (u32, u32), square: bool) -> f32 {
    match platform {
        // The NES's side bars and the Master System's left bar hidden: the
        // columns left keep their width, the picture narrows.
        Platform::Nes | Platform::Sms if !square && (240..256).contains(&frame.0) =>
            4.0 / 3.0 * frame.0 as f32 / 256.0,
        // The Neo Geo games FinalBurn Neo shows 304 wide: 320's 4:3, its
        // 8 columns each side cut (Geolith is given all 320).
        Platform::NeoGeo if (288..320).contains(&frame.0) => 4.0 / 3.0 * frame.0 as f32 / 320.0,
        Platform::Nes | Platform::Snes | Platform::Md | Platform::Sms
        | Platform::NeoGeo | Platform::Pce | Platform::Psx if !square => 4.0 / 3.0,
        Platform::Md | Platform::Sms => square_shape(platform, frame),
        // NES, SNES and PC Engine square pixels: the frame's own shape, as
        // home_fit draws it (8:7 for 256x224), whatever the core reports
        // (bsnes says 4:3: the RG Rotate's overlay band then sat over the
        // Integer picture, 3.2.1-beta3).
        Platform::Nes | Platform::Snes | Platform::Pce => square_shape(platform, frame),
        // The Game Gear's LCD: its 160x144 pixels are square.
        Platform::Gg => 10.0 / 9.0,
        // NeoPop and RACE report 160x152's square pixels, Beetle Cygne
        // 14:9 (9:14 for a game played upright): kept as they come.
        _ => core,
    }
}

/// Integer's cut, in the frame's own pixels per edge (Siham 2026-11-25):
/// up to 8 on home consoles, the overscan a TV hid (the RG Rotate shows
/// 240 of the SNES's 256 columns at 3x, as before 3.0.1); up to 4 on
/// handhelds, whose screens showed every pixel (issue #132: an upright
/// WonderSwan game at 5x on the Retroid Pocket Classic, 4 lines cut).
pub fn crop_limit(platform: Platform) -> f32 {
    match platform {
        Platform::Nes | Platform::Snes | Platform::Md | Platform::Sms
        | Platform::NeoGeo | Platform::Pce | Platform::Psx => 8.0,
        _ => 4.0,
    }
}

/// Logical pixels for the crop limit: SNES high-res/interlaced samples
/// and PokeMini's internal LCD multiplier must not count as native dots.
pub fn logical_frame(platform: Platform, frame: (u32, u32)) -> (u32, u32) {
    match platform {
        Platform::Pokemini => platform.picture(),
        Platform::Snes | Platform::Psx => (if frame.0 >= 400 { frame.0 / 2 } else { frame.0 },
            if frame.1 >= 400 { frame.1 / 2 } else { frame.1 }),
        // The PC Engine's 512-wide modes: two samples a dot.
        Platform::Pce => (if frame.0 >= 400 { frame.0 / 2 } else { frame.0 }, frame.1),
        _ => frame,
    }
}

/// How a home console frame fills the screen in `mode` (`square`: see
/// `square_game`).
pub fn home_fit(platform: Platform, mode: VideoMode, aspect: f32, frame: (u32, u32),
    square: bool) -> slot_gfx::Fit
{
    // A listed game's 320-wide screen: 4:3, as large as it fits.
    if square && matches!(platform, Platform::Sms | Platform::Md) && !narrow_frame(frame) {
        return if mode == VideoMode::Stretch { slot_gfx::Fit::Stretch } else { slot_gfx::Fit::Aspect(4.0 / 3.0) };
    }
    if square {
        let a = square_shape(platform, frame);
        return match mode {
            VideoMode::Actual => slot_gfx::Fit::SmartInteger(a, logical_frame(platform, frame), crop_limit(platform)),
            VideoMode::Aspect => slot_gfx::Fit::Aspect(a),
            VideoMode::Stretch => slot_gfx::Fit::Stretch,
        };
    }
    let aspect = home_aspect(platform, aspect, frame, false);
    match mode {
        VideoMode::Actual => slot_gfx::Fit::SmartInteger(aspect, logical_frame(platform, frame), crop_limit(platform)),
        VideoMode::Aspect => slot_gfx::Fit::Aspect(aspect),
        VideoMode::Stretch => slot_gfx::Fit::Stretch,
    }
}

/// PokeDaisy's canvas: the game at a whole scale with the map rebuilt out
/// to the panel's edges (EXPAND) and its companion drawn over it, already
/// at the panel's shape. Shown as large as it fits, at its own shape.
pub fn companion_fit(frame: (u32, u32)) -> slot_gfx::Fit {
    let (w, h) = (frame.0.max(1) as f32, frame.1.max(1) as f32);
    slot_gfx::Fit::Aspect(w / h)
}

/// PokeDaisy's canvas on the screen for a view. ORIGINAL's picture (the
/// game's own frame, or the GBA's doubled for its quick menu) at slot.'s
/// screen size, as mGBA's: Integer, Original Ratio or Stretch. EXPAND, ZOOM
/// and the companion as large as they fit (companion_fit).
pub fn pokedaisy_fit(view: crate::pokedaisy_view::View, platform: Platform, mode: VideoMode,
    frame: (u32, u32)) -> slot_gfx::Fit {
    let (gw, gh) = crate::pokedaisy_view::game_frame(platform);
    let own = frame.0 >= gw && frame.0 % gw == 0 && frame.1 % gh == 0 && frame.0 / gw == frame.1 / gh;
    // Before the game can EXPAND (its boot, intro and title screens) the core
    // hands over the game's own frame: shown as ORIGINAL shows it.
    let whole = view == crate::pokedaisy_view::View::Original || frame == (gw, gh);
    if !whole || !own {
        return companion_fit(frame);
    }
    match mode {
        VideoMode::Actual => slot_gfx::Fit::Integer(0.0),
        VideoMode::Aspect => slot_gfx::Fit::Aspect(0.0),
        VideoMode::Stretch => slot_gfx::Fit::Stretch,
    }
}

pub fn write_video_mode(root: &Path, stem: &str, mode: VideoMode) -> std::io::Result<()> {
    ini::write(root, VIDEO_MODE_FILE, stem, mode.as_str())
}

/// Where the picture lands on the real panel, in panel pixels: Integer is
/// the largest whole multiple that fits, Original Ratio the largest size at
/// the system's own shape, Stretch the whole panel. On the KONKR's 960x640
/// this is exactly the 3:2 frame's old geometry.
pub fn picture_rect(platform: Platform, mode: VideoMode, panel: (u32, u32)) -> [f32; 4] {
    let (pw, ph) = (panel.0.max(1) as f32, panel.1.max(1) as f32);
    let (w, h) = platform.picture();
    let (w, h) = (w as f32, h as f32);
    let fit = (pw / w).min(ph / h);
    let (dw, dh) = match mode {
        VideoMode::Actual => slot_gfx::smart_integer_size((w as u32, h as u32), w / h, (pw, ph), crop_limit(platform)),
        VideoMode::Aspect => (w * fit, h * fit),
        VideoMode::Stretch => (pw, ph),
    };
    [((pw - dw) / 2.0).floor(), ((ph - dh) / 2.0).floor(), dw, dh]
}

/// The picture a bezel's window is cut for: the slot. bezel frames the
/// Integer picture, Watomsk's the full Original Ratio one.
pub fn bezel_window(bezel: Bezel, platform: Platform, panel: (u32, u32)) -> [f32; 4] {
    let mode = if bezel == Bezel::Default { VideoMode::Actual } else { VideoMode::Aspect };
    picture_rect(platform, mode, panel)
}

/// A bezel needs room around its window: under 8% of the panel's width on
/// each side (the Retroid Pocket Classic's near-square screen) it would
/// only cover the picture's edge, so it stays hidden.
pub fn bezel_has_room(bezel: Bezel, platform: Platform, panel: (u32, u32)) -> bool {
    let [x, ..] = bezel_window(bezel, platform, panel);
    x >= 0.08 * panel.0 as f32
}

/// How a Watomsk overlay sits on this panel.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum WatomskFit {
    /// His side frame drawn for `Shape`, its window over this rect.
    Side(Shape, [f32; 4]),
    /// The picture at the top of the screen (this rect), his logo centred
    /// in the band under it (GBA and Mega Drive on narrower screens).
    Band([f32; 4]),
    /// slot.'s own overlay for a 3.0 system, drawn around the picture at
    /// this rect (at the top of the screen for a band).
    Own(Place, [f32; 4]),
}

/// Under 4% of the panel on each side a frame would only cover the
/// picture's edge: no overlay there.
const ROOM: f32 = 0.04;
/// A band under the picture moved to the top needs 8% of the screen's
/// height, as the 3.0 systems' own (Siham 2026-11-27: every system, every
/// screen).
const BAND_ROOM: f32 = slot_ui::own_overlay::MIN_BAR;

fn panel_aspect(panel: (u32, u32)) -> f32 {
    panel.0.max(1) as f32 / panel.1.max(1) as f32
}

/// A home console picture on `panel`, as slot_gfx::fit_window draws it
/// (`top`: at the top of the screen instead of centred; `crop`: Integer's,
/// crop_limit).
pub fn home_rect(mode: VideoMode, aspect: f32, frame: (u32, u32), panel: (u32, u32), top: bool,
    crop: f32) -> [f32; 4]
{
    let (ow, oh) = (panel.0.max(1) as f32, panel.1.max(1) as f32);
    let (tw, th) = (frame.0.max(1) as f32, frame.1.max(1) as f32);
    let a = if aspect > 0.0 { aspect } else { tw / th };
    let (pw, ph) = match mode {
        VideoMode::Aspect => if oh * a <= ow { (oh * a, oh) } else { (ow, ow / a) },
        VideoMode::Actual => slot_gfx::smart_integer_size(frame, a, (ow, oh), crop),
        VideoMode::Stretch => (ow, oh),
    };
    let y = if top && ph <= oh { 0.0 } else { (oh - ph) / 2.0 };
    [(ow - pw) / 2.0, y, pw, ph]
}

/// Where a 3.0 system's own overlay goes on `panel` (Siham 2026-11-21):
/// in the bars beside the Original Ratio picture when they are at least 8 %
/// of the screen's height, else in a band of at least as much under the
/// picture moved to the top, else nowhere. Never in Stretch. The window is
/// the picture of `mode` itself.
pub fn own_place(aspect: f32, frame: (u32, u32), mode: VideoMode, panel: (u32, u32), crop: f32)
    -> Option<(Place, [f32; 4])>
{
    if mode == VideoMode::Stretch { return None; }
    let (pw, ph) = (panel.0.max(1) as f32, panel.1.max(1) as f32);
    let full = home_rect(VideoMode::Aspect, aspect, frame, panel, false, crop);
    let min = own_overlay::MIN_BAR * ph;
    // The rule holds for the picture shown (3.2.2): an Integer picture
    // leaves room an Original Ratio one doesn't (the NGP on the RG Rotate).
    if full[3] >= ph - 0.5 {
        let pic = home_rect(mode, aspect, frame, panel, false, crop);
        (pic[0] >= min).then_some((Place::Side, pic))
    } else if full[2] >= pw - 0.5 {
        let pic = home_rect(mode, aspect, frame, panel, true, crop);
        (ph - pic[3] >= min).then_some((Place::Band, pic))
    } else {
        None
    }
}

/// The shapes a 3.0 system's picture takes: the WonderSwan's games are
/// also played upright.
fn own_aspects(platform: Platform) -> &'static [f32] {
    match platform {
        Platform::Sms => &[4.0 / 3.0],
        Platform::Gg => &[160.0 / 144.0],
        Platform::Ngp => &[160.0 / 152.0],
        Platform::Ws => &[224.0 / 144.0, 144.0 / 224.0],
        Platform::Lynx => &[160.0 / 102.0],
        Platform::Pokemini => &[96.0 / 64.0],
        Platform::Pico8 => &[1.0],
        _ => &[],
    }
}

/// The room a 3.0 system's own overlay has on `panel`, as a share of the
/// screen's height: its side bar or band at Original Ratio, the widest of
/// its shapes; 0 where it has none.
pub fn own_room(platform: Platform, panel: (u32, u32)) -> f32 {
    own_room_in(platform, panel, &[VideoMode::Aspect])
}

/// The same room, for whichever of Original Ratio and Integer leaves the
/// most (3.2.2: the NGP's band on the RG Rotate is an Integer one).
pub fn own_room_shown(platform: Platform, panel: (u32, u32)) -> f32 {
    own_room_in(platform, panel, &[VideoMode::Aspect, VideoMode::Actual])
}

fn own_room_in(platform: Platform, panel: (u32, u32), modes: &[VideoMode]) -> f32 {
    let (pw, ph) = (panel.0.max(1) as f32, panel.1.max(1) as f32);
    own_aspects(platform).iter().flat_map(|&aspect|
        modes.iter().filter_map(move |&mode| {
            let (place, pic) = own_place(aspect, platform.picture(), mode, panel,
                crop_limit(platform))?;
            Some(match place {
                Place::Side => pic[0] / ph,
                Place::Band => (ph - pic[3]) / ph,
            })
        })).fold(0.0, f32::max).min(pw / ph)
}

/// Whether a 3.0 system's own overlay fits its Original Ratio picture on
/// `panel` (before 3.2.2, the only one it was ever offered for).
pub fn own_fits_original_ratio(platform: Platform, panel: (u32, u32)) -> bool {
    own_aspects(platform).iter().any(|&aspect|
        own_place(aspect, platform.picture(), VideoMode::Aspect, panel, crop_limit(platform)).is_some())
}

/// Under this share of the height the bars are thin: the overlay is there
/// but starts OFF, as NES, SNES and Mega Drive on 3:2 screens (Siham
/// 2026-11-21).
pub const OWN_ROOM_ON: f32 = 0.10;

/// Where `bezel`'s Watomsk overlay goes (Siham's plan, 2026-11-03):
/// GB/GBC beside the Original Ratio picture (not on near-square screens);
/// GBA nowhere on 3:2, beside it on wider screens in Original Ratio
/// (Perfect_GBA's layout), at the bottom otherwise; NES/SNES/Mega Drive
/// beside the 4:3 picture on wider screens, nothing on 4:3, and on
/// narrower screens only the Mega Drive, at the bottom. Never in Stretch.
/// `home` is the console's display aspect and frame size.
pub fn watomsk_fit(bezel: Bezel, platform: Platform, mode: VideoMode, panel: (u32, u32),
    home: (f32, (u32, u32))) -> Option<WatomskFit>
{
    if !bezel_fits(bezel, mode) || !Bezel::list(platform).contains(&bezel) { return None; }
    if bezel.own(false).is_some() {
        let (place, pic) = own_place(home.0, home.1, mode, panel, crop_limit(platform))?;
        return Some(WatomskFit::Own(place, pic));
    }
    let design = bezel.watomsk()?;
    let a = panel_aspect(panel);
    let (pw, ph) = (panel.0 as f32, panel.1 as f32);
    let side = |window: [f32; 4]| (window[0] >= ROOM * pw)
        .then(|| WatomskFit::Side(watomsk::nearest_shape(design, panel), window));
    let band = |mut pic: [f32; 4]| {
        pic[1] = 0.0;
        (watomsk::has_band(design) && ph - pic[3] >= BAND_ROOM * ph).then_some(WatomskFit::Band(pic))
    };
    match platform {
        // Beside the picture; on a screen narrower than it, at the bottom
        // under the picture moved to the top (the RG Rotate).
        Platform::Gb | Platform::Gbc => {
            let full = picture_rect(platform, VideoMode::Aspect, panel);
            if full[3] >= ph - 0.5 { side(full) } else { band(picture_rect(platform, mode, panel)) }
        }
        Platform::Gba => {
            if screen_fits(platform, panel) { return None; }
            if a > 1.5 && mode == VideoMode::Aspect {
                side(picture_rect(platform, VideoMode::Aspect, panel))
            } else {
                band(picture_rect(platform, mode, panel))
            }
        }
        // Watomsk's Master System (slot.'s own is above).
        Platform::Nes | Platform::Snes | Platform::Md | Platform::NeoGeo | Platform::Pce
        | Platform::Sms => {
            if a > 4.0 / 3.0 * 1.01 {
                // Around the picture of the mode played: in Integer, the
                // overscaled picture's own (no frame over the game), or none
                // when it leaves too little room (Siham 2026-11-25).
                let pic = home_rect(if mode == VideoMode::Actual { mode } else { VideoMode::Aspect },
                    4.0 / 3.0, home.1, panel, false, crop_limit(platform));
                if pic[1] < -0.5 || pic[3] > ph + 0.5 { return None; }
                side(pic)
            } else if a < home.0 * 0.99 {
                // Under the picture of its own shape (an 8:7 one too) when
                // it leaves a band of 8% of the height.
                band(home_rect(mode, home.0, home.1, panel, true, crop_limit(platform)))
            } else {
                None
            }
        }
        // Their own overlays, above.
        Platform::Gg | Platform::Ngp | Platform::Ws | Platform::Lynx | Platform::Pokemini => None,
        // PICO-8's own overlays, above.
        Platform::Pico8 => None,
        // PlayStation 1 uses custom overlays when present; no built-in bezel yet.
        Platform::Psx => None,
        // An Android game draws itself.
        Platform::Android => None,
    }
}

/// The room `bezel` has on `panel` at Original Ratio, as a share of the
/// screen's height: its side bar or its band; 0 where it has none. Under
/// OWN_ROOM_ON it starts OFF (bezels_3_2_by_room).
pub fn home_room(bezel: Bezel, platform: Platform, panel: (u32, u32)) -> f32 {
    let ph = panel.1.max(1) as f32;
    let home = (4.0 / 3.0, platform.picture());
    match watomsk_fit(bezel, platform, VideoMode::Aspect, panel, home) {
        Some(WatomskFit::Side(_, window)) => window[0] / ph,
        Some(WatomskFit::Band(pic)) => (ph - pic[3]) / ph,
        Some(WatomskFit::Own(..)) => own_room(platform, panel),
        None => 0.0,
    }
}

/// An American release by its name: (USA), (U), (USA, Europe)...
pub fn american_name(stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    s.contains("(usa") || s.contains("(u)") || s.contains(", usa") || s.contains("turbografx")
}

/// Whether a system's Bezel row means anything on this panel.
pub fn bezel_offered(platform: Platform, panel: (u32, u32)) -> bool {
    builtin_bezel_offered(platform, panel) || custom_offered(platform, panel)
}

/// The player's own overlays (3.2.3, Siham 2026-12-05): wherever a Screen
/// Size leaves bars (not GBA on the KONKR, where Integer is the whole
/// screen), when some of theirs fit this screen's shape.
pub fn custom_offered(platform: Platform, panel: (u32, u32)) -> bool {
    sizes_offered(platform, panel)
        && crate::custom_overlay::panel() == Some(panel)
        && crate::custom_overlay::has_any(platform)
}

/// Where slot.'s own overlays can show on this screen.
pub fn builtin_bezel_offered(platform: Platform, panel: (u32, u32)) -> bool {
    let a = panel_aspect(panel);
    match platform {
        Platform::Gb | Platform::Gbc => {
            let pic = picture_rect(platform, VideoMode::Aspect, panel);
            pic[0] >= ROOM * panel.0 as f32 || panel.1 as f32 - pic[3] >= BAND_ROOM * panel.1 as f32
        }
        Platform::Gba => !screen_fits(platform, panel),
        // Beside a 4:3 picture, or under it on a narrower screen.
        Platform::Nes | Platform::Snes | Platform::Md | Platform::NeoGeo | Platform::Pce => {
            a > 4.0 / 3.0 * 1.01 || 1.0 - a / (4.0 / 3.0) >= BAND_ROOM
        }
        // Watomsk's beside or under, or slot.'s own.
        Platform::Sms => a > 4.0 / 3.0 * 1.01 || 1.0 - a / (4.0 / 3.0) >= BAND_ROOM
            || own_place(4.0 / 3.0, platform.picture(), VideoMode::Aspect, panel, crop_limit(platform)).is_some(),
        Platform::Gg | Platform::Ngp | Platform::Ws
        | Platform::Lynx | Platform::Pokemini => own_aspects(platform).iter().any(|&aspect|
            [VideoMode::Aspect, VideoMode::Actual].into_iter().any(|mode|
                own_place(aspect, platform.picture(), mode, panel, crop_limit(platform)).is_some())),
        // PICO-8 always plays in Integer: bars of 8% beside that picture.
        Platform::Pico8 => own_place(1.0, platform.picture(), VideoMode::Actual, panel,
            crop_limit(platform)).is_some(),
        Platform::Psx => false,
        Platform::Android => false,
    }
}

/// The game texture's own picture: GB/GBC sit centred in the 240x160 frame.
pub fn picture_source(platform: Platform) -> [f32; 4] {
    let (w, h) = platform.picture();
    let x = SRC_W.saturating_sub(w) / 2;
    let y = SRC_H.saturating_sub(h) / 2;
    [
        x as f32 / SRC_W as f32,
        y as f32 / SRC_H as f32,
        w as f32 / SRC_W as f32,
        h as f32 / SRC_H as f32,
    ]
}

/// Whether the picture is a whole multiple of the system's pixels.
pub fn whole_scale(platform: Platform, rect: [f32; 4]) -> bool {
    let (w, h) = platform.picture();
    let (kx, ky) = (rect[2] / w as f32, rect[3] / h as f32);
    kx >= 1.0 && (kx - kx.round()).abs() < 0.01 && (ky - ky.round()).abs() < 0.01
}

pub fn source_rect(platform: Platform, mode: VideoMode) -> [f32; 4] {
    let (w, h) = platform.picture();
    if mode == VideoMode::Actual || (w, h) == (SRC_W, SRC_H) {
        return WHOLE_TEXTURE;
    }
    let y = SRC_H.saturating_sub(h) / 2;
    if mode == VideoMode::Aspect {
        // Widen the crop to the panel's shape so the picture keeps its ratio.
        let shown = SRC_W as f32 * h as f32 / SRC_H as f32;
        let x = (SRC_W as f32 - shown) / 2.0;
        return [
            x / SRC_W as f32,
            y as f32 / SRC_H as f32,
            shown / SRC_W as f32,
            h as f32 / SRC_H as f32,
        ];
    }
    let x = SRC_W.saturating_sub(w) / 2;
    [
        x as f32 / SRC_W as f32,
        y as f32 / SRC_H as f32,
        w as f32 / SRC_W as f32,
        h as f32 / SRC_H as f32,
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn neo_geo_starts_at_original_ratio() {
        for panel in [(960, 640), (1920, 1080), (720, 720)] {
            assert_eq!(game_default_mode(Platform::NeoGeo, panel, false, (304, 224)), VideoMode::Aspect, "{panel:?}");
        }
    }

    use super::*;

    /// Every home console overlay's window holds the picture home_fit
    /// draws, on every panel, mode, frame and core aspect: a window
    /// computed for another shape puts the frame or band over the game
    /// (NES and SNES square pixels on the RG Rotate, 3.2.1-beta3).
    #[test]
    fn home_overlays_never_cover_the_picture() {
        let panels = [(720, 720), (960, 640), (1920, 1080), (1240, 1080), (1280, 960), (640, 480),
            (1080, 1240), (1600, 720), (1024, 768), (800, 480), (1080, 1920), (750, 1334)];
        let frames = [(256, 224), (256, 240), (240, 224), (240, 240), (512, 448), (512, 224),
            (256, 448), (320, 224), (304, 224), (256, 192), (248, 192), (320, 240), (256, 232),
            (352, 240), (512, 240)];
        let mut bad = Vec::new();
        for platform in [Platform::Nes, Platform::Snes, Platform::Md, Platform::Sms,
            Platform::NeoGeo, Platform::Pce] {
            for &panel in &panels {
                let out = (panel.0 as f32, panel.1 as f32);
                for &frame in &frames {
                    for core in [4.0 / 3.0, 8.0 / 7.0, 1.0] {
                        for listed in [false, true] {
                            let square = square_game(platform, panel, listed);
                            for mode in [VideoMode::Actual, VideoMode::Aspect] {
                                let pic = match home_fit(platform, mode, core, frame, square) {
                                    slot_gfx::Fit::SmartInteger(a, logical, crop) =>
                                        slot_gfx::smart_integer_size(logical, a, out, crop),
                                    slot_gfx::Fit::Aspect(a) =>
                                        if out.1 * a <= out.0 { (out.1 * a, out.1) } else { (out.0, out.0 / a) },
                                    _ => out,
                                };
                                let home = (home_aspect(platform, core, frame, square),
                                    logical_frame(platform, frame));
                                // A listed Master System or Mega Drive game's 320-wide
                                // screens in Integer: drawn 4:3 as large as they fit,
                                // under the overlay of its 8:7 game (known, Siham to
                                // choose, 3.2.1-beta3).
                                if square && matches!(platform, Platform::Md | Platform::Sms)
                                    && !narrow_frame(frame) && mode == VideoMode::Actual { continue; }
                                for &bezel in Bezel::list(platform) {
                                    let window = match watomsk_fit(bezel, platform, mode, panel, home) {
                                        Some(WatomskFit::Side(_, w)) | Some(WatomskFit::Band(w))
                                        | Some(WatomskFit::Own(_, w)) => w,
                                        None => continue,
                                    };
                                    // The picture drawn inside the window (a side frame
                                    // and a band show the whole picture's height too).
                                    if window[2] + 1.0 < pic.0.min(out.0) || window[3] + 1.0 < pic.1.min(out.1) {
                                        bad.push(format!("{platform:?} {panel:?} {frame:?} core {core:.3} \
                                            listed {listed} {mode:?} {bezel:?}: window {window:?} picture {pic:?}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{} overlays over the picture:\n{}", bad.len(), bad.join("\n"));
    }

    #[test]
    fn the_konkr_keeps_its_three_sizes() {
        let kpa = (960, 640);
        assert_eq!(picture_rect(Platform::Gb, VideoMode::Actual, kpa), [160.0, 32.0, 640.0, 576.0]);
        let [x, y, w, h] = picture_rect(Platform::Gb, VideoMode::Aspect, kpa);
        assert_eq!((y, h), (0.0, 640.0));
        assert!((w - 711.111).abs() < 0.01 && x == 124.0);
        assert_eq!(picture_rect(Platform::Gb, VideoMode::Stretch, kpa), [0.0, 0.0, 960.0, 640.0]);
        for mode in [VideoMode::Actual, VideoMode::Aspect, VideoMode::Stretch] {
            assert_eq!(picture_rect(Platform::Gba, mode, kpa), [0.0, 0.0, 960.0, 640.0]);
        }
        for bezel in [Bezel::Default, Bezel::Gb, Bezel::Color] {
            assert!(bezel_has_room(bezel, Platform::Gb, kpa));
        }
    }

    #[test]
    fn other_panels_use_their_whole_screen() {
        let rpc = (1240, 1080);
        assert_eq!(picture_rect(Platform::Gb, VideoMode::Actual, rpc), [60.0, 36.0, 1120.0, 1008.0]);
        assert_eq!(picture_rect(Platform::Gba, VideoMode::Actual, rpc), [20.0, 140.0, 1200.0, 800.0]);
        assert!(!bezel_has_room(Bezel::Default, Platform::Gb, rpc));
        assert!(!bezel_has_room(Bezel::Gb, Platform::Gbc, rpc));
        let wide = (1920, 1080);
        assert_eq!(picture_rect(Platform::Gba, VideoMode::Actual, wide), [120.0, -20.0, 1680.0, 1120.0]);
        assert!(bezel_has_room(Bezel::Gb, Platform::Gb, wide));
        let four_three = (1440, 1080);
        assert!(bezel_has_room(Bezel::Pocket, Platform::Gb, four_three));
        assert!(whole_scale(Platform::Gb, picture_rect(Platform::Gb, VideoMode::Actual, four_three)));
        assert!(!whole_scale(Platform::Gb, picture_rect(Platform::Gb, VideoMode::Aspect, four_three)));
    }

    #[test]
    fn watomsk_overlays_follow_the_plan_on_every_screen() {
        use WatomskFit::*;
        use VideoMode::*;
        let nes = (4.0 / 3.0, (256, 240));
        let gb = |b, p, m, panel| watomsk_fit(b, p, m, panel, nes);
        // GB/GBC: beside the picture on 3:2, 4:3, 16:9; under it on squares.
        assert!(matches!(gb(Bezel::Gb, Platform::Gb, Aspect, (960, 640)), Some(Side(Shape::ThreeTwo, _))));
        assert!(matches!(gb(Bezel::Pocket, Platform::Gb, Actual, (1024, 768)), Some(Side(Shape::FourThree, _))));
        assert!(matches!(gb(Bezel::Color, Platform::Gbc, Aspect, (1920, 1080)), Some(Side(Shape::SixteenNine, _))));
        assert_eq!(gb(Bezel::Gb, Platform::Gb, Aspect, (720, 720)), Some(Band([0.0, 0.0, 720.0, 648.0])));
        assert_eq!(gb(Bezel::Gb, Platform::Gb, Aspect, (1240, 1080)), None);
        assert_eq!(gb(Bezel::Gb, Platform::Gb, Stretch, (960, 640)), None);
        assert_eq!(gb(Bezel::Color, Platform::Gb, Aspect, (960, 640)), None, "not a GB frame");
        // GBA: nothing on 3:2, Perfect_GBA's side frame on 16:9 Original,
        // the band under the picture otherwise.
        let gba = Bezel::GbaClassic;
        assert_eq!(gb(gba, Platform::Gba, Actual, (960, 640)), None);
        assert!(matches!(gb(gba, Platform::Gba, Aspect, (1920, 1080)), Some(Side(Shape::SixteenNine, _))));
        // Smart 7x clips fewer than four native lines; the old band no longer fits.
        assert_eq!(gb(gba, Platform::Gba, Actual, (1920, 1080)), None);
        assert_eq!(gb(gba, Platform::Gba, Aspect, (1024, 768)), Some(Band([0.0, 0.0, 1024.0, 682.6667])));
        assert_eq!(gb(gba, Platform::Gba, Actual, (1240, 1080)), Some(Band([20.0, 0.0, 1200.0, 800.0])));
        assert_eq!(gb(gba, Platform::Gba, Actual, (720, 720)), Some(Band([0.0, 0.0, 720.0, 480.0])));
        // NES/SNES: beside on 3:2 and 16:9, nothing on 4:3, under the
        // picture on narrower screens (Siham 2026-11-27: every system).
        assert!(matches!(gb(Bezel::Nes, Platform::Nes, Aspect, (960, 640)),
            Some(Side(Shape::ThreeTwo, [x, 0.0, _, 640.0])) if (x - 53.33).abs() < 0.1));
        assert!(matches!(gb(Bezel::SnesAlt, Platform::Snes, Actual, (1920, 1080)), Some(Side(Shape::SixteenNine, _))));
        assert_eq!(gb(Bezel::Nes, Platform::Nes, Aspect, (1024, 768)), None);
        assert_eq!(gb(Bezel::Snes, Platform::Snes, Aspect, (1240, 1080)), Some(Band([0.0, 0.0, 1240.0, 930.0])));
        assert_eq!(gb(Bezel::Nes, Platform::Nes, Aspect, (720, 720)), Some(Band([0.0, 0.0, 720.0, 540.0])));
        // Mega Drive: and at the bottom of squares.
        let md = (4.0 / 3.0, (320, 224));
        assert_eq!(watomsk_fit(Bezel::GenesisClassic, Platform::Md, Aspect, (720, 720), md),
            Some(Band([0.0, 0.0, 720.0, 540.0])));
        assert_eq!(watomsk_fit(Bezel::MegaDrive, Platform::Md, Aspect, (1024, 768), md), None);
        assert!(bezel_offered(Platform::Md, (720, 720)) && bezel_offered(Platform::Snes, (720, 720)));
        assert!(!bezel_offered(Platform::Snes, (1024, 768)) && !bezel_offered(Platform::NeoGeo, (1024, 768)));
        assert!(!bezel_offered(Platform::Gba, (960, 640)) && bezel_offered(Platform::Nes, (960, 640)));
        assert!(!bezel_offered(Platform::Gb, (1240, 1080)));
    }

    #[test]
    fn neo_geo_pc_engine_and_master_system_take_watomsk_overlays() {
        use WatomskFit::*;
        use VideoMode::*;
        let home = (4.0 / 3.0, (320, 224));
        for (bezel, platform) in [(Bezel::NeoGeo, Platform::NeoGeo), (Bezel::PceAuto, Platform::Pce),
            (Bezel::PcEngine, Platform::Pce), (Bezel::TurboGrafx, Platform::Pce),
            (Bezel::WatomskMasterSystem, Platform::Sms)]
        {
            assert!(matches!(watomsk_fit(bezel, platform, Aspect, (960, 640), home),
                Some(Side(Shape::ThreeTwo, _))), "{bezel:?}");
            assert!(matches!(watomsk_fit(bezel, platform, Aspect, (1920, 1080), home),
                Some(Side(Shape::SixteenNine, _))), "{bezel:?}");
            assert_eq!(watomsk_fit(bezel, platform, Aspect, (720, 720), home),
                Some(Band([0.0, 0.0, 720.0, 540.0])), "{bezel:?}");
            assert_eq!(watomsk_fit(bezel, platform, Aspect, (1024, 768), home), None);
            assert_eq!(watomsk_fit(bezel, platform, Stretch, (960, 640), home), None);
            // Thin on 3:2 (8.3% of the height): offered, but OFF at start.
            assert!(home_room(bezel, platform, (960, 640)) < OWN_ROOM_ON);
            assert!(home_room(bezel, platform, (1920, 1080)) >= OWN_ROOM_ON);
            assert!(home_room(bezel, platform, (720, 720)) >= OWN_ROOM_ON);
        }
        // Not each other's: a PC Engine frame is not a Neo Geo one.
        assert_eq!(watomsk_fit(Bezel::NeoGeo, Platform::Pce, Aspect, (960, 640), home), None);
        // slot.'s own Master System overlay stays a choice.
        assert!(matches!(watomsk_fit(Bezel::MasterSystem, Platform::Sms, Aspect, (1920, 1080), home),
            Some(Own(..))));
        assert!(american_name("Bonk's Adventure (USA)") && american_name("Neutopia (U)")
            && !american_name("PC Genjin (Japan)"));
    }

    #[test]
    fn integer_cuts_up_to_eight_columns_on_home_consoles_four_on_handhelds() {
        let rotate = (720, 720);
        for platform in [Platform::Nes, Platform::Snes, Platform::Md, Platform::Sms] {
            assert_eq!(crop_limit(platform), 8.0);
        }
        // The RG Rotate: NES and SNES at 3x again, 8 columns cut each side.
        for platform in [Platform::Nes, Platform::Snes] {
            assert!(square_pixels(platform, rotate));
            let fit = home_fit(platform, VideoMode::Actual, 4.0 / 3.0, (256, 224), true);
            assert_eq!(fit, slot_gfx::Fit::SmartInteger(8.0 / 7.0, (256, 224), 8.0));
            let pic = home_rect(VideoMode::Actual, 8.0 / 7.0, (256, 224), rotate, false, crop_limit(platform));
            assert!((pic[2] - 768.0).abs() < 0.01 && pic[3] == 672.0, "{platform:?}: {pic:?}");
        }
        for platform in [Platform::Gb, Platform::Gba, Platform::Ws, Platform::Gg, Platform::Pokemini] {
            assert_eq!(crop_limit(platform), 4.0);
        }
    }

    #[test]
    fn smart_integer_uses_the_live_frame_and_overlay_geometry() {
        let panel = (1240, 1080);
        let frame = (144, 224);
        let aspect = 9.0 / 14.0;
        let fit = home_fit(Platform::Ws, VideoMode::Actual, aspect, frame, false);
        assert_eq!(fit, slot_gfx::Fit::SmartInteger(aspect, frame, 4.0));
        let (_, picture) = own_place(aspect, frame, VideoMode::Actual, panel, 4.0).unwrap();
        assert!((picture[0] - 260.0).abs() < 0.001);
        assert!((picture[1] + 20.0).abs() < 0.001);
        assert!((picture[3] - 1120.0).abs() < 0.001);
        assert_eq!(logical_frame(Platform::Snes, (512, 448)), (256, 224));
        assert_eq!(logical_frame(Platform::Pokemini, (480, 320)), (96, 64));
    }

    #[test]
    fn game_boys_start_at_original_ratio_on_every_screen() {
        for panel in [(1240, 1080), (960, 640), (1440, 1080), (1920, 1080), (720, 720)] {
            for platform in [Platform::Gb, Platform::Gbc, Platform::Gba] {
                assert_eq!(default_mode(platform, panel), VideoMode::Aspect, "{platform:?} {panel:?}");
            }
        }
    }

    #[test]
    fn home_defaults_follow_the_real_panel_and_existing_crop_policy() {
        use VideoMode::{Actual as I, Aspect as A};
        let systems = [Platform::Nes, Platform::Snes, Platform::Md, Platform::Sms];
        for (panel, expected) in [
            ((640, 480), [I, A, A, A]),
            ((720, 720), [I, I, A, I]),
            ((960, 640), [A, I, I, A]),
            ((1024, 768), [A, A, A, I]),
            ((1152, 768), [A, A, A, I]),
            ((1280, 720), [I, A, A, I]),
            ((1280, 800), [A, A, A, A]),
            ((1280, 960), [I, A, A, I]),
            ((1240, 1080), [I, I, A, I]),
            ((1440, 1080), [A, I, I, I]),
            ((1620, 1080), [A, I, I, I]),
            ((1920, 1080), [A, I, I, I]),
            ((1920, 1200), [I, A, A, A]),
            ((2560, 1440), [I, A, A, I]),
            ((1080, 1080), [A, A, A, A]),
        ] {
            assert_eq!(systems.map(|p| default_mode(p, panel)), expected, "{panel:?}");
            // PICO-8 starts at Integer, but at Original Ratio on a square
            // screen Integer doesn't fill exactly.
            for p in Platform::ALL {
                if !home_console(p) {
                    let pico8 = if panel.0 == panel.1 && panel.0 % 128 != 0 { A } else { I };
                    assert_eq!(default_mode(p, panel), if p == Platform::Pico8 { pico8 } else { A },
                        "{p:?} {panel:?}");
                }
            }
        }
        // PAL 240-line games on KPA should not inherit the 224-line default.
        for p in [Platform::Snes, Platform::Md] {
            assert_eq!(game_default_mode(p, (960, 640), false, (256, 240)), A);
        }
        // Hi-res SNES samples are logical 256x224, and listed MD title
        // screens do not override the intended H32 gameplay default.
        assert_eq!(game_default_mode(Platform::Snes, (960, 640), false, (512, 448)), I);
        for panel in [(720, 720), (1240, 1080)] {
            assert_eq!(game_default_mode(Platform::Md, panel, true, (320, 224)), I);
            assert_eq!(game_default_mode(Platform::Md, panel, true, (256, 224)), I);
            assert_eq!(game_default_mode(Platform::Md, panel, false, (320, 224)), A);
            assert_eq!(home_fit(Platform::Md, I, 4.0 / 3.0, (320, 224), true),
                slot_gfx::Fit::Aspect(4.0 / 3.0));
            assert_eq!(game_default_mode(Platform::Sms, panel, true, (248, 192)), I);
        }
        assert_eq!(game_default_mode(Platform::Nes, (720, 720), true, (256, 224)), I);
        assert_eq!(game_default_mode(Platform::Snes, (1080, 1080), true, (256, 224)), A);
        assert_eq!(game_default_mode(Platform::Snes, (100, 100), true, (256, 224)), A);
    }

    #[test]
    fn a_side_overlay_frames_the_integer_picture_or_steps_aside() {
        use crate::settings::Bezel;
        let home = (4.0 / 3.0, (256, 224));
        let bezel = Bezel::list(Platform::Snes).iter().copied()
            .find(|b| b.watomsk().is_some()).expect("a Watomsk overlay for the Super Nintendo");
        // KPA, Integer x3: 672 lines on 640, the bars too thin: no overlay.
        assert_eq!(watomsk_fit(bezel, Platform::Snes, VideoMode::Actual, (960, 640), home), None);
        assert!(watomsk_fit(bezel, Platform::Snes, VideoMode::Aspect, (960, 640), home).is_some());
        // 1920x1200, Integer x5: the overlay's window is the Integer picture.
        match watomsk_fit(bezel, Platform::Snes, VideoMode::Actual, (1920, 1200), home) {
            Some(WatomskFit::Side(_, window)) => {
                let pic = home_rect(VideoMode::Actual, 4.0 / 3.0, (256, 224), (1920, 1200), false, 8.0);
                assert_eq!(window, pic);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_mega_drive_game_starts_for_its_own_picture_not_the_reset_frame() {
        use VideoMode::{Actual as I, Aspect as A};
        let rotate = (720, 720);
        // The reset frame alone would choose Integer on the Rotate.
        assert_eq!(game_default_mode(Platform::Md, rotate, false, (256, 192)), I);
        let frame = launch_frame(Platform::Md, (256, 192), false, false);
        assert_eq!(frame, (320, 224));
        assert_eq!(game_default_mode(Platform::Md, rotate, false, frame), A);
        assert_eq!(game_default_mode(Platform::Md, rotate, false, frame), default_mode(Platform::Md, rotate));
        // A listed 256-wide game, and a PAL one.
        assert_eq!(launch_frame(Platform::Md, (256, 192), true, false), (256, 224));
        assert_eq!(launch_frame(Platform::Md, (256, 192), false, true), (320, 240));
        // The Super Nintendo by its region; other systems keep what their
        // core reports.
        assert_eq!(launch_frame(Platform::Snes, (512, 448), false, false), (256, 224));
        assert_eq!(launch_frame(Platform::Snes, (256, 224), false, true), (256, 239));
        assert_eq!(game_default_mode(Platform::Snes, (960, 640), false, (256, 239)), A);
        assert_eq!(launch_frame(Platform::Sms, (256, 192), false, false), (256, 192));
    }

    #[test]
    fn saved_screen_modes_take_precedence_over_smart_defaults() {
        use VideoMode::{Actual as I, Aspect as A, Stretch as S};
        let root = tempfile::tempdir().unwrap();
        let p = Platform::Snes;
        let panel = (960, 640);
        let mode = |name| video_mode_for(root.path(), name, p, panel, false, (256, 224));
        assert_eq!(mode("game"), I);
        write_system_mode(root.path(), p, A).unwrap();
        assert_eq!(mode("game"), A);
        assert_eq!(system_mode(root.path(), p, panel), A);
        write_video_mode(root.path(), "game", S).unwrap();
        assert_eq!(mode("game"), S);
        assert_eq!(mode("other"), A);
        // Integer and Original Ratio merge in the menus while they are the
        // same picture, but a game starts in its own mode (it may differ).
        assert!(integer_is_ratio(Platform::Nes, (640, 480)));
        assert_eq!(VideoMode::Actual.bigger_on(Platform::Nes, (640, 480)), I);
        assert_eq!(A.at_launch(Platform::Nes, (640, 480)), A);
        assert_eq!(VideoMode::Actual.bigger_when(false), A);
        assert!(!integer_is_ratio(Platform::Snes, (960, 640)));
    }

    #[test]
    fn nes_and_snes_use_square_pixels_on_narrow_screens() {
        use slot_gfx::Fit;
        let rpc = (1240, 1080);
        assert_eq!(default_mode(Platform::Snes, rpc), VideoMode::Actual);
        assert_eq!(default_mode(Platform::Nes, (720, 720)), VideoMode::Actual);
        assert_eq!(default_mode(Platform::Md, rpc), VideoMode::Aspect);
        assert_eq!(default_mode(Platform::Snes, (960, 640)), VideoMode::Actual);
        assert_eq!(home_fit(Platform::Snes, VideoMode::Actual, 4.0 / 3.0, (512, 448), square_pixels(Platform::Snes, rpc)),
            Fit::SmartInteger(256.0 / 224.0, (256, 224), 8.0));
        assert_eq!(home_fit(Platform::Nes, VideoMode::Aspect, 4.0 / 3.0, (256, 240), square_pixels(Platform::Nes, rpc)),
            Fit::Aspect(256.0 / 240.0));
        assert_eq!(home_fit(Platform::Nes, VideoMode::Actual, 4.0 / 3.0, (256, 240), square_pixels(Platform::Nes, (960, 640))),
            Fit::SmartInteger(4.0 / 3.0, (256, 240), 8.0));
    }

    #[test]
    fn home_consoles_show_4_3_whatever_the_core_reports() {
        use slot_gfx::Fit;
        let par = 256.0 * 8.0 / 7.0 / 240.0; // FCEUmm and Nestopia "8:7 PAR"
        for panel in [(960, 640), (1024, 768), (1920, 1080)] {
            for platform in [Platform::Nes, Platform::Snes, Platform::Md] {
                assert_eq!(home_fit(platform, VideoMode::Aspect, par, (256, 240), square_pixels(platform, panel)),
                    Fit::Aspect(4.0 / 3.0), "{platform:?} {panel:?}");
                assert_eq!(home_fit(platform, VideoMode::Actual, 1.5238, (320, 224), square_pixels(platform, panel)),
                    Fit::SmartInteger(4.0 / 3.0, (320, 224), 8.0), "{platform:?} {panel:?}");
            }
        }
        // Narrow screens: NES and SNES keep square pixels, the Mega Drive 4:3.
        let rpc = (1240, 1080);
        assert_eq!(home_fit(Platform::Nes, VideoMode::Aspect, par, (256, 240), square_pixels(Platform::Nes, rpc)),
            Fit::Aspect(256.0 / 240.0));
        assert_eq!(home_fit(Platform::Md, VideoMode::Aspect, 1.5238, (320, 224), square_pixels(Platform::Md, rpc)),
            Fit::Aspect(4.0 / 3.0));
        assert_eq!(home_aspect(Platform::Gba, 1.5, (240, 160), false), 1.5);
    }

    #[test]
    fn listed_master_system_and_mega_drive_games_take_square_pixels_on_narrow_screens() {
        use slot_gfx::Fit;
        let rpc = (1240, 1080);
        for platform in [Platform::Sms, Platform::Md] {
            assert!(square_game(platform, rpc, true), "{platform:?}");
            assert!(!square_game(platform, rpc, false), "{platform:?}: other games keep 4:3");
            assert!(!square_game(platform, (960, 640), true), "{platform:?}: wider screens keep 4:3");
            assert_eq!(home_fit(platform, VideoMode::Actual, 4.0 / 3.0, (256, 224), true),
                Fit::SmartInteger(8.0 / 7.0, (256, 224), 8.0));
        }
        // The cropped left bar: the Integer picture is the 248 columns shown.
        assert_eq!(home_fit(Platform::Sms, VideoMode::Actual, 4.0 / 3.0, (248, 224), true),
            Fit::SmartInteger(248.0 / 224.0, (248, 224), 8.0));
        // A listed game's 320-wide screens (logos, menus): 4:3, the whole picture.
        assert_eq!(home_fit(Platform::Md, VideoMode::Actual, 1.5238, (320, 224), true),
            Fit::Aspect(4.0 / 3.0));
        assert_eq!(home_fit(Platform::Md, VideoMode::Stretch, 1.5238, (320, 224), true), Fit::Stretch);
        // A European game's 240 lines: square too.
        assert_eq!(home_fit(Platform::Md, VideoMode::Actual, 1.0, (256, 240), true),
            Fit::SmartInteger(256.0 / 240.0, (256, 240), 8.0));
        assert_eq!(home_aspect(Platform::Md, 1.5238, (320, 224), true), 8.0 / 7.0);
        assert_eq!(home_aspect(Platform::Md, 1.5238, (320, 224), false), 4.0 / 3.0);
        // Hidden bars on a wider screen: the columns keep their width.
        assert_eq!(home_aspect(Platform::Nes, 1.0, (240, 240), false), 4.0 / 3.0 * 240.0 / 256.0);
        assert_eq!(home_aspect(Platform::Sms, 1.0, (248, 192), false), 4.0 / 3.0 * 248.0 / 256.0);
        // A 320-wide frame isn't a 256-wide game's.
        assert!(!narrow_frame((320, 224)) && narrow_frame((248, 192)));
        // No room beside an 8:7 picture on the Retroid Pocket Classic: no overlay.
        assert!(own_place(8.0 / 7.0, (256, 224), VideoMode::Aspect, rpc, 8.0).is_none());
    }

    #[test]
    fn nes_settings_sizes_follow_hide_side_bars() {
        // Issue #156: the RG Rotate's 720x720. Side bars shown: Integer
        // (overscaled), Original Ratio and Stretch all differ. Hidden: the
        // game's 240x224 at 3x is Original Ratio itself, as in a game.
        let rotate = (720, 720);
        let shown = home_mode_choices(Platform::Nes, 4.0 / 3.0,
            default_frame_for(Platform::Nes, true, false), true, rotate);
        assert!(!shown.integer_ratio && !shown.ratio_stretch);
        let hidden = home_mode_choices(Platform::Nes, 4.0 / 3.0,
            default_frame_for(Platform::Nes, true, true), true, rotate);
        assert!(hidden.integer_ratio && !hidden.ratio_stretch);
        assert_eq!(default_frame_for(Platform::Nes, false, false), Platform::Nes.picture());
    }

    #[test]
    fn nes_hides_its_overscan_only_on_narrow_screens() {
        use slot_gfx::Fit;
        for narrow in [(1240, 1080), (720, 720), (1280, 1024)] {
            assert_eq!(nes_overscan_lines(narrow), Some("8"), "{narrow:?}");
        }
        for wide in [(960, 640), (1024, 768), (1920, 1080), (2400, 1080)] {
            assert_eq!(nes_overscan_lines(wide), None, "{wide:?}");
        }
        // The cropped 256x224 frame is 8:7, the same picture as the SNES.
        let rpc = (1240, 1080);
        assert_eq!(home_fit(Platform::Nes, VideoMode::Aspect, 1.0, (256, 224), square_pixels(Platform::Nes, rpc)),
            Fit::Aspect(256.0 / 224.0));
        assert_eq!(home_fit(Platform::Nes, VideoMode::Actual, 1.0, (256, 224), square_pixels(Platform::Nes, rpc)),
            home_fit(Platform::Snes, VideoMode::Actual, 1.0, (256, 224), square_pixels(Platform::Snes, rpc)));
    }

    #[test]
    fn shoulders_step_through_the_three_sizes() {
        assert_eq!(VideoMode::Actual.bigger(), VideoMode::Aspect);
        assert_eq!(VideoMode::Aspect.bigger(), VideoMode::Stretch);
        assert_eq!(VideoMode::Stretch.bigger(), VideoMode::Stretch);
        assert_eq!(VideoMode::Stretch.smaller(), VideoMode::Aspect);
        assert_eq!(VideoMode::Aspect.smaller(), VideoMode::Actual);
        assert_eq!(VideoMode::Actual.smaller(), VideoMode::Actual);
        assert_eq!(VideoMode::parse("aspect"), Some(VideoMode::Aspect));
    }

    #[test]
    fn aspect_keeps_the_game_boy_ratio_on_a_3_2_panel() {
        let [x, y, w, h] = source_rect(Platform::Gb, VideoMode::Aspect);
        let (tw, th) = (w * SRC_W as f32, h * SRC_H as f32);
        assert!((th - 144.0).abs() < 1e-3);
        assert!((tw / th - SRC_W as f32 / SRC_H as f32).abs() < 1e-4);
        assert!((x + w / 2.0 - 0.5).abs() < 1e-6 && (y + h / 2.0 - 0.5).abs() < 1e-6);
        // Shown on the whole panel, the 160 game columns keep 10:9.
        let game_w = 160.0 / tw * 3.0;
        assert!((game_w / 2.0 - 10.0 / 9.0).abs() < 1e-3);
    }

    #[test]
    fn original_ratio_without_shader_keeps_pixels_even() {
        assert_eq!(screen_effect(Shader::Off, Platform::Gb, VideoMode::Aspect),
            ScreenEffect::SharpBilinear);
        assert_eq!(screen_effect(Shader::Off, Platform::Gbc, VideoMode::Aspect),
            ScreenEffect::SharpBilinear);
        assert_eq!(screen_effect(Shader::Off, Platform::Gb, VideoMode::Actual),
            ScreenEffect::None);
        assert_eq!(screen_effect(Shader::Grid, Platform::Gb, VideoMode::Aspect),
            ScreenEffect::Grid);
        assert_eq!(screen_effect(Shader::Off, Platform::Gba, VideoMode::Aspect),
            ScreenEffect::None);
    }

    #[test]
    fn each_bezel_fits_only_its_sizes() {
        use VideoMode::*;
        for mode in [Actual, Aspect, Stretch] {
            assert!(bezel_fits(Bezel::None, mode));
        }
        assert!(bezel_fits(Bezel::Default, Actual));
        assert!(!bezel_fits(Bezel::Default, Aspect));
        for watomsk in [Bezel::Gb, Bezel::Pocket, Bezel::Color] {
            assert!(bezel_fits(watomsk, Actual));
            assert!(bezel_fits(watomsk, Aspect));
            assert!(!bezel_fits(watomsk, Stretch));
            assert_eq!(bezel_hidden_message(watomsk, Stretch), None);
        }
        assert_eq!(bezel_hidden_message(Bezel::Default, Stretch), None);
        assert!(bezel_hidden_message(Bezel::Default, Aspect).unwrap().contains("Integer"));
        assert_eq!(bezel_hidden_message(Bezel::Gb, Aspect), None);
    }

    /// The 3.0 overlays' places, as in Siham's validated previews (v3,
    /// 2026-11-21): bars of at least 8 % of the height, else a band.
    #[test]
    fn the_new_systems_overlays_go_where_there_is_room() {
        use VideoMode::*;
        let panels = [(1620, 1080), (1800, 1080), (1920, 1080), (1440, 1080), (1240, 1080), (1080, 1080)];
        let place = |aspect: f32, frame, panel| own_place(aspect, frame, Aspect, panel, 4.0).map(|(p, _)| p);
        let row = |aspect: f32, frame: (u32, u32)| panels.map(|panel| place(aspect, frame, panel));
        let (s, b, n) = (Some(Place::Side), Some(Place::Band), None);
        assert_eq!(row(4.0 / 3.0, (256, 192)), [s, s, s, n, b, b], "Master System");
        assert_eq!(row(160.0 / 144.0, (160, 144)), [s, s, s, s, n, b], "Game Gear");
        assert_eq!(row(160.0 / 152.0, (160, 152)), [s, s, s, s, n, n], "Neo Geo Pocket");
        assert_eq!(row(224.0 / 144.0, (224, 144)), [n, n, s, b, b, b], "WonderSwan");
        assert_eq!(row(144.0 / 224.0, (144, 224)), [s, s, s, s, s, s], "WonderSwan upright");
        assert_eq!(row(160.0 / 102.0, (160, 102)), [n, n, s, b, b, b], "Lynx");
        assert_eq!(row(1.5, (96, 64)), [n, s, s, b, b, b], "Pokemon mini");
        // Never in Stretch; the window is the picture of the size shown.
        assert_eq!(own_place(4.0 / 3.0, (256, 192), Stretch, (1620, 1080), 8.0), None);
        let (_, pic) = own_place(160.0 / 152.0, (160, 152), Actual, (1620, 1080), 4.0).unwrap();
        assert_eq!(pic[3], 152.0 * 7.0);
        let (_, pic) = own_place(224.0 / 144.0, (224, 144), Aspect, (1440, 1080), 4.0).unwrap();
        assert_eq!(pic[1], 0.0, "picture at the top over a band");
    }

    #[test]
    fn integer_is_kept_where_it_is_the_original_ratio_picture() {
        let kpa = (960, 640);
        // The Lynx: 160x102 six times is both on the KPA.
        assert!(integer_is_ratio(Platform::Lynx, kpa));
        assert_eq!(VideoMode::Aspect.on(Platform::Lynx, kpa), VideoMode::Actual);
        assert_eq!(VideoMode::Actual.bigger_on(Platform::Lynx, kpa), VideoMode::Stretch);
        assert_eq!(VideoMode::Stretch.smaller_on(Platform::Lynx, kpa), VideoMode::Actual);
        // The WonderSwan keeps its three sizes there.
        assert!(!integer_is_ratio(Platform::Ws, kpa));
        assert_eq!(VideoMode::Actual.bigger_on(Platform::Ws, kpa), VideoMode::Aspect);
        // On a 1080p 16:9 screen the Lynx has three sizes again.
        assert!(!integer_is_ratio(Platform::Lynx, (1920, 1080)));
    }

    #[test]
    fn the_new_systems_offer_their_bezel_where_it_shows() {
        let kpa = (960, 640);
        for platform in [Platform::Sms, Platform::Gg, Platform::Ngp, Platform::Ws] {
            assert!(bezel_offered(platform, kpa), "{platform:?}");
        }
        assert!(!bezel_offered(Platform::Lynx, kpa));
        assert!(!bezel_offered(Platform::Pokemini, kpa));
        // KPA 960x640: 5x (480x320), then exactly x2.
        assert_eq!(pokemini_scale(kpa), 5);
        assert_eq!(pokemini_scale((1440, 960)), 5);
        assert_eq!(pokemini_scale((1152, 768)), 6);
        assert_eq!(pokemini_scale((1920, 1080)), 4);
        assert_eq!(pokemini_scale((640, 480)), 4);
        assert_eq!(pokemini_scale((720, 720)), 4);
        // The RG Rotate: its Integer picture leaves the band (3.2.2).
        assert!(bezel_offered(Platform::Ngp, (720, 720)));
        // A Color game gets the Color overlay with AUTO; both stay choosable.
        let home = (160.0 / 152.0, (160, 152));
        let fit = watomsk_fit(Bezel::NgpAuto, Platform::Ngp, VideoMode::Aspect, kpa, home);
        assert!(matches!(fit, Some(WatomskFit::Own(Place::Side, _))));
        use slot_ui::own_overlay::Design;
        assert_eq!(Bezel::NgpAuto.own(true), Some(Design::NeoGeoPocketColor));
        assert_eq!(Bezel::NgpAuto.own(false), Some(Design::NeoGeoPocket));
        assert_eq!(Bezel::WsAuto.own(true), Some(Design::WonderSwanColor));
        assert_eq!(Bezel::WsColor.own(false), Some(Design::WonderSwanColor));
        assert_eq!(watomsk_fit(Bezel::None, Platform::Ngp, VideoMode::Aspect, kpa, home), None);
    }

    #[test]
    fn screen_size_offered_unless_integer_is_the_whole_screen() {
        // GBA on the KONKR: 4x is the whole 960x640, nothing to choose.
        assert!(!sizes_offered(Platform::Gba, (960, 640)));
        // PICO-8 on the RG Rotate: 6x with 4 pixels cut per edge, or the
        // whole 720x720 (issue #140).
        assert!(screen_fits(Platform::Pico8, (720, 720)));
        assert!(sizes_offered(Platform::Pico8, (720, 720)));
        assert_eq!(picture_rect(Platform::Pico8, VideoMode::Actual, (720, 720))[2], 768.0);
        assert_eq!(picture_rect(Platform::Pico8, VideoMode::Aspect, (720, 720)), [0.0, 0.0, 720.0, 720.0]);
        assert_eq!(default_mode(Platform::Pico8, (720, 720)), VideoMode::Aspect);
        // PICO-8 on the KONKR keeps Integer, its sizes offered as before.
        assert!(sizes_offered(Platform::Pico8, (960, 640)));
        assert_eq!(default_mode(Platform::Pico8, (960, 640)), VideoMode::Actual);
    }

    #[test]
    fn screen_ratio_choices_are_distinct_and_keep_the_preferred_name() {
        use VideoMode::{Actual as I, Aspect as A, Stretch as S};
        let rotate = mode_choices(Platform::Pico8, (720, 720));
        assert_eq!(rotate, ModeChoices { integer_ratio: false, ratio_stretch: true });
        assert_eq!(rotate.canonical(S), A);
        assert_eq!(rotate.step(I, true), A);
        assert_eq!(rotate.step(A, true), A);
        assert_eq!(rotate.step(S, false), I);
        let gba = mode_choices(Platform::Gba, (960, 640));
        assert!(!gba.offered());
        assert_eq!(gba.canonical(S), I);
        assert_eq!(gba.step(I, true), I);
        let lynx = mode_choices(Platform::Lynx, (960, 640));
        assert_eq!(lynx.step(I, true), S);
        assert_eq!(lynx.step(S, false), I);
        let gb = mode_choices(Platform::Gb, (960, 640));
        assert_eq!(gb.step(I, true), A);
        assert_eq!(gb.step(A, true), S);
        // A 4:3 title can fill the panel in Ratio but not Integer.
        let neo = home_mode_choices(Platform::NeoGeo, 4.0/3.0, (320,224), false, (1024,768));
        assert!(neo.ratio_stretch);
        assert_ne!(neo.step(I, true), S);
    }

    #[test]
    fn pico8_overlays_go_beside_its_integer_picture() {
        use slot_ui::own_overlay::Design;
        let home = (1.0, (128, 128));
        assert_eq!(crate::settings::Settings::default().bezel_for(Platform::Pico8), Bezel::Pico8Pocket);
        assert_eq!(Bezel::list(Platform::Pico8),
            &[Bezel::None, Bezel::Pico8Pocket, Bezel::Pico8Colour, Bezel::Pico8Palette]);
        assert_eq!(Bezel::Pico8Palette.own(false), Some(Design::Pico8Palette));
        // The KONKR: 5x, 160 px bars.
        assert_eq!(watomsk_fit(Bezel::Pico8Pocket, Platform::Pico8, VideoMode::Actual, (960, 640), home),
            Some(WatomskFit::Own(Place::Side, [160.0, 0.0, 640.0, 640.0])));
        // 1080 lines: 9x, 4 lines cropped top and bottom.
        assert_eq!(watomsk_fit(Bezel::Pico8Colour, Platform::Pico8, VideoMode::Actual, (1620, 1080), home),
            Some(WatomskFit::Own(Place::Side, [234.0, -36.0, 1152.0, 1152.0])));
        assert!(bezel_offered(Platform::Pico8, (1920, 1080)) && bezel_offered(Platform::Pico8, (1280, 768)));
        // No room on the Retroid Pocket Classic nor on a square screen.
        assert!(!bezel_offered(Platform::Pico8, (1240, 1080)) && !bezel_offered(Platform::Pico8, (720, 720)));
        assert_eq!(watomsk_fit(Bezel::Pico8Pocket, Platform::Pico8, VideoMode::Actual, (720, 720), home), None);
        assert_eq!(watomsk_fit(Bezel::Pico8Pocket, Platform::Pico8, VideoMode::Stretch, (960, 640), home), None);
    }

    #[test]
    fn thin_bars_start_without_the_overlay() {
        let thin = |platform, panel| own_room(platform, panel) < OWN_ROOM_ON;
        // 90 px bars on 1080: the Master System on 3:2, the Pokemon mini on 5:3.
        assert!(thin(Platform::Sms, (1620, 1080)));
        assert!(thin(Platform::Pokemini, (1800, 1080)));
        // Everything else keeps it: the WonderSwan's upright games, the Lynx on 16:9.
        assert!(!thin(Platform::Ws, (1620, 1080)));
        assert!(!thin(Platform::Lynx, (1920, 1080)));
        assert!(!thin(Platform::Ngp, (1620, 1080)));
        assert!(!thin(Platform::Sms, (1920, 1080)));
        assert!(!thin(Platform::Pokemini, (1440, 1080)));
    }

    /// The 8% rule holds for the picture shown (3.2.2): the NGP's Integer
    /// picture on the RG Rotate and the WonderSwan's on the KPA leave a band
    /// their Original Ratio picture doesn't.
    #[test]
    fn own_overlays_follow_the_picture_shown() {
        let ngp = (160.0 / 152.0, Platform::Ngp.picture());
        let rotate = (720, 720);
        assert_eq!(own_place(ngp.0, ngp.1, VideoMode::Aspect, rotate, 4.0), None);
        assert_eq!(own_place(ngp.0, ngp.1, VideoMode::Actual, rotate, 4.0),
            Some((Place::Band, [40.0, 0.0, 640.0, 608.0])));
        assert!(bezel_offered(Platform::Ngp, rotate));
        assert!(!own_fits_original_ratio(Platform::Ngp, rotate));
        assert!(own_room_shown(Platform::Ngp, rotate) >= OWN_ROOM_ON);
        let ws = (224.0 / 144.0, Platform::Ws.picture());
        assert_eq!(own_place(ws.0, ws.1, VideoMode::Aspect, (960, 640), 4.0), None);
        assert_eq!(own_place(ws.0, ws.1, VideoMode::Actual, (960, 640), 4.0),
            Some((Place::Band, [32.0, 0.0, 896.0, 576.0])));
        // Still nothing in Stretch, nor where no picture leaves 8%.
        assert_eq!(own_place(ngp.0, ngp.1, VideoMode::Stretch, rotate, 4.0), None);
    }
}

#[cfg(test)]
mod watomsk_preview {
    use super::*;

    /// SLOT_OVERLAY_PREVIEW=<dir> cargo test -p slot-android watomsk_preview -- --ignored
    #[test]
    #[ignore]
    fn write_watomsk_previews() {
        use slot_ui::fit_overlay::{fit_band, fit_overlay};
        let Ok(dir) = std::env::var("SLOT_OVERLAY_PREVIEW") else { return };
        let panels = [(960, 640), (1024, 768), (1920, 1080), (720, 720), (1240, 1080), (1280, 800)];
        let cases = [(Platform::Gb, Bezel::Gb), (Platform::Gbc, Bezel::Color),
            (Platform::Gba, Bezel::GbaClassic), (Platform::Nes, Bezel::Nes),
            (Platform::Snes, Bezel::SnesAlt), (Platform::Md, Bezel::GenesisClassic),
            (Platform::Md, Bezel::MegaDrive)];
        for panel in panels {
            for (platform, bezel) in cases {
                for mode in [VideoMode::Actual, VideoMode::Aspect] {
                    let home = (4.0 / 3.0, if platform == Platform::Md { (320, 224) } else { (256, 224) });
                    let Some(fit) = watomsk_fit(bezel, platform, mode, panel, home) else { continue };
                    let design = bezel.watomsk().unwrap();
                    let (rgba, pic) = match fit {
                        WatomskFit::Side(shape, window) => {
                            let side = slot_ui::watomsk::side(design, shape).unwrap();
                            (fit_overlay(&side.art(), panel, window), window)
                        }
                        WatomskFit::Band(pic) => {
                            let band = slot_ui::watomsk::band(design).unwrap();
                            (fit_band(&band.art(), panel, pic), pic)
                        }
                        WatomskFit::Own(..) => continue,
                    };
                    let name = format!("{dir}/{:?}-{:?}-{}-{}x{}-pic{}_{}_{}_{}.rgba", platform, bezel,
                        mode.as_str(), panel.0, panel.1,
                        pic[0].round(), pic[1].round(), pic[2].round(), pic[3].round());
                    std::fs::write(name, rgba).unwrap();
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn a_pc_engine_game_starts_at_what_settings_systems_shows() {
    // Beetle PCE Fast announces 256x243 before its first frame; slot. asks
    // for 224 lines. Integer shown by Settings > Systems is the game's.
    for panel in [(1240, 1080), (960, 640), (1920, 1080), (720, 720), (1280, 960), (1600, 720)] {
        let square = square_game(Platform::Pce, panel, false);
        let shown = default_mode(Platform::Pce, panel).on(Platform::Pce, panel);
        for core in [(256, 243), (512, 243), (256, 224)] {
            let frame = launch_frame(Platform::Pce, core, square, false);
            assert_eq!(frame.1, PCE_LINES);
            assert_eq!(game_default_mode(Platform::Pce, panel, square, frame).at_launch(Platform::Pce, panel),
                shown, "{panel:?} {core:?}");
        }
    }
}

#[cfg(test)]
#[test]
fn playstation_starts_at_four_by_three_and_halves_interlaced_frames() {
    assert!(home_console(Platform::Psx));
    assert_eq!(crop_limit(Platform::Psx), 8.0);
    assert_eq!(logical_frame(Platform::Psx, (640, 480)), (320, 240));
    assert_eq!(logical_frame(Platform::Psx, (320, 240)), (320, 240));
    assert!((home_aspect(Platform::Psx, 1.0, (320, 240), false) - 4.0 / 3.0).abs() < 1e-4);
    for panel in [(960, 640), (1920, 1080), (1240, 1080), (720, 720)] {
        assert_eq!(default_mode(Platform::Psx, panel), VideoMode::Aspect, "{panel:?}");
    }
}
