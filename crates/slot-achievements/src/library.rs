//! Background library preparation. A fingerprint avoids re-reading unchanged ROMs at boot.
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::storage;

const PSX_HASH_VERSION: u8 = 2;

#[derive(Serialize, Deserialize)]
struct Entry {
    size: u64,
    modified_ns: u128,
    hash: String,
    #[serde(default)]
    checked_at: u64,
    #[serde(default)]
    badge_version: u8,
    #[serde(default)]
    hash_version: u8,
}

type Index = BTreeMap<PathBuf, Entry>;

fn required_hash_version(path: &Path) -> u8 {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "chd" | "pbp" | "cue" | "iso" | "m3u" | "") {
        PSX_HASH_VERSION
    } else {
        0
    }
}

fn fingerprint(path: &Path) -> Result<(u64, u128), String> {
    let metadata = path.metadata().map_err(|_| "Cannot read ROM metadata")?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Ok((metadata.len(), modified))
}

pub(crate) fn hash(dir: &Path, path: &Path) -> Result<String, String> {
    let (size, modified_ns) = fingerprint(path)?;
    let want_version = required_hash_version(path);
    let index_path = dir.join("library.json");
    let mut index: Index = storage::read(&index_path).unwrap_or_default();
    if let Some(entry) = index.get(path).filter(|e| {
        e.size == size
            && e.modified_ns == modified_ns
            && modified_ns != 0
            && e.hash_version >= want_version
    }) {
        return Ok(entry.hash.clone());
    }
    let hash = content_hash(path)?;
    // Fingerprinting is a convenience cache; a failure here must not stop identification.
    index.insert(
        path.into(),
        Entry {
            size,
            modified_ns,
            hash: hash.clone(),
            checked_at: 0,
            badge_version: 0,
            hash_version: want_version,
        },
    );
    let _ = storage::write(&index_path, &index);
    Ok(hash)
}

pub(crate) fn pending(root: &Path, dir: &Path, now: u64) -> VecDeque<PathBuf> {
    let index: Index = storage::read(&dir.join("library.json")).unwrap_or_default();
    let mut paths: Vec<_> = std::fs::read_dir(root.join("Games/GBA"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gba"))
                && !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .filter(|path| {
            let Some(entry) = index.get(path) else {
                return true;
            };
            // Refresh definitions and server unlocks weekly, and reconsider unknown ROMs.
            fingerprint(path).ok() != Some((entry.size, entry.modified_ns))
                || entry.checked_at == 0
                || entry.badge_version < 2
                || now.saturating_sub(entry.checked_at) >= 7 * 86400
                || !dir.join(format!("{}.json", entry.hash)).exists()
        })
        .collect();
    paths.sort();
    paths.into()
}

pub(crate) fn checked(dir: &Path, path: &Path, now: u64) {
    let index_path = dir.join("library.json");
    let mut index: Index = storage::read(&index_path).unwrap_or_default();
    if let Some(entry) = index.get_mut(path) {
        entry.checked_at = now;
        entry.badge_version = 2;
    }
    let _ = storage::write(&index_path, &index);
}

fn neo_hash(path: &Path, size: u64) -> Result<String, String> {
    const HEADER: u64 = 4096;
    let mut file = std::fs::File::open(path).map_err(|_| "Cannot open ROM")?;
    let mut magic = [0u8; 4];
    if size <= HEADER || file.read_exact(&mut magic).is_err() || &magic != b"NEO\x01" {
        return Err("Not a valid .neo file".into());
    }
    file.seek(SeekFrom::Start(HEADER)).map_err(|_| "Cannot read ROM")?;
    let mut left = (size - HEADER).min(64 * 1024 * 1024);
    let mut buffer = vec![0u8; 64 * 1024];
    let mut md5 = md5::Context::new();
    while left > 0 {
        let want = left.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..want]).map_err(|_| "Cannot read ROM")?;
        md5.consume(&buffer[..want]);
        left -= want as u64;
    }
    Ok(format!("{:x}", md5.compute()))
}

