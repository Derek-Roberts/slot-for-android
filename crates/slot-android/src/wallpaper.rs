use std::path::{Path, PathBuf};

/// Upstream Slot v1.13 Shelf wallpaper names, in this port's shelf order:
/// the platform shelves (Platform::ALL), then Recents, Favorites and
/// GBA Video (upstream's GBAV).
pub const SHELF_KEYS: [&str; slot_store::Platform::ALL.len() + 3] = [
    "GBA", "GB", "GBC", "NES", "SNES", "MD", "SMS", "GG", "NGP", "WS", "LYNX", "POKEMINI", "PICO8",
    "NEOGEO", "PCE", "PSX", "ANDROID",
    "Recents", "Favorites", "GBAV",
];

/// Shelf wallpapers are picked by shelf, never offered as a single wallpaper
/// nor dealt by Random.
fn is_shelf_file(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, _)| SHELF_KEYS.iter().any(|k| stem.eq_ignore_ascii_case(k)))
}

/// The file in Wallpapers/ that the Shelf wallpaper shows on shelf `index`,
/// matched case-insensitively like upstream (GBA.png, gba.PNG...).
pub fn for_shelf(root: &Path, index: usize) -> Option<String> {
    let key = SHELF_KEYS.get(index)?;
    pngs(&root.join("Wallpapers")).into_iter().find(|file| {
        file.rsplit_once('.').is_some_and(|(stem, _)| stem.eq_ignore_ascii_case(key))
    })
}

/// Where a collection's imported wallpaper goes: Wallpapers/<its name>.png,
/// letters, digits, spaces and hyphens kept, one of the pictures every
/// shelf may pick then; never a system's own file name (3.5.0-rc3).
pub fn collection_file(name: &str) -> String {
    let kept: String = name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-').take(32).collect();
    let words: Vec<&str> = kept.split_whitespace().collect();
    let joined = words.join(" ");
    let stem = joined.trim_start_matches('-').trim();
    let stem = if stem.is_empty() { "Collection".to_owned() } else { stem.to_owned() };
    if SHELF_KEYS.iter().any(|k| k.eq_ignore_ascii_case(&stem)) || stem.eq_ignore_ascii_case("user") {
        format!("{stem} Collection.png")
    } else {
        format!("{stem}.png")
    }
}

/// Where an imported wallpaper goes while Shelf is picked: <shelf>.png.
pub fn shelf_target(index: usize) -> Option<String> {
    SHELF_KEYS.get(index).map(|key| format!("{key}.png"))
}

pub fn list(root: &Path) -> Vec<String> {
    let mut files = pngs(&root.join("Wallpapers"));
    files.retain(|name| !is_shelf_file(name));
    files.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    files
}

pub fn pick(root: &Path, seed: u64) -> Option<PathBuf> {
    let dir = root.join("Wallpapers");
    let mut files = pngs(&dir);
    files.retain(|name| !is_shelf_file(name));
    if files.is_empty() {
        return None;
    }
    files.sort();
    let mut rng = Rng(seed);
    let path = root.join("Config").join("wallpaper.deck");
    let (mut shown, mut queued) = read_deck(&path);
    shown.retain(|n| files.contains(n));
    queued.retain(|n| files.contains(n));
    for n in &files {
        if !shown.contains(n) && !queued.contains(n) {
            let at = rng.below(queued.len() + 1);
            queued.insert(at, n.clone());
        }
    }
    if queued.is_empty() {
        let last = shown.pop();
        queued = files;
        for i in (1..queued.len()).rev() {
            queued.swap(i, rng.below(i + 1));
        }
        if queued.len() > 1 && last.as_ref() == queued.first() {
            let end = queued.len() - 1;
            queued.swap(0, end);
        }
        shown.clear();
    }
    let next = queued.remove(0);
    shown.push(next.clone());
    if let Err(e) = slot_store::atomic_write(&path, write_deck(&shown, &queued).as_bytes()) {
        crate::log_warn(&format!("wallpaper.deck: {e}"));
    }
    Some(dir.join(next))
}

fn pngs(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !slot_store::is_hidden(p))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .filter_map(|p| Some(p.file_name()?.to_str()?.to_owned()))
        .collect()
}

