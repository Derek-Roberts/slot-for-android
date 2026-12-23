//! The themes. Each one is a file in crates/slot-ui/themes/, read here once;
//! docs/THEMES.md says how to write one. A theme must be complete: it gives
//! every shelf its Default wallpaper's colours and, when its pages take the
//! colours of the console on screen, every console its page colours.
//! `parse` lists everything a file lacks or gets wrong. The player's own
//! themes come from the Themes folder of slot.'s files (the slot. folder
//! brings them), read by `read_player_themes` and put beside the built-in
//! ones by `set_player_themes`.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;

use crate::menu_style::MenuPalette;
use crate::mosaic::MOSAIC_KEYS;

include!(concat!(env!("OUT_DIR"), "/themes.rs"));

/// The consoles whose bar a cart goes into, in bitmaps::home_slot's order
/// (bitmaps::console_slot_family gives a cart's).
pub const CONSOLES: [&str; 19] = [
    "famicom",
    "nes",
    "super_nintendo",
    "mega_drive",
    "game_boy",
    "game_boy_color",
    "game_boy_advance",
    "neo_geo_pocket",
    "wonderswan",
    "wonderswan_color",
    "game_gear",
    "master_system",
    "lynx",
    "pokemon_mini",
    "pico8",
    "neo_geo",
    "pc_engine",
    "android",
    "playstation",
];

/// Which drawings of the console bars a theme shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bars {
    /// Each console's bar in its own plastic.
    Console,
    Dark,
    Light,
}

impl Bars {
    /// The set bitmaps::home_slot draws.
    pub fn index(self) -> usize {
        match self {
            Bars::Console => 0,
            Bars::Dark => 1,
            Bars::Light => 2,
        }
    }
}

/// A Default wallpaper's two colours: the drawing's ground and its lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mosaic {
    pub ground: [u8; 3],
    pub line: [u8; 3],
}

/// What colours the pages (Settings, the library, Cart Studio...) take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pages {
    /// The pages' own dark art.
    Art,
    /// The same colours whatever is on screen.
    Colours(MenuPalette),
    /// The colours of the console whose bar is on screen, in CONSOLES' order.
    Console([MenuPalette; 19]),
}

/// One theme, as its file describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeDef {
    /// Its file's name: what the settings keep.
    pub id: String,
    /// What Settings shows.
    pub name: String,
    /// Where it comes in Settings' ring, the lowest first.
    pub order: i64,
    /// Black grounds under the pages and the shelf, for OLED screens.
    pub black: bool,
    /// A light theme: dark words on slot.'s own bar, on the clock and on
    /// the status icons.
    pub light: bool,
    pub bars: Bars,
    pub pages: Pages,
    /// Each shelf's Default wallpaper, in mosaic::MOSAIC_KEYS' order.
    pub shelves: [Mosaic; 20],
}

impl ThemeDef {
    /// The pages' colours while console `family`'s bar is on screen; None
    /// keeps the pages' own art.
    pub fn palette(&self, family: usize) -> Option<MenuPalette> {
        match &self.pages {
            Pages::Art => None,
            Pages::Colours(palette) => Some(*palette),
            Pages::Console(all) => Some(all[family.min(CONSOLES.len() - 1)]),
        }
    }

    /// Shelf `shelf`'s Default wallpaper colours.
    pub fn mosaic(&self, shelf: usize) -> Option<Mosaic> {
        self.shelves.get(shelf).copied()
    }
}

fn built_in() -> &'static [ThemeDef] {
    static BUILT: OnceLock<Vec<ThemeDef>> = OnceLock::new();
    BUILT.get_or_init(|| {
        BUILT_IN.iter().filter_map(|(id, text)| parse(id, text).ok()).collect()
    })
}

/// The themes on offer now: the built-in ones and the player's.
static CURRENT: RwLock<Option<&'static [ThemeDef]>> = RwLock::new(None);

/// Every theme, in Settings' order. Never empty: the tests read every file.
pub fn all() -> &'static [ThemeDef] {
    if let Some(all) = *CURRENT.read().unwrap_or_else(|e| e.into_inner()) {
        return all;
    }
    set_player_themes(Vec::new());
    all()
}

