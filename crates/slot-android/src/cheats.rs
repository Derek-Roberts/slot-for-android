//! Cheats, as in RetroArch: every cheat file of libretro-database comes
//! with slot. (packed by tools/cheats/pack.py, CC BY-SA 4.0), found for a
//! game by its checksum (No-Intro) or, failing that, by its name.
//!
//! The cheats a player turns on are kept per game in a RetroArch .cht file
//! (Cheats/<system>/<game>.cht) holding just those, and are applied again
//! each time the game starts.
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use slot_store::Platform;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cheat {
    pub desc: String,
    pub code: String,
}

/// One cheat file of the game: "Game Genie", "Action Replay", "Codes"...
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub label: String,
    pub cheats: Vec<Cheat>,
}

fn pack(platform: Platform) -> &'static [u8] {
    match platform {
        Platform::Gb => include_bytes!("../cheats/gb.cht.z"),
        Platform::Gbc => include_bytes!("../cheats/gbc.cht.z"),
        Platform::Gba => include_bytes!("../cheats/gba.cht.z"),
        Platform::Nes => include_bytes!("../cheats/nes.cht.z"),
        Platform::Snes => include_bytes!("../cheats/snes.cht.z"),
        Platform::Md => include_bytes!("../cheats/md.cht.z"),
        Platform::Sms => include_bytes!("../cheats/sms.cht.z"),
        Platform::Gg => include_bytes!("../cheats/gg.cht.z"),
        Platform::Ws => include_bytes!("../cheats/ws.cht.z"),
        // Neither NeoPop nor RACE applies cheats (retro_cheat_set does
        // nothing): no pack, so no game offers any.
        Platform::Ngp => &[],
        // Handy, Beetle Lynx, PokeMini and fake-08 apply none either.
        Platform::Lynx | Platform::Pokemini | Platform::Pico8 => &[],
        // PC Engine: Beetle PCE Fast's codes (Beetle PCE, the SuperGrafx
        // games' core, applies none).
        Platform::Pce => include_bytes!("../cheats/pce.cht.z"),
        // PlayStation 1: no bundled pack (custom cheats live in CustomCheats/PSX/).
        Platform::Psx => &[],
        // FinalBurn Neo and Geolith apply no libretro cheats (FinalBurn Neo
        // reads its own cheat files as core options).
        Platform::NeoGeo => &[],
        // An Android game is its own app: slot. has no cheats for it.
        Platform::Android => &[],
    }
}

/// The tags naming a cheat device, after the game's own name.
const DEVICES: [&str; 8] = ["Action Replay", "Pro Action Replay", "Game Genie", "GameShark",
    "Code Breaker", "Xploder", "Game Genie 2", "diff"];

fn strip_devices(mut stem: &str) -> &str {
    'outer: loop {
        for tag in DEVICES {
            if let Some(rest) = stem.strip_suffix(')')
                .and_then(|s| s.strip_suffix(tag))
                .and_then(|s| s.strip_suffix(" (")) {
                stem = rest;
                continue 'outer;
            }
        }
        return stem;
    }
}

/// The bare title: no tags, lower case, words only.
fn title(name: &str) -> String {
    let mut bare = String::new();
    let mut depth = 0u32;
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => bare.push(c),
            _ => {}
        }
    }
    let lower = bare.to_lowercase();
    lower.split(|c: char| !c.is_ascii_alphanumeric() && c.is_ascii())
        .filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The device tag of a cheat file, else its first tag (a region), else "Codes".
fn label_of(stem: &str) -> String {
    let device = DEVICES.iter().filter(|tag| **tag != "diff")
        .find(|tag| stem.contains(&format!("({tag})")));
    match device {
        Some(tag) => (*tag).to_owned(),
        None => "Codes".to_owned(),
    }
}

fn region_of(stem: &str) -> Option<&str> {
    let start = stem.find(" (")? + 2;
    let end = stem[start..].find(')')? + start;
    Some(&stem[start..end])
}

/// RetroArch's file names: the game's name with & and the characters a
/// file name can't hold as "_".
fn file_safe(name: &str) -> String {
    name.chars().map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c }).collect()
}