pub(crate) fn content_hash(path: &Path) -> Result<String, String> {
    let size = path
        .metadata()
        .map_err(|_| "Cannot read ROM metadata")?
        .len();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    // PlayStation 1 disc images exceed the 64 MiB cartridge limit and hash
    // their boot executable via ISO9660 (rcheevos rc_hash_psx).
    if matches!(ext.as_str(), "chd" | "pbp" | "cue" | "iso" | "m3u") {
        return crate::psx_hash::hash_psx(path);
    }
    // A Geolith .neo: its ROM data after the 4 KiB header (rcheevos 12.4
    // rc_hash_neogeo_cart), the first 64 MiB of it for the biggest sets.
    if ext == "neo" {
        return neo_hash(path, size);
    }
    if size == 0 || size > 64 * 1024 * 1024 {
        return Err("Unsupported GBA ROM size".into());
    }
    // An arcade set (a Neo Geo game on FinalBurn Neo) is known by its
    // name: mslug for mslug.zip (rcheevos rc_hash, Arcade).
    if ext == "zip" {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem.is_empty() { return Err("Unnamed arcade set".into()); }
        return Ok(format!("{:x}", md5::compute(stem.as_bytes())));
    }
    let mut file = std::fs::File::open(path).map_err(|_| "Cannot open ROM")?;
    let mut buffer = [0; 64 * 1024];
    let mut md5 = md5::Context::new();
    // RetroAchievements hashes NES carts without their iNES/FDS header and
    // SNES carts without a 512-byte copier header (rcheevos rc_hash).
    let skip = match ext.as_str() {
        "nes" | "fc" | "unf" | "unif" => {
            let mut head = [0u8; 4];
            let read = file.read(&mut head).map_err(|_| "Cannot read ROM")?;
            file.seek(SeekFrom::Start(0)).map_err(|_| "Cannot read ROM")?;
            if read == 4 && (&head == b"NES\x1a" || &head == b"FDS\x1a") { 16 } else { 0 }
        }
        "sfc" | "smc" if size % 0x2000 == 512 => 512,
        // A HuCard with a copier's 512-byte header (rc_hash: size % 1024).
        "pce" | "sgx" if size % 1024 == 512 => 512,
        // A .lnx Lynx cart carries a 64-byte "LYNX" header RetroAchievements
        // leaves out (rc_hash), as No-Intro does.
        "lnx" | "lyx" => {
            let mut head = [0u8; 5];
            let read = file.read(&mut head).map_err(|_| "Cannot read ROM")?;
            file.seek(SeekFrom::Start(0)).map_err(|_| "Cannot read ROM")?;
            if read == 5 && &head == b"LYNX\0" { 64 } else { 0 }
        }
        _ => 0,
    };
    file.seek(SeekFrom::Start(skip)).map_err(|_| "Cannot read ROM")?;
    loop {
        let n = file.read(&mut buffer).map_err(|_| "Cannot read ROM")?;
        if n == 0 {
            break;
        }
        md5.consume(&buffer[..n]);
    }
    Ok(format!("{:x}", md5.compute()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psx_hash::tests::{build_psx_exe, build_synthetic_iso, expected_psx_md5};

    #[test]
    fn cached_psx_entries_without_hash_version_2_rehash_automatically() {
        let dir = tempfile::tempdir().unwrap();
        let exe = build_psx_exe(&vec![0x5Au8; 2048]);
        let cnf = b"BOOT=cdrom:\\Slus_005.98;1\r\n";
        let iso = build_synthetic_iso(Some(cnf), None, "SLUS_005.98", &exe);
        let iso_path = dir.path().join("gex.iso");
        std::fs::write(&iso_path, &iso).unwrap();
        let (iso_size, iso_modified) = fingerprint(&iso_path).unwrap();

        let gba_path = dir.path().join("game.gba");
        std::fs::write(&gba_path, vec![0xAAu8; 512]).unwrap();
        let (gba_size, gba_modified) = fingerprint(&gba_path).unwrap();

        // Seed a legacy library.json with no hash_version field (deserializes as 0).
        let stale_psx_hash = expected_psx_md5("SLUS_005.98", &exe);
        let cached_gba_hash = "11111111111111111111111111111111";
        let legacy_json = serde_json::json!({
            iso_path.to_string_lossy().to_string(): {
                "size": iso_size,
                "modified_ns": iso_modified,
                "hash": stale_psx_hash,
                "checked_at": 100,
                "badge_version": 2
            },
            gba_path.to_string_lossy().to_string(): {
                "size": gba_size,
                "modified_ns": gba_modified,
                "hash": cached_gba_hash,
                "checked_at": 100,
                "badge_version": 2
            }
        });
        std::fs::write(
            dir.path().join("library.json"),
            serde_json::to_vec(&legacy_json).unwrap(),
        )
        .unwrap();

        // PSX entry with hash_version < 2 must rehash to the verbatim mixed-case digest.
        let expected_verbatim = expected_psx_md5("Slus_005.98", &exe);
        let computed = hash(dir.path(), &iso_path).unwrap();
        assert_eq!(computed, expected_verbatim);
        assert_ne!(computed, stale_psx_hash);

        let updated: Index = storage::read(&dir.path().join("library.json")).unwrap();
        assert_eq!(updated[&iso_path].hash_version, PSX_HASH_VERSION);
        assert_eq!(updated[&iso_path].hash, expected_verbatim);

        // Non-PSX entry with hash_version == 0 still reuses its cached hash.
        assert_eq!(hash(dir.path(), &gba_path).unwrap(), cached_gba_hash);

        // Once hash_version == 2 is recorded, PSX entries reuse the cache.
        let mut with_sentinel = updated;
        let sentinel = "22222222222222222222222222222222";
        with_sentinel.get_mut(&iso_path).unwrap().hash = sentinel.into();
        storage::write(&dir.path().join("library.json"), &with_sentinel).unwrap();
        assert_eq!(hash(dir.path(), &iso_path).unwrap(), sentinel);
    }
}