/// The built-in themes and `player`'s, sorted. Each change keeps the
/// previous list alive (a few hundred bytes): settings and faces hold
/// references to its themes.
pub fn set_player_themes(player: Vec<ThemeDef>) {
    let mut all: Vec<ThemeDef> = built_in().to_vec();
    all.extend(player);
    all.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    let all: &'static [ThemeDef] = Box::leak(all.into_boxed_slice());
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(all);
}

/// The player's theme files in `dir` (Themes/, *.toml), and what is wrong
/// with the others, one line each: a theme that isn't complete, that takes
/// a built-in theme's file name, or another theme's name, is left out.
pub fn read_player_themes(dir: &Path) -> (Vec<ThemeDef>, Vec<String>) {
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("toml")))
        .collect();
    files.sort();
    let (mut themes, mut problems) = (Vec::<ThemeDef>::new(), Vec::new());
    for path in files {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = path.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let text = match std::fs::metadata(&path) {
            Ok(meta) if meta.len() > 64 * 1024 => {
                problems.push(format!("{file}: larger than 64 KB"));
                continue;
            }
            _ => match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) => {
                    problems.push(format!("{file}: {error}"));
                    continue;
                }
            },
        };
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            problems.push(format!("{file}: a theme's file name takes only letters, digits, - and _"));
            continue;
        }
        if built_in().iter().any(|theme| theme.id == id) {
            problems.push(format!("{file}: {id} is a built-in theme; give the file another name"));
            continue;
        }
        match parse(&id, &text) {
            Ok(theme) => {
                let taken = built_in().iter().chain(&themes)
                    .any(|other| other.name.eq_ignore_ascii_case(&theme.name));
                if taken {
                    problems.push(format!("{file}: another theme is already called {}", theme.name));
                } else {
                    themes.push(theme);
                }
            }
            Err(errors) => problems.push(format!("{file}: {}", errors.join("; "))),
        }
    }
    (themes, problems)
}

/// Theme `index` in all(), the first one when there is no such theme.
pub fn get(index: usize) -> &'static ThemeDef {
    let all = all();
    all.get(index).unwrap_or(&all[0])
}

/// The theme whose file is `id`.
pub fn named(id: &str) -> Option<&'static ThemeDef> {
    all().iter().find(|theme| theme.id == id)
}