/// The checksums the game may have in No-Intro: the whole file, and
/// without a NES (iNES), SNES or PC Engine copier header.
pub fn rom_checksums(platform: Platform, rom: &[u8]) -> Vec<u32> {
    let crc = |data: &[u8]| { let mut c = flate2::Crc::new(); c.update(data); c.sum() };
    let mut sums = vec![crc(rom)];
    if platform == Platform::Nes && rom.len() > 16 && rom.starts_with(b"NES\x1a") {
        sums.push(crc(&rom[16..]));
    }
    if platform == Platform::Snes && rom.len() > 512 && rom.len() % 1024 == 512 {
        sums.push(crc(&rom[512..]));
    }
    if platform == Platform::Pce && rom.len() > 512 && rom.len() % 8192 == 512 {
        sums.push(crc(&rom[512..]));
    }
    sums
}

/// The game's cheat files, best first. Empty when there are none.
pub fn lookup(platform: Platform, checksums: &[u32], rom_stem: &str) -> Vec<Source> {
    let mut text = String::new();
    if flate2::read::ZlibDecoder::new(pack(platform)).read_to_string(&mut text).is_err() {
        return Vec::new();
    }
    let wanted: Vec<String> = checksums.iter().map(|c| format!("{c:08x}")).collect();
    let mut picked: BTreeSet<usize> = BTreeSet::new();
    let mut names: Vec<&str> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("R ") {
            let mut parts = rest.splitn(2, ' ');
            let (Some(crc), Some(files)) = (parts.next(), parts.next()) else { continue };
            if wanted.iter().any(|w| w == crc) {
                picked.extend(files.split(',').filter_map(|i| i.parse::<usize>().ok()));
            }
        } else if let Some(name) = line.strip_prefix("F ") {
            names.push(name);
        }
    }
    if picked.is_empty() {
        // Not a No-Intro dump: the ROM's own file name, as RetroArch would.
        let stem = file_safe(rom_stem);
        picked.extend(names.iter().enumerate()
            .filter(|(_, name)| strip_devices(name) == stem).map(|(i, _)| i));
        if picked.is_empty() {
            let bare = title(rom_stem);
            if !bare.is_empty() {
                picked.extend(names.iter().enumerate()
                    .filter(|(_, name)| title(name) == bare).map(|(i, _)| i));
            }
        }
    }
    if picked.is_empty() { return Vec::new(); }
    let mut sources: Vec<(String, Source)> = Vec::new();
    let mut file = 0usize;
    let mut current: Option<usize> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("F ") {
            current = None;
            if picked.contains(&file) {
                sources.push((name.to_owned(), Source { label: label_of(name), cheats: Vec::new() }));
                current = Some(sources.len() - 1);
            }
            file += 1;
        } else if let (Some(rest), Some(at)) = (line.strip_prefix("C "), current) {
            if let Some((desc, code)) = rest.split_once('\t') {
                sources[at].1.cheats.push(Cheat { desc: desc.to_owned(), code: code.to_owned() });
            }
        }
    }
    // Two files of one kind (two regions): tell them apart.
    let labels: Vec<String> = sources.iter().map(|(_, s)| s.label.clone()).collect();
    for (name, source) in &mut sources {
        if labels.iter().filter(|l| **l == source.label).count() > 1 {
            if let Some(region) = region_of(name) {
                source.label = format!("{} ({region})", source.label);
            }
        }
    }
    // The game's own codes first, then the devices, as named.
    sources.sort_by_key(|(_, s)| (s.label != "Codes", s.label.clone()));
    sources.into_iter().map(|(_, s)| s).filter(|s| !s.cheats.is_empty()).collect()
}

/// FinalBurn Neo's own cheat file for a Neo Geo set (<set>.ini, as in
/// finalburnneo/FBNeo-cheats, packed by tools/cheats/pack_fbneo.py).
pub fn fbneo_ini(set: &str) -> Option<String> {
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(FBNEO_PACK)
        .read_to_string(&mut text).ok()?;
    let set = set.to_ascii_lowercase();
    let mut lines = text.lines();
    if lines.next() != Some("slot-fbneo-cheats 1") { return None; }
    let mut ini: Option<String> = None;
    for line in lines {
        if let Some(name) = line.strip_prefix("S ") {
            if ini.is_some() { break; }
            if name == set { ini = Some(String::new()); }
        } else if let (Some(ini), Some(body)) = (ini.as_mut(), line.strip_prefix("L ").or((line == "L").then_some(""))) {
            ini.push_str(body);
            ini.push('\n');
        }
    }
    ini
}