fn read_deck(path: &Path) -> (Vec<String>, Vec<String>) {
    let Some(text) = std::fs::read(path)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
    else {
        return (Vec::new(), Vec::new());
    };
    let mut lines = text.lines();
    let Some(shown) = lines.next().and_then(|l| l.parse::<usize>().ok()) else {
        return (Vec::new(), Vec::new());
    };
    let mut order: Vec<String> = lines.map(str::to_owned).collect();
    let queued = order.split_off(shown.min(order.len()));
    (order, queued)
}

fn write_deck(shown: &[String], queued: &[String]) -> String {
    let mut text = format!("{}\n", shown.len());
    for n in shown.iter().chain(queued) {
        text.push_str(n);
        text.push('\n');
    }
    text
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z % n as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_collections_picture_takes_its_name() {
        use super::collection_file;
        assert_eq!(collection_file("Pokémon Gold"), "Pokmon Gold.png");
        assert_eq!(collection_file("RPG / JRPG"), "RPG JRPG.png");
        assert_eq!(collection_file("GBA"), "GBA Collection.png");
        assert_eq!(collection_file("user"), "user Collection.png");
        assert_eq!(collection_file("★★"), "Collection.png");
        assert_eq!(collection_file("- Best"), "Best.png");
    }

    use super::*;

    #[test]
    fn shelf_wallpapers_follow_upstream_names_and_stay_out_of_the_list() {
        let root = std::env::temp_dir().join(format!(
            "slot-shelf-wallpaper-test-{}", std::process::id()));
        let dir = root.join("Wallpapers");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["gba.PNG", "GBC.png", "NES.png", "SNES.png", "MD.png", "Favorites.png", "user.png"] {
            std::fs::write(dir.join(name), b"png").unwrap();
        }
        assert_eq!(for_shelf(&root, 0).as_deref(), Some("gba.PNG"));
        assert_eq!(for_shelf(&root, 1), None);
        assert_eq!(for_shelf(&root, 2).as_deref(), Some("GBC.png"));
        assert_eq!(for_shelf(&root, 3).as_deref(), Some("NES.png"));
        assert_eq!(for_shelf(&root, 4).as_deref(), Some("SNES.png"));
        assert_eq!(for_shelf(&root, 5).as_deref(), Some("MD.png"));
        assert_eq!(for_shelf(&root, 6), None, "Master System");
        assert_eq!(for_shelf(&root, 7), None, "Game Gear");
        assert_eq!(for_shelf(&root, 8), None, "Neo Geo Pocket");
        assert_eq!(for_shelf(&root, 9), None, "WonderSwan");
        assert_eq!(for_shelf(&root, 10), None, "Lynx");
        assert_eq!(for_shelf(&root, 11), None, "Pokemon mini");
        assert_eq!(for_shelf(&root, 12), None, "PICO-8");
        assert_eq!(for_shelf(&root, 13), None, "Neo Geo");
        assert_eq!(for_shelf(&root, 14), None, "PC Engine");
        assert_eq!(for_shelf(&root, 15), None, "PlayStation");
        assert_eq!(for_shelf(&root, 16), None, "Android");
        assert_eq!(for_shelf(&root, 17), None, "Recents");
        assert_eq!(for_shelf(&root, 18).as_deref(), Some("Favorites.png"));
        assert_eq!(for_shelf(&root, 19), None);
        assert_eq!(list(&root), vec!["user.png".to_string()]);
        assert_eq!(shelf_target(1).as_deref(), Some("GB.png"));
        assert_eq!(shelf_target(3).as_deref(), Some("NES.png"));
        assert_eq!(shelf_target(6).as_deref(), Some("SMS.png"));
        assert_eq!(shelf_target(8).as_deref(), Some("NGP.png"));
        assert_eq!(shelf_target(9).as_deref(), Some("WS.png"));
        assert_eq!(shelf_target(10).as_deref(), Some("LYNX.png"));
        assert_eq!(shelf_target(11).as_deref(), Some("POKEMINI.png"));
        assert_eq!(shelf_target(12).as_deref(), Some("PICO8.png"));
        assert_eq!(shelf_target(13).as_deref(), Some("NEOGEO.png"));
        assert_eq!(shelf_target(14).as_deref(), Some("PCE.png"));
        assert_eq!(shelf_target(15).as_deref(), Some("PSX.png"));
        assert_eq!(shelf_target(16).as_deref(), Some("ANDROID.png"));
        assert_eq!(shelf_target(17).as_deref(), Some("Recents.png"));
        assert_eq!(shelf_target(18).as_deref(), Some("Favorites.png"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