/// Where the theme whose file is `id` comes in all().
pub fn find(id: &str) -> Option<usize> {
    all().iter().position(|theme| theme.id == id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTheme {
    name: String,
    order: i64,
    #[serde(default)]
    black: bool,
    #[serde(default)]
    light: bool,
    bars: String,
    pages: String,
    colours: Option<RawPage>,
    #[serde(default)]
    consoles: BTreeMap<String, RawPage>,
    #[serde(default)]
    shelves: BTreeMap<String, RawMosaic>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPage {
    ground: String,
    pill: String,
    ink: Option<String>,
    shelf: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMosaic {
    ground: String,
    line: String,
}

#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    fn colour(&mut self, what: &str, value: &str) -> [u8; 3] {
        hex(value).unwrap_or_else(|| {
            self.0.push(format!(
                "{what}: {value:?} is not a colour such as \"#1c1c20\""
            ));
            [0; 3]
        })
    }

    fn page(&mut self, what: &str, raw: &RawPage) -> MenuPalette {
        MenuPalette {
            ground: self.colour(&format!("{what}.ground"), &raw.ground),
            pill: self.colour(&format!("{what}.pill"), &raw.pill),
            ink: raw
                .ink
                .as_ref()
                .map(|ink| self.colour(&format!("{what}.ink"), ink)),
            shelf: self.colour(&format!("{what}.shelf"), &raw.shelf),
        }
    }

    /// One entry for each of `keys`, in their order; `table` must have
    /// every key and nothing else.
    fn every<T, R>(
        &mut self,
        table: &str,
        keys: &[&str],
        raw: &BTreeMap<String, R>,
        mut read: impl FnMut(&mut Self, &str, &R) -> T,
        missing: T,
    ) -> Vec<T>
    where
        T: Clone,
    {
        for key in raw.keys() {
            if !keys.contains(&key.as_str()) {
                self.0.push(format!(
                    "{table}.{key}: no such {table} (they are {})",
                    keys.join(", ")
                ));
            }
        }
        keys.iter()
            .map(|key| match raw.get(*key) {
                Some(entry) => read(self, &format!("{table}.{key}"), entry),
                None => {
                    self.0.push(format!("{table}.{key} is missing"));
                    missing.clone()
                }
            })
            .collect()
    }
}

/// Reads theme file `id` (its name without .toml), or everything wrong
/// with it.
pub fn parse(id: &str, text: &str) -> Result<ThemeDef, Vec<String>> {
    let mut raw: RawTheme = toml::from_str(text).map_err(|error| vec![error.to_string()])?;
    // Themes written before the Android shelf (3.5.0) have no Android
    // entries: it takes PICO-8's, the other dark cart of slot.'s own.
    if !raw.consoles.contains_key("android") {
        if let Some(page) = raw.consoles.get("pico8").cloned() {
            raw.consoles.insert("android".into(), page);
        }
    }
    if !raw.shelves.contains_key("ANDROID") {
        if let Some(mosaic) = raw.shelves.get("PICO8").cloned() {
            raw.shelves.insert("ANDROID".into(), mosaic);
        }
    }
    // Themes written before PlayStation 1 support fall back to Super Nintendo's
    // light grey console palette and shelf colours.
    if !raw.consoles.contains_key("playstation") {
        if let Some(page) = raw.consoles.get("super_nintendo").cloned() {
            raw.consoles.insert("playstation".into(), page);
        }
    }
    if !raw.shelves.contains_key("PSX") {
        if let Some(mosaic) = raw.shelves.get("SNES").cloned() {
            raw.shelves.insert("PSX".into(), mosaic);
        }
    }
    let mut problems = Problems::default();
    if raw.name.trim().is_empty() {
        problems.0.push("name is empty".into());
    }
    let bars = match raw.bars.as_str() {
        "console" => Bars::Console,
        "dark" => Bars::Dark,
        "light" => Bars::Light,
        other => {
            problems.0.push(format!(
                "bars: {other:?} is none of \"console\", \"dark\" or \"light\""
            ));
            Bars::Dark
        }
    };
    let blank = MenuPalette {
        ground: [0; 3],
        pill: [0; 3],
        ink: None,
        shelf: [0; 3],
    };
    let pages = match raw.pages.as_str() {
        "art" => Pages::Art,
        "colours" => match &raw.colours {
            Some(colours) => Pages::Colours(problems.page("colours", colours)),
            None => {
                problems
                    .0
                    .push("pages = \"colours\" needs a colours table".into());
                Pages::Art
            }
        },
        "console" => {
            let all = problems.every(
                "consoles",
                &CONSOLES,
                &raw.consoles,
                |p, what, page| p.page(what, page),
                blank,
            );
            Pages::Console(all.try_into().unwrap_or([blank; 19]))
        }
        other => {
            problems.0.push(format!(
                "pages: {other:?} is none of \"art\", \"colours\" or \"console\""
            ));
            Pages::Art
        }
    };
    if raw.colours.is_some() && raw.pages != "colours" {
        problems
            .0
            .push("colours is only read with pages = \"colours\"".into());
    }
    if !raw.consoles.is_empty() && raw.pages != "console" {
        problems
            .0
            .push("consoles are only read with pages = \"console\"".into());
    }
    let none = Mosaic {
        ground: [0; 3],
        line: [0; 3],
    };
    let shelves = problems.every(
        "shelves",
        &MOSAIC_KEYS,
        &raw.shelves,
        |p, what, mosaic| Mosaic {
            ground: p.colour(&format!("{what}.ground"), &mosaic.ground),
            line: p.colour(&format!("{what}.line"), &mosaic.line),
        },
        none,
    );
    if !problems.0.is_empty() {
        return Err(problems.0);
    }
    Ok(ThemeDef {
        id: id.to_owned(),
        name: raw.name,
        order: raw.order,
        black: raw.black,
        light: raw.light,
        bars,
        pages,
        shelves: shelves.try_into().unwrap_or([none; 20]),
    })
}

fn hex(value: &str) -> Option<[u8; 3]> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_file_is_complete() {
        for (id, text) in BUILT_IN {
            if let Err(problems) = parse(id, text) {
                panic!("themes/{id}.toml:\n  {}", problems.join("\n  "));
            }
        }
        assert_eq!(all().len(), BUILT_IN.len());
    }

    #[test]
    fn the_example_theme_in_the_guide_is_complete() {
        let text = include_str!("../../../docs/themes/example.toml");
        if let Err(problems) = parse("example", text) {
            panic!("docs/themes/example.toml:\n  {}", problems.join("\n  "));
        }
    }

    #[test]
    fn themes_have_their_own_names_and_places() {
        let all = all();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(
                    a.name.to_lowercase(),
                    b.name.to_lowercase(),
                    "{} and {}",
                    a.id,
                    b.id
                );
                assert_ne!(a.order, b.order, "{} and {}", a.id, b.id);
            }
        }
        assert_eq!(
            all.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["dark", "oled", "light", "original"]
        );
    }

    #[test]
    fn a_theme_missing_a_shelf_or_a_console_says_which() {
        let original = BUILT_IN.iter().find(|(id, _)| *id == "original").unwrap().1;
        let text: String = original
            .lines()
            .filter(|line| !line.starts_with("shelves.PCE") && !line.starts_with("consoles.lynx"))
            .map(|line| format!("{line}\n"))
            .collect();
        let problems = parse("original", &text).unwrap_err();
        assert_eq!(
            problems,
            ["consoles.lynx is missing", "shelves.PCE is missing"]
        );
    }

    #[test]
    fn a_wrong_value_or_an_unknown_key_is_named() {
        let dark = BUILT_IN.iter().find(|(id, _)| *id == "dark").unwrap().1;
        let bad = dark.replace("bars = \"dark\"", "bars = \"blue\"").replace(
            "shelves.GBA = { ground = \"#161618\"",
            "shelves.GBA = { ground = \"161618\"",
        );
        let problems = parse("dark", &bad).unwrap_err();
        assert!(
            problems.iter().any(|p| p.starts_with("bars: \"blue\"")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.starts_with("shelves.GBA.ground")),
            "{problems:?}"
        );
        let unknown = parse(
            "dark",
            &format!("{dark}\nshelves.N64 = {{ ground = \"#000000\", line = \"#000000\" }}\n"),
        )
        .unwrap_err();
        assert!(
            unknown[0].starts_with("shelves.N64: no such shelves"),
            "{unknown:?}"
        );
        assert!(parse("dark", &format!("{dark}\ncolour = 1\n")).is_err());
    }

    #[test]
    fn pages_in_a_consoles_colours_write_as_the_clock_on_its_bar() {
        for theme in all().iter().filter(|t| matches!(t.pages, Pages::Console(_)) && t.bars == Bars::Console) {
            for family in 0..CONSOLES.len() {
                let dark = crate::bitmaps::console_slot_takes_dark_ink(family, Bars::Console.index());
                assert_eq!(theme.palette(family).unwrap().ink.is_some(), dark, "{} {}", theme.id, CONSOLES[family]);
            }
        }
        // The GBA's indigo and the Mega Drive's black keep white words, the
        // silver Neo Geo Pocket writes dark, the black Neo Geo white and the
        // white PC Engine dark.
        let original = named("original").unwrap();
        let ink = |family| original.palette(family).unwrap().ink.is_some();
        assert_eq!([6, 3, 7, 8, 9, 14, 15, 16].map(ink), [false, false, true, true, false, false, false, true]);
    }

    #[test]
    fn every_console_has_its_own_original_colours() {
        let original = named("original").unwrap();
        for a in 0..CONSOLES.len() {
            for b in a + 1..CONSOLES.len() {
                assert_ne!(original.palette(a), original.palette(b), "{} and {}", CONSOLES[a], CONSOLES[b]);
            }
        }
    }


    #[test]
    fn the_players_themes_are_read_and_the_wrong_ones_named() {
        let dir = std::env::temp_dir().join(format!("slot-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let example = include_str!("../../../docs/themes/example.toml");
        std::fs::write(dir.join("sage.toml"), example).unwrap();
        std::fs::write(dir.join("light.toml"), example).unwrap();
        std::fs::write(dir.join("twin.toml"), example).unwrap();
        std::fs::write(dir.join("broken.toml"), example.replace("shelves.PCE", "# shelves.PCE")).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a theme").unwrap();
        let (themes, problems) = read_player_themes(&dir);
        assert_eq!(themes.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["sage"]);
        assert_eq!(problems, [
            "broken.toml: shelves.PCE is missing",
            "light.toml: light is a built-in theme; give the file another name",
            "twin.toml: another theme is already called Sage",
        ]);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