/// "3 - Mission 4" -> "Mission 4" (FinalBurn Neo numbers its values).
pub fn option_value_label(value: &str) -> &str {
    value.split_once(" - ").filter(|(n, _)| n.trim().parse::<u32>().is_ok())
        .map(|(_, label)| label.trim()).unwrap_or(value)
}

/// The option a FinalBurn Neo cheat sets ("option:<key>=<value>"), if it is one.
pub fn option_key(code: &str) -> Option<&str> {
    code.strip_prefix("option:")?.split_once('=').map(|(key, _)| key)
}

const FBNEO_PACK: &[u8] = include_bytes!("../cheats/neogeo-fbneo.cht.z");

/// Write the set's cheat file where FinalBurn Neo reads it
/// (<system>/fbneo/cheats/<set>.ini) before the game starts. A file
/// already there (the player's own) is kept. A set the pack has no cheats
/// for is noted (.<set>.none-<pack size>), so its next launches don't
/// unpack the whole pack again; another pack notes again.
pub fn stage_fbneo(system_dir: &Path, set: &str) -> std::io::Result<bool> {
    let dir = system_dir.join("fbneo").join("cheats");
    let set = set.to_ascii_lowercase();
    let file = dir.join(format!("{set}.ini"));
    if file.exists() { return Ok(false); }
    let none = dir.join(format!(".{set}.none-{}", FBNEO_PACK.len()));
    if none.exists() { return Ok(false); }
    let Some(ini) = fbneo_ini(&set) else {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&none, [])?;
        return Ok(false);
    };
    std::fs::create_dir_all(&dir)?;
    let partial = dir.join(format!(".{}.ini.part", set.to_ascii_lowercase()));
    std::fs::write(&partial, ini)?;
    std::fs::rename(&partial, &file)?;
    Ok(true)
}

/// The player's own cheat file for a game (slot. 2.5): put in the slot.
/// folder's CustomCheats/<system>/<game>.cht, it reaches slot.'s files with
/// the folder. Named like the ROM, as RetroArch's; else like the game's
/// title. Every cheat in it is offered, on or off. `Err` for a file that
/// holds no cheat slot. can read.
pub fn custom(storage: &Path, platform: Platform, rom_stem: &str, title: &str)
    -> Option<Result<Source, ()>> {
    let dir = storage.join("CustomCheats").join(platform.dir_name());
    let file = [rom_stem, title].into_iter().filter(|n| !n.is_empty())
        .flat_map(|name| [name.to_owned(), file_safe(name)])
        .map(|name| dir.join(format!("{name}.cht")))
        .find(|path| path.is_file())?;
    let text = std::fs::read_to_string(&file).ok()?;
    let cheats: Vec<Cheat> = parse_cht(&text).into_iter().map(|(cheat, _)| cheat).collect();
    Some(if cheats.is_empty() { Err(()) } else { Ok(Source { label: "My Cheats".into(), cheats }) })
}

/// Where a game's cheats turned on are kept.
pub fn saved_path(storage: &Path, platform: Platform, rom_stem: &str) -> PathBuf {
    storage.join("Cheats").join(platform.dir_name()).join(format!("{rom_stem}.cht"))
}

/// Where new cheats wait to prove themselves, beside the game's saved ones:
/// the set that worked before them. Still there when the game opens again,
/// the game stopped with the new ones and slot. was closed (3.4.0-beta5: a
/// cheat for 007 NightFire left mGBA looping in one frame, slot. frozen).
/// Its ".tmp" keeps it out of the slot. folder's copies.
pub fn trial_path(saved: &Path) -> PathBuf { saved.with_extension("cht.trial.tmp") }

/// How long the game must run with new cheats before they are trusted.
pub const TRIAL: std::time::Duration = std::time::Duration::from_secs(3);

/// The marker, and since when the game has run with the new cheats.
static TRIAL_OPEN: std::sync::Mutex<Option<(PathBuf, Option<std::time::Instant>)>> = std::sync::Mutex::new(None);
static DROPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// New cheats are tried: [before] stays as the set to go back to.
pub fn begin_trial(saved: &Path, before: &[Cheat]) {
    let mut text = format!("cheats = {}\n", before.len());
    for (i, cheat) in before.iter().enumerate() {
        text.push_str(&format!("\ncheat{i}_desc = \"{}\"\ncheat{i}_code = \"{}\"\ncheat{i}_enable = true\n",
            quoted(&cheat.desc), quoted(&cheat.code)));
    }
    let marker = trial_path(saved);
    if let Some(dir) = marker.parent() { let _ = std::fs::create_dir_all(dir); }
    if std::fs::write(&marker, text).is_ok() {
        *TRIAL_OPEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((marker, None));
    }
}

/// A frame ran with the new cheats, or [force]: the game closed as it
/// should. Once the game has run TRIAL with them, they are kept.
pub fn end_trial(force: bool) {
    let mut open = TRIAL_OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let Some((_, running)) = open.as_mut() else { return };
    let since = *running.get_or_insert_with(std::time::Instant::now);
    if force || since.elapsed() >= TRIAL {
        if let Some((marker, _)) = open.take() { let _ = std::fs::remove_file(marker); }
    }
}

/// Whether new cheats are being tried (checked each frame, cheaply).
pub fn in_trial() -> bool {
    TRIAL_OPEN.try_lock().map(|open| open.is_some()).unwrap_or(true)
}

/// The cheats to turn on as the game opens: the saved ones, or, when the
/// game stopped with new ones last time, those before them.
pub fn read_for_start(saved: &Path) -> Vec<Cheat> {
    let marker = trial_path(saved);
    if marker.is_file() {
        let before = read_saved(&marker);
        let _ = write_saved(saved, &before);
        let _ = std::fs::remove_file(&marker);
        DROPPED.store(true, std::sync::atomic::Ordering::Release);
        crate::log_warn(&format!("Cheats: the game stopped with new ones; back to the {} before", before.len()));
        return before;
    }
    read_saved(saved)
}

/// Once: the last cheats were turned back off as the game opened.
pub fn take_dropped() -> bool {
    DROPPED.swap(false, std::sync::atomic::Ordering::AcqRel)
}

/// The cheats turned on for a game (a RetroArch .cht: only enabled ones).
pub fn read_saved(path: &Path) -> Vec<Cheat> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut cheats: Vec<Cheat> = parse_cht(&text).into_iter().filter(|(_, on)| *on)
        .map(|(cheat, _)| cheat).collect();
    // An enabled code saved before beta8 must match the corrected built-in
    // entry. Do not edit the player's CustomCheats or other games.
    if path.file_name().and_then(|n| n.to_str()) == Some("Air Zonk (USA).cht")
        && path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("PCE")
        && path.parent().and_then(|p| p.parent()).and_then(|p| p.file_name())
            .and_then(|n| n.to_str()) == Some("Cheats") {
        for cheat in &mut cheats {
            if cheat.desc == "Invincibility" && cheat.code == "1f1a82:00+1f1a81:01" {
                cheat.code = "1f1a82:01+1f1a81:02".into();
            }
        }
    }
    cheats
}

fn parse_cht(text: &str) -> Vec<(Cheat, bool)> {
    let mut entries: std::collections::BTreeMap<usize, (String, String, bool)> = Default::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let Some(rest) = key.strip_prefix("cheat") else { continue };
        let Some((index, field)) = rest.split_once('_') else { continue };
        let Ok(index) = index.parse::<usize>() else { continue };
        let value = value.trim().trim_matches('"').to_owned();
        let entry = entries.entry(index).or_default();
        match field {
            "desc" => entry.0 = value,
            "code" => entry.1 = value,
            "enable" => entry.2 = value == "true",
            _ => {}
        }
    }
    entries.into_values().filter(|(_, code, _)| !code.is_empty())
        .map(|(desc, code, on)| (Cheat { desc, code }, on)).collect()
}

fn quoted(text: &str) -> String { text.replace('"', "'") }

/// Keep the cheats turned on; none removes the file.
pub fn write_saved(path: &Path, cheats: &[Cheat]) -> std::io::Result<()> {
    if cheats.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let mut text = format!("cheats = {}\n", cheats.len());
    for (i, cheat) in cheats.iter().enumerate() {
        text.push_str(&format!("\ncheat{i}_desc = \"{}\"\ncheat{i}_code = \"{}\"\ncheat{i}_enable = true\n",
            quoted(&cheat.desc), quoted(&cheat.code)));
    }
    let partial = path.with_extension("cht.partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_cheats_the_game_stopped_with_are_turned_back() {
        let dir = std::env::temp_dir().join(format!("slot-cheat-trial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let saved = dir.join("Cheats").join("GBA").join("Game.cht");
        let good = vec![Cheat { desc: "Lives".into(), code: "02000000:09".into() }];
        let bad = vec![good[0].clone(), Cheat { desc: "Freeze".into(), code: "03000000:FF".into() }];
        write_saved(&saved, &good).unwrap();
        // Turned on, then slot. closed before the game ran with them.
        begin_trial(&saved, &good);
        write_saved(&saved, &bad).unwrap();
        *TRIAL_OPEN.lock().unwrap() = None;
        assert_eq!(read_for_start(&saved), good);
        assert_eq!(read_saved(&saved), good, "the good set is saved again");
        assert!(!trial_path(&saved).exists());
        assert!(take_dropped() && !take_dropped(), "said once");
        // Tried, and the game closed as it should: kept.
        begin_trial(&saved, &good);
        write_saved(&saved, &bad).unwrap();
        end_trial(true);
        assert_eq!(read_for_start(&saved), bad);
        assert!(!take_dropped());
        // None before: the game opens with none.
        let _ = std::fs::remove_file(&saved);
        begin_trial(&saved, &[]);
        write_saved(&saved, &bad).unwrap();
        *TRIAL_OPEN.lock().unwrap() = None;
        assert!(read_for_start(&saved).is_empty());
        assert!(!saved.exists());
        take_dropped();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn neo_geo_sets_have_final_burn_neos_own_cheats() {
        let ini = fbneo_ini("mslug").expect("mslug");
        assert!(ini.contains("cheat \"Infinite Time\""));
        assert!(fbneo_ini("MSLUG").is_some());
        assert!(fbneo_ini("not-a-set").is_none());
        assert_eq!(option_value_label("3 - Mission 4"), "Mission 4");
        assert_eq!(option_key("option:fbneo-cheat-0-mslug-Infinite_Time=1 - Enabled"),
            Some("fbneo-cheat-0-mslug-Infinite_Time"));
        assert_eq!(option_key("010F-3C"), None);
        let dir = std::env::temp_dir().join(format!("slot-fbneo-cheats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(stage_fbneo(&dir, "mslug").unwrap());
        let file = dir.join("fbneo/cheats/mslug.ini");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), ini);
        // The player's own file is kept.
        std::fs::write(&file, "mine").unwrap();
        assert!(!stage_fbneo(&dir, "mslug").unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        // A set with no cheats is noted once, and nothing else is written.
        assert!(!stage_fbneo(&dir, "not-a-set").unwrap());
        let none = dir.join(format!("fbneo/cheats/.not-a-set.none-{}", FBNEO_PACK.len()));
        assert!(none.is_file());
        assert!(!dir.join("fbneo/cheats/not-a-set.ini").exists());
        assert!(!stage_fbneo(&dir, "not-a-set").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_players_own_cheat_file_comes_first_by_rom_name() {
        let root = std::env::temp_dir().join(format!("slot-custom-cheats-{}", std::process::id()));
        let dir = root.join("CustomCheats").join(Platform::Gba.dir_name());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Pokemon Emerald (USA).cht"),
            "cheats = 1\ncheat0_desc = \"Rare Candy\"\ncheat0_code = \"ABCD1234\"\ncheat0_enable = false\n").unwrap();
        let found = custom(&root, Platform::Gba, "Pokemon Emerald (USA)", "").unwrap().unwrap();
        assert_eq!(found.label, "My Cheats");
        assert_eq!(found.cheats, vec![Cheat { desc: "Rare Candy".into(), code: "ABCD1234".into() }]);
        std::fs::write(dir.join("Broken.cht"), "nothing here").unwrap();
        assert!(custom(&root, Platform::Gba, "Broken", "").unwrap().is_err());
        assert!(custom(&root, Platform::Gba, "Missing", "").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_pack_opens() {
        // No Neo Geo Pocket pack: its cores apply no cheats.
        assert!(pack(Platform::Ngp).is_empty());
        assert!(lookup(Platform::Ngp, &[0], "Metal Slug - 1st Mission (World)").is_empty());
        assert!(pack(Platform::Lynx).is_empty() && pack(Platform::Pokemini).is_empty());
        // PlayStation 1 uses CustomCheats/PSX/ (no bundled pack).
        assert!(pack(Platform::Psx).is_empty());
        // An Android game is no ROM: nothing to cheat with.
        assert!(pack(Platform::Android).is_empty());
        for platform in Platform::ALL.into_iter()
            .filter(|p| !matches!(p, Platform::Ngp | Platform::Lynx | Platform::Pokemini | Platform::Pico8
                | Platform::NeoGeo | Platform::Psx | Platform::Android)) {
            let mut text = String::new();
            flate2::read::ZlibDecoder::new(pack(platform)).read_to_string(&mut text).unwrap();
            assert!(text.starts_with("slot-cheats 1\n"), "{platform:?}");
            assert!(text.lines().any(|l| l.starts_with("R ")), "{platform:?}");
        }
    }

    #[test]
    fn air_zonk_invincibility_uses_the_verified_code() {
        let sources = lookup(Platform::Pce, &[], "Air Zonk (USA)");
        let codes: Vec<_> = sources.iter().flat_map(|source| &source.cheats).collect();
        assert_eq!(codes.iter().filter(|cheat| cheat.desc == "Invincibility").count(), 1);
        assert!(codes.iter().any(|cheat| cheat.desc == "Invincibility"
            && cheat.code == "1f1a82:01+1f1a81:02"));
        assert!(codes.iter().any(|cheat| cheat.desc == "Infinite Lives"
            && cheat.code == "1f00b2:0a"));
        let root = std::env::temp_dir().join(format!("slot-air-zonk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let path = saved_path(&root, Platform::Pce, "Air Zonk (USA)");
        write_saved(&path, &[Cheat { desc: "Invincibility".into(),
            code: "1f1a82:00+1f1a81:01".into() }]).unwrap();
        assert_eq!(read_saved(&path)[0].code, "1f1a82:01+1f1a81:02");
        assert!(std::fs::read_to_string(&path).unwrap().contains("1f1a82:00+1f1a81:01"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pc_engine_cheats_by_checksum_with_or_without_a_header() {
        // Beetle PCE Fast's raw RAM codes (1Fxxxx:xx), found for a HuCard
        // by its No-Intro checksum, a copier header taken off.
        let mut text = String::new();
        flate2::read::ZlibDecoder::new(pack(Platform::Pce)).read_to_string(&mut text).unwrap();
        let crc = text.lines().find_map(|l| l.strip_prefix("R "))
            .and_then(|l| l.split(' ').next()).map(|c| u32::from_str_radix(c, 16).unwrap()).unwrap();
        let sources = lookup(Platform::Pce, &[crc], "No Such Name");
        assert!(!sources.is_empty() && sources.iter().all(|s| !s.cheats.is_empty()));
        let rom = vec![7u8; 8192 * 2 + 512];
        assert_eq!(rom_checksums(Platform::Pce, &rom).len(), 2);
        assert_eq!(rom_checksums(Platform::Pce, &rom[512..]).len(), 1);
    }

    #[test]
    fn found_by_name_with_its_devices() {
        let sources = lookup(Platform::Snes, &[], "Super Mario World (USA)");
        let labels: Vec<&str> = sources.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels.first(), Some(&"Codes"));
        assert!(labels.contains(&"Game Genie"), "{labels:?}");
        assert!(sources.iter().all(|s| !s.cheats.is_empty()));
    }

    #[test]
    fn found_by_bare_title() {
        assert!(!lookup(Platform::Snes, &[], "super mario world").is_empty());
        assert!(lookup(Platform::Snes, &[], "No Such Game At All (USA)").is_empty());
    }

    #[test]
    fn device_tags_come_off() {
        assert_eq!(strip_devices("Tetris (World) (Game Genie)"), "Tetris (World)");
        assert_eq!(strip_devices("A (USA, Europe) (Action Replay) (diff)"), "A (USA, Europe)");
        assert_eq!(title("Addams Family, The (USA) (Game Genie)"), "addams family the");
    }

    #[test]
    fn headers_give_a_second_checksum() {
        let mut nes = b"NES\x1a".to_vec();
        nes.resize(16 + 1024, 0);
        assert_eq!(rom_checksums(Platform::Nes, &nes).len(), 2);
        assert_eq!(rom_checksums(Platform::Gba, &[1, 2, 3]).len(), 1);
    }

    #[test]
    fn saved_cheats_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = saved_path(dir.path(), Platform::Gba, "Game (USA)");
        let cheats = vec![
            Cheat { desc: "Master Code".into(), code: "D8BAE4D9+4864DCE5".into() },
            Cheat { desc: "Say \"hi\"".into(), code: "320375D4+0000".into() },
        ];
        write_saved(&path, &cheats).unwrap();
        let back = read_saved(&path);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0], cheats[0]);
        assert_eq!(back[1].desc, "Say 'hi'");
        write_saved(&path, &[]).unwrap();
        assert!(!path.exists());
        assert!(read_saved(&path).is_empty());
    }
}
