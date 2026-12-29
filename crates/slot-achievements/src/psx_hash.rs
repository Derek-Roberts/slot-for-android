//! RetroAchievements PlayStation 1 disc hashing (`rc_hash_psx`).
//!
//! Matches `rcheevos`'s `rc_hash_psx`: reads the ISO9660 Primary Volume
//! Descriptor on Track 1, parses `SYSTEM.CNF` for `BOOT = cdrom:\...`
//! (falling back to `PSX.EXE`), checks the `PS-X EX` header (`t_size` at
//! offset `0x1C`, falling back to the ISO file size), and hashes
//! `MD5(verbatim_exe_path + exe_bytes[0..size])`.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::psx_decompress::{decompress_lzma1, inflate_raw, inflate_zlib};

const SECTOR_USER_BYTES: usize = 2048;
const CD_RAW_SECTOR_BYTES: usize = 2352;
const CD_FRAME_BYTES: usize = 2448;
const MAX_PSX_EXE_BYTES: u64 = 64 * 1024 * 1024;
const CD_SYNC: [u8; 12] = [
    0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
];

pub(crate) fn hash_psx(path: &Path) -> Result<String, String> {
    hash_psx_depth(path, 0)
}

fn hash_psx_depth(path: &Path, depth: usize) -> Result<String, String> {
    if depth > 4 {
        return Err("Too many nested .m3u playlists".into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "m3u" => {
            let disc = resolve_m3u_first_disc(path)?;
            hash_psx_depth(&disc, depth + 1)
        }
        "iso" => {
            let file = File::open(path).map_err(|_| "Cannot open .iso image")?;
            let mut reader = RawTrackReader::open_iso_file(file)?;
            hash_cd_reader(&mut reader)
        }
        "cue" => {
            let mut reader = RawTrackReader::open_cue(path)?;
            hash_cd_reader(&mut reader)
        }
        "pbp" => {
            let mut reader = PbpReader::open(path)?;
            hash_cd_reader(&mut reader)
        }
        "chd" => {
            let mut reader = ChdReader::open(path)?;
            hash_cd_reader(&mut reader)
        }
        // Seekable Android SAF file descriptors (/proc/self/fd/<fd>) carry no
        // filename extension: sniff CHD / PBP magic bytes, else try ISO9660.
        // Reuses the single open File handle without extra FUSE/SAF opens.
        "" => {
            let mut magic = [0u8; 8];
            let mut f = File::open(path).map_err(|_| "Cannot open PlayStation disc")?;
            let n = f
                .read(&mut magic)
                .map_err(|_| "Cannot read PlayStation disc")?;
            f.seek(SeekFrom::Start(0))
                .map_err(|_| "Cannot rewind PlayStation disc")?;
            if n >= 8 && &magic[0..8] == b"MComprHD" {
                let mut reader = ChdReader::from_file(f)?;
                hash_cd_reader(&mut reader)
            } else if n >= 4 && &magic[0..4] == b"\0PBP" {
                let mut reader = PbpReader::from_file(f)?;
                hash_cd_reader(&mut reader)
            } else {
                let mut reader = RawTrackReader::open_iso_file(f)?;
                hash_cd_reader(&mut reader)
            }
        }
        _ => Err(format!("Unsupported PlayStation disc format: .{ext}")),
    }
}

trait SectorReader {
    fn read_sector(&mut self, lba: u32, out: &mut [u8; SECTOR_USER_BYTES]) -> Result<bool, String>;
}

// ---------------------------------------------------------------------------
// .m3u playlist resolution
// ---------------------------------------------------------------------------

fn resolve_m3u_first_disc(path: &Path) -> Result<PathBuf, String> {
    let raw = std::fs::read(path).map_err(|_| "Cannot read .m3u playlist")?;
    let text = String::from_utf8_lossy(&raw);
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    for (idx, line) in text.lines().enumerate() {
        let line = if idx == 0 {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        return Ok(resolve_relative_path(base_dir, trimmed));
    }
    Err("Empty .m3u playlist".into())
}

fn resolve_relative_path(base_dir: &Path, entry: &str) -> PathBuf {
    let direct = Path::new(entry);
    if direct.is_absolute() {
        return direct.to_path_buf();
    }
    let joined = base_dir.join(entry);
    if joined.exists() || !entry.contains('\\') {
        return joined;
    }
    base_dir.join(entry.replace('\\', "/"))
}

// ---------------------------------------------------------------------------
// ISO9660 traversal & PS-X EXE hashing
// ---------------------------------------------------------------------------

fn hash_cd_reader(reader: &mut dyn SectorReader) -> Result<String, String> {
    let (root_lba, root_size) = read_iso_root(reader)?;
    let (exe_name, exe_entry) = match find_iso_file(reader, root_lba, root_size, "SYSTEM.CNF")? {
        Some((cnf_lba, cnf_size)) => {
            let cnf_bytes = read_iso_file_bytes(reader, cnf_lba, cnf_size.min(16 * 1024))?;
            if let Some(boot_path) = parse_system_cnf(&cnf_bytes) {
                if let Some(found) = find_iso_file(reader, root_lba, root_size, &boot_path)? {
                    (boot_path, Some(found))
                } else {
                    (
                        "PSX.EXE".to_string(),
                        find_iso_file(reader, root_lba, root_size, "PSX.EXE")?,
                    )
                }
            } else {
                (
                    "PSX.EXE".to_string(),
                    find_iso_file(reader, root_lba, root_size, "PSX.EXE")?,
                )
            }
        }
        None => (
            "PSX.EXE".to_string(),
            find_iso_file(reader, root_lba, root_size, "PSX.EXE")?,
        ),
    };
    let (exe_lba, exe_file_size) =
        exe_entry.ok_or_else(|| format!("PlayStation boot executable not found: {exe_name}"))?;

    let mut sector = [0u8; SECTOR_USER_BYTES];
    if !reader.read_sector(exe_lba, &mut sector)? {
        return Err("Cannot read PlayStation boot executable header".into());
    }
    let total_size = if &sector[0..7] == b"PS-X EX" {
        let t_size =
            u32::from_le_bytes([sector[0x1C], sector[0x1D], sector[0x1E], sector[0x1F]]) as u64;
        0x800u64.saturating_add(t_size)
    } else {
        exe_file_size as u64
    }
    .min(MAX_PSX_EXE_BYTES);

    // Match rcheevos hash_disc.c: hash the verbatim relative path from
    // SYSTEM.CNF (preserving original case and subdirectory prefix) followed
    // by the executable bytes.
    let mut md5 = md5::Context::new();
    md5.consume(exe_name.as_bytes());

    let first_chunk = (total_size as usize).min(SECTOR_USER_BYTES);
    md5.consume(&sector[..first_chunk]);

    let mut remaining = total_size - first_chunk as u64;
    let mut lba = exe_lba
        .checked_add(1)
        .ok_or("PlayStation executable LBA overflow")?;
    while remaining > 0 {
        if !reader.read_sector(lba, &mut sector)? {
            break;
        }
        let take = (remaining as usize).min(SECTOR_USER_BYTES);
        md5.consume(&sector[..take]);
        remaining -= take as u64;
        lba = lba
            .checked_add(1)
            .ok_or("PlayStation executable LBA overflow")?;
    }
    Ok(format!("{:x}", md5.compute()))
}

fn read_iso_root(reader: &mut dyn SectorReader) -> Result<(u32, u32), String> {
    let mut sector = [0u8; SECTOR_USER_BYTES];
    for lba in 16u32..32 {
        if !reader.read_sector(lba, &mut sector)? {
            break;
        }
        if &sector[1..6] != b"CD001" {
            continue;
        }
        if sector[0] == 0x01 {
            let root = &sector[156..190];
            let lba = u32::from_le_bytes([root[2], root[3], root[4], root[5]]);
            let size = u32::from_le_bytes([root[10], root[11], root[12], root[13]]);
            return Ok((lba, size));
        }
        if sector[0] == 0xFF {
            break;
        }
    }
    Err("ISO9660 Primary Volume Descriptor not found".into())
}

fn read_iso_file_bytes(
    reader: &mut dyn SectorReader,
    start_lba: u32,
    size: u32,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(size as usize);
    let mut remaining = size as usize;
    let mut lba = start_lba;
    let mut sector = [0u8; SECTOR_USER_BYTES];
    while remaining > 0 {
        if !reader.read_sector(lba, &mut sector)? {
            break;
        }
        let take = remaining.min(SECTOR_USER_BYTES);
        out.extend_from_slice(&sector[..take]);
        remaining -= take;
        lba = lba.checked_add(1).ok_or("ISO9660 LBA overflow")?;
    }
    Ok(out)
}

fn find_iso_file(
    reader: &mut dyn SectorReader,
    root_lba: u32,
    root_size: u32,
    path: &str,
) -> Result<Option<(u32, u32)>, String> {
    let components: Vec<&str> = path
        .split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .collect();
    if components.is_empty() {
        return Ok(None);
    }
    let mut cur_lba = root_lba;
    let mut cur_size = root_size;
    for (idx, target) in components.iter().enumerate() {
        let expect_dir = idx + 1 < components.len();
        let Some((next_lba, next_size)) =
            find_in_iso_dir(reader, cur_lba, cur_size, target, expect_dir)?
        else {
            return Ok(None);
        };
        cur_lba = next_lba;
        cur_size = next_size;
    }
    Ok(Some((cur_lba, cur_size)))
}

fn find_in_iso_dir(
    reader: &mut dyn SectorReader,
    dir_lba: u32,
    dir_size: u32,
    target: &str,
    expect_dir: bool,
) -> Result<Option<(u32, u32)>, String> {
    let sectors = (dir_size as usize).div_ceil(SECTOR_USER_BYTES);
    let mut sector = [0u8; SECTOR_USER_BYTES];
    for s in 0..sectors {
        let lba = dir_lba
            .checked_add(s as u32)
            .ok_or("ISO9660 directory LBA overflow")?;
        if !reader.read_sector(lba, &mut sector)? {
            break;
        }
        let mut pos = 0usize;
        while pos < SECTOR_USER_BYTES {
            let rec_len = sector[pos] as usize;
            if rec_len == 0 {
                break;
            }
            if rec_len < 34 || pos + rec_len > SECTOR_USER_BYTES {
                break;
            }
            let name_len = sector[pos + 32] as usize;
            if 33 + name_len <= rec_len {
                let raw_name = &sector[pos + 33..pos + 33 + name_len];
                if raw_name != [0] && raw_name != [1] {
                    let is_dir = (sector[pos + 25] & 0x02) != 0;
                    if is_dir == expect_dir && iso_name_matches(raw_name, target) {
                        let extent_lba = u32::from_le_bytes([
                            sector[pos + 2],
                            sector[pos + 3],
                            sector[pos + 4],
                            sector[pos + 5],
                        ]);
                        let data_len = u32::from_le_bytes([
                            sector[pos + 10],
                            sector[pos + 11],
                            sector[pos + 12],
                            sector[pos + 13],
                        ]);
                        return Ok(Some((extent_lba, data_len)));
                    }
                }
            }
            pos += rec_len;
        }
    }
    Ok(None)
}

fn iso_name_matches(raw_entry: &[u8], target: &str) -> bool {
    let Ok(entry) = std::str::from_utf8(raw_entry) else {
        return false;
    };
    let entry = entry.split(';').next().unwrap_or(entry);
    if entry.eq_ignore_ascii_case(target) {
        return true;
    }
    if !target.contains('.') {
        if let Some(stripped) = entry.strip_suffix('.') {
            return stripped.eq_ignore_ascii_case(target);
        }
    }
    false
}

fn parse_system_cnf(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    for line in text.split(['\n', '\r']) {
        let trimmed = line.trim_start();
        if trimmed.len() < 4 || !trimmed[..4].eq_ignore_ascii_case("BOOT") {
            continue;
        }
        let after_boot = &trimmed[4..];
        let Some(first) = after_boot.bytes().next() else {
            continue;
        };
        // Reject PS2's BOOT2 line.
        if first != b'=' && !first.is_ascii_whitespace() {
            continue;
        }
        let after_ws = after_boot.trim_start();
        let Some(rhs) = after_ws.strip_prefix('=') else {
            continue;
        };
        let mut value = rhs.trim_start();
        if value.len() >= 6 && value[..6].eq_ignore_ascii_case("cdrom:") {
            value = &value[6..];
        }
        value = value.trim_start_matches(['\\', '/']);
        if let Some(stop) = value.find(|c: char| c == ';' || c.is_ascii_whitespace() || c == '\0') {
            value = &value[..stop];
        }
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// .iso and raw sector image reader
// ---------------------------------------------------------------------------

struct RawTrackReader {
    file: BufReader<File>,
    pos: Option<u64>,
    base_sector: u64,
    sector_size: u64,
    data_offset: u64,
}

impl RawTrackReader {
    fn new(file: File, base_sector: u64, sector_size: u64, data_offset: u64) -> Self {
        Self {
            file: BufReader::with_capacity(64 * 1024, file),
            pos: None,
            base_sector,
            sector_size,
            data_offset,
        }
    }

    fn open_iso_file(mut file: File) -> Result<Self, String> {
        // Standard .iso uses 2048-byte user sectors; fall back to common raw
        // CD sector strides if a raw image was renamed to .iso.
        for &(sector_size, data_offset) in &[(2048u64, 0u64), (2352, 24), (2352, 16), (2336, 8)] {
            let pvd_offset = 16 * sector_size + data_offset;
            if file.seek(SeekFrom::Start(pvd_offset)).is_ok() {
                let mut sig = [0u8; 6];
                if file.read_exact(&mut sig).is_ok() && sig[0] == 1 && &sig[1..6] == b"CD001" {
                    return Ok(Self::new(file, 0, sector_size, data_offset));
                }
            }
        }
        Ok(Self::new(file, 0, 2048, 0))
    }

    fn open_cue(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|_| "Cannot read .cue sheet")?;
        let text_owned = String::from_utf8_lossy(&raw);
        let text = text_owned.strip_prefix('\u{feff}').unwrap_or(&text_owned);
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

        let mut current_file: Option<PathBuf> = None;
        let mut selected: Option<(PathBuf, u64, u64, u64)> = None;
        let mut in_selected_track = false;

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(rest) = cue_keyword(trimmed, "FILE") {
                if in_selected_track {
                    break;
                }
                if let Some(name) = parse_cue_file_name(rest) {
                    current_file = Some(resolve_relative_path(base_dir, &name));
                }
            } else if let Some(rest) = cue_keyword(trimmed, "TRACK") {
                if in_selected_track {
                    break;
                }
                let mut parts = rest.split_whitespace();
                let _num = parts.next();
                let Some(mode) = parts.next() else {
                    continue;
                };
                if let Some((sector_size, data_offset)) = parse_cue_track_mode(mode) {
                    if let Some(file_path) = current_file.clone() {
                        selected = Some((file_path, sector_size, data_offset, 0));
                        in_selected_track = true;
                    }
                }
            } else if in_selected_track {
                if let Some(rest) = cue_keyword(trimmed, "INDEX") {
                    let mut parts = rest.split_whitespace();
                    let Some(idx_num) = parts.next() else {
                        continue;
                    };
                    let Some(msf) = parts.next() else {
                        continue;
                    };
                    if idx_num == "01" || idx_num == "1" {
                        if let (Some(sel), Some(sectors)) = (selected.as_mut(), parse_msf(msf)) {
                            sel.3 = sectors;
                        }
                    }
                }
            }
        }

        let (bin_path, sector_size, data_offset, base_sector) =
            selected.ok_or("No data track found in .cue sheet")?;
        let file =
            File::open(&bin_path).map_err(|_| "Cannot open track image referenced by .cue")?;
        Ok(Self::new(file, base_sector, sector_size, data_offset))
    }
}

impl SectorReader for RawTrackReader {
    fn read_sector(&mut self, lba: u32, out: &mut [u8; SECTOR_USER_BYTES]) -> Result<bool, String> {
        let offset = (self.base_sector + lba as u64)
            .checked_mul(self.sector_size)
            .and_then(|v| v.checked_add(self.data_offset))
            .ok_or("Sector offset overflow")?;
        if self.pos != Some(offset) {
            self.file
                .seek(SeekFrom::Start(offset))
                .map_err(|_| "Cannot seek disc image")?;
            self.pos = Some(offset);
        }
        let ok = read_exact_or_eof(&mut self.file, out)?;
        if ok {
            self.pos = Some(offset + SECTOR_USER_BYTES as u64);
        } else {
            self.pos = None;
        }
        Ok(ok)
    }
}

// ---------------------------------------------------------------------------
// .cue helper parsing
// ---------------------------------------------------------------------------

fn cue_keyword<'a>(line: &'a str, kw: &str) -> Option<&'a str> {
    let bytes = line.as_bytes();
    if bytes.len() <= kw.len() || !bytes[..kw.len()].eq_ignore_ascii_case(kw.as_bytes()) {
        return None;
    }
    let rest = &line[kw.len()..];
    rest.chars()
        .next()
        .filter(char::is_ascii_whitespace)
        .map(|_| rest.trim_start())
}

fn parse_cue_file_name(rest: &str) -> Option<String> {
    if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        Some(after_quote[..end].to_string())
    } else {
        rest.split_whitespace().next().map(str::to_string)
    }
}

fn parse_cue_track_mode(mode: &str) -> Option<(u64, u64)> {
    match mode.to_ascii_uppercase().as_str() {
        "MODE2/2352" => Some((2352, 24)),
        "MODE1/2352" => Some((2352, 16)),
        "MODE2/2336" => Some((2336, 8)),
        "MODE1/2048" | "MODE2/2048" => Some((2048, 0)),
        "MODE2/2324" => Some((2324, 0)),
        _ => None,
    }
}

fn parse_msf(msf: &str) -> Option<u64> {
    let mut parts = msf.split(':');
    let m: u64 = parts.next()?.parse().ok()?;
    let s: u64 = parts.next()?.parse().ok()?;
    let f: u64 = parts.next()?.parse().ok()?;
    Some((m * 60 + s) * 75 + f)
}

// ---------------------------------------------------------------------------
// .pbp (PSX2PSP single-disc and multi-disc EBOOT) reader
// ---------------------------------------------------------------------------

const PBP_SECTORS_PER_BLOCK: u32 = 16;
const PBP_BLOCK_BYTES: usize = (PBP_SECTORS_PER_BLOCK as usize) * CD_RAW_SECTOR_BYTES; // 0x9300

const PBP_INDEX_ENTRIES_MAX: u32 = (0x100000 - 0x4000) / 32;

struct PbpReader {
    file: File,
    disc_offset: u64,
    raw_buf: Vec<u8>,
    cached_block: Option<(u32, Vec<u8>)>,
}

impl PbpReader {
    fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|_| "Cannot open .pbp image")?;
        Self::from_file(file)
    }

    fn from_file(mut file: File) -> Result<Self, String> {
        let mut hdr = [0u8; 40];
        file.read_exact(&mut hdr)
            .map_err(|_| "Truncated .pbp header")?;
        if &hdr[0..4] != b"\0PBP" {
            return Err("Not a valid .pbp file".into());
        }
        let psar_offset = u32::from_le_bytes([hdr[0x24], hdr[0x25], hdr[0x26], hdr[0x27]]) as u64;
        if psar_offset == 0 {
            return Err("PBP has no PSAR disc data".into());
        }
        let mut magic = [0u8; 16];
        file.seek(SeekFrom::Start(psar_offset))
            .map_err(|_| "Cannot seek to PBP PSAR")?;
        file.read_exact(&mut magic)
            .map_err(|_| "Cannot read PBP PSAR header")?;

        let disc_offset = if &magic[0..12] == b"PSISOIMG0000" {
            psar_offset
        } else if &magic == b"PSTITLEIMG000000" {
            file.seek(SeekFrom::Start(psar_offset + 0x200))
                .map_err(|_| "Cannot seek to PBP multi-disc table")?;
            let mut table = [0u8; 20];
            file.read_exact(&mut table)
                .map_err(|_| "Cannot read PBP multi-disc table")?;
            let rel = table
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .find(|&off| off != 0)
                .ok_or("Multi-disc PBP contains no discs")?;
            let off = psar_offset + rel as u64;
            let mut disc_magic = [0u8; 12];
            file.seek(SeekFrom::Start(off))
                .map_err(|_| "Cannot seek to first disc in multi-disc PBP")?;
            file.read_exact(&mut disc_magic)
                .map_err(|_| "Cannot read first disc header in multi-disc PBP")?;
            if &disc_magic != b"PSISOIMG0000" {
                return Err("Encrypted or unsupported multi-disc PBP".into());
            }
            off
        } else {
            return Err("Encrypted or unsupported PBP format".into());
        };

        Ok(Self {
            file,
            disc_offset,
            raw_buf: Vec::new(),
            cached_block: None,
        })
    }

    fn load_block(&mut self, block_idx: u32) -> Result<Option<&[u8]>, String> {
        if block_idx >= PBP_INDEX_ENTRIES_MAX {
            return Ok(None);
        }
        if self
            .cached_block
            .as_ref()
            .is_some_and(|(idx, _)| *idx == block_idx)
        {
            return Ok(self.cached_block.as_ref().map(|(_, data)| data.as_slice()));
        }
        let entry_offset = self.disc_offset + 0x4000 + (block_idx as u64) * 32;
        self.file
            .seek(SeekFrom::Start(entry_offset))
            .map_err(|_| "Cannot seek PBP index table")?;
        let mut entry = [0u8; 8];
        if !read_exact_or_eof(&mut self.file, &mut entry)? {
            return Ok(None);
        }
        let rel_offset = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]) as u64;
        let block_size = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]) as usize;
        if block_size == 0 || block_size > PBP_BLOCK_BYTES + 256 {
            return Ok(None);
        }
        let data_offset = self.disc_offset + 0x100000 + rel_offset;
        self.file
            .seek(SeekFrom::Start(data_offset))
            .map_err(|_| "Cannot seek PBP block data")?;
        self.raw_buf.resize(block_size, 0);
        if !read_exact_or_eof(&mut self.file, &mut self.raw_buf)? {
            return Ok(None);
        }
        let block = if block_size == PBP_BLOCK_BYTES {
            self.raw_buf.clone()
        } else {
            inflate_raw(&self.raw_buf, PBP_BLOCK_BYTES)
                .or_else(|_| inflate_zlib(&self.raw_buf, PBP_BLOCK_BYTES))
                .map_err(|e| format!("Failed to decompress PBP block: {e}"))?
        };
        self.cached_block = Some((block_idx, block));
        Ok(self.cached_block.as_ref().map(|(_, data)| data.as_slice()))
    }
}

impl SectorReader for PbpReader {
    fn read_sector(&mut self, lba: u32, out: &mut [u8; SECTOR_USER_BYTES]) -> Result<bool, String> {
        let block_idx = lba / PBP_SECTORS_PER_BLOCK;
        let sector_in_block = (lba % PBP_SECTORS_PER_BLOCK) as usize;
        let Some(block) = self.load_block(block_idx)? else {
            return Ok(false);
        };
        let start = sector_in_block * CD_RAW_SECTOR_BYTES;
        if start + CD_RAW_SECTOR_BYTES > block.len() {
            return Ok(false);
        }
        let raw = &block[start..start + CD_RAW_SECTOR_BYTES];
        let user_offset = if raw[0..12] == CD_SYNC && raw[15] == 1 {
            16
        } else {
            24
        };
        out.copy_from_slice(&raw[user_offset..user_offset + SECTOR_USER_BYTES]);
        Ok(true)
    }
}

// ---------------------------------------------------------------------------
// .chd (MAME Compressed Hunks of Data v4 & v5) reader
// ---------------------------------------------------------------------------

const CHD_COMP_NONE: u8 = 4;
const CHD_COMP_SELF: u8 = 5;
const CHD_COMP_PARENT: u8 = 6;
const CHD_COMP_RLE_SMALL: u8 = 7;
const CHD_COMP_RLE_LARGE: u8 = 8;
const CHD_COMP_SELF_0: u8 = 9;
const CHD_COMP_SELF_1: u8 = 10;
const CHD_COMP_PARENT_SELF: u8 = 11;
const CHD_COMP_PARENT_0: u8 = 12;
const CHD_COMP_PARENT_1: u8 = 13;

#[derive(Clone, Copy)]
enum ChdCodec {
    Zlib,
    Lzma,
    CdZl,
    CdLz,
    Unsupported([u8; 4]),
}

#[derive(Clone, Copy)]
enum ChdMapEntry {
    Compressed {
        codec: ChdCodec,
        offset: u64,
        length: u32,
    },
    Uncompressed {
        offset: u64,
    },
    Zero,
    Mini(u64),
    SelfHunk(u32),
    Parent,
}

const MAX_CHD_HUNKS: usize = 2_000_000;
const MAX_CHD_HUNK_BYTES: usize = 4 * 1024 * 1024;

struct ChdReader {
    file: File,
    hunk_bytes: usize,
    unit_bytes: usize,
    frames_per_hunk: u32,
    track_start_frame: u32,
    track_frames: Option<u32>,
    data_offset: usize,
    map: Vec<ChdMapEntry>,
    raw_buf: Vec<u8>,
    cached_hunk: Option<(u32, Vec<u8>, usize)>,
}

impl ChdReader {
    fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|_| "Cannot open .chd image")?;
        Self::from_file(file)
    }

    fn from_file(mut file: File) -> Result<Self, String> {
        let mut common = [0u8; 16];
        file.read_exact(&mut common)
            .map_err(|_| "Truncated .chd header")?;
        if &common[0..8] != b"MComprHD" {
            return Err("Not a valid .chd file".into());
        }
        let header_len = be_u32(&common[8..12]) as usize;
        let version = be_u32(&common[12..16]);

        let (hunk_bytes, unit_bytes, meta_offset, map) = match version {
            4 => Self::parse_v4(&mut file, &common, header_len)?,
            5 => Self::parse_v5(&mut file, &common, header_len)?,
            _ => return Err(format!("Unsupported CHD version: {version}")),
        };
        if hunk_bytes == 0
            || hunk_bytes > MAX_CHD_HUNK_BYTES
            || unit_bytes == 0
            || hunk_bytes % unit_bytes != 0
        {
            return Err("Invalid CHD hunk/unit geometry".into());
        }
        let frames_per_hunk = (hunk_bytes / unit_bytes) as u32;
        let (track_start_frame, track_frames, data_offset) =
            parse_chd_cd_metadata(&mut file, meta_offset)?;

        Ok(Self {
            file,
            hunk_bytes,
            unit_bytes,
            frames_per_hunk,
            track_start_frame,
            track_frames,
            data_offset,
            map,
            raw_buf: Vec::new(),
            cached_hunk: None,
        })
    }

    fn parse_v4(
        file: &mut File,
        common: &[u8; 16],
        header_len: usize,
    ) -> Result<(usize, usize, u64, Vec<ChdMapEntry>), String> {
        if !(108..=256).contains(&header_len) {
            return Err("Invalid CHD v4 header length".into());
        }
        let mut hdr = [0u8; 108];
        hdr[..16].copy_from_slice(common);
        file.read_exact(&mut hdr[16..])
            .map_err(|_| "Cannot read CHD v4 header")?;

        let compression = be_u32(&hdr[20..24]);
        let total_hunks = be_u32(&hdr[24..28]) as usize;
        if total_hunks > MAX_CHD_HUNKS {
            return Err("CHD v4 hunk count exceeds limit".into());
        }
        let meta_offset = be_u64(&hdr[36..44]);
        let hunk_bytes = be_u32(&hdr[44..48]) as usize;
        let codec = match compression {
            0 => ChdCodec::Unsupported(*b"none"),
            1 | 2 => ChdCodec::Zlib,
            _ => ChdCodec::Unsupported(compression.to_be_bytes()),
        };

        let mut raw_map = vec![0u8; total_hunks * 16];
        file.seek(SeekFrom::Start(header_len as u64))
            .map_err(|_| "Cannot seek CHD v4 map")?;
        file.read_exact(&mut raw_map)
            .map_err(|_| "Cannot read CHD v4 map")?;

        let mut map = Vec::with_capacity(total_hunks);
        for chunk in raw_map.chunks_exact(16) {
            let offset = be_u64(&chunk[0..8]);
            let len_lo = u16::from_be_bytes([chunk[12], chunk[13]]) as u32;
            let len_hi = chunk[14] as u32;
            let length = (len_hi << 16) | len_lo;
            let kind = chunk[15] & 0x0F;
            let entry = match kind {
                1 | 6 => ChdMapEntry::Compressed {
                    codec,
                    offset,
                    length,
                },
                2 => ChdMapEntry::Uncompressed { offset },
                3 => ChdMapEntry::Mini(offset),
                4 => ChdMapEntry::SelfHunk(offset as u32),
                5 => ChdMapEntry::Parent,
                _ => ChdMapEntry::Zero,
            };
            map.push(entry);
        }
        // CHD v4 CD images store 2448-byte frames (2352 sector + 96 subcode).
        let unit_bytes = if hunk_bytes > 0 && hunk_bytes % CD_FRAME_BYTES == 0 {
            CD_FRAME_BYTES
        } else if hunk_bytes > 0 && hunk_bytes % CD_RAW_SECTOR_BYTES == 0 {
            CD_RAW_SECTOR_BYTES
        } else {
            SECTOR_USER_BYTES
        };
        Ok((hunk_bytes, unit_bytes, meta_offset, map))
    }

    fn parse_v5(
        file: &mut File,
        common: &[u8; 16],
        header_len: usize,
    ) -> Result<(usize, usize, u64, Vec<ChdMapEntry>), String> {
        if !(124..=256).contains(&header_len) {
            return Err("Invalid CHD v5 header length".into());
        }
        let mut hdr = [0u8; 124];
        hdr[..16].copy_from_slice(common);
        file.read_exact(&mut hdr[16..])
            .map_err(|_| "Cannot read CHD v5 header")?;

        let mut compressors = [[0u8; 4]; 4];
        for i in 0..4 {
            compressors[i].copy_from_slice(&hdr[16 + i * 4..20 + i * 4]);
        }
        let logical_bytes = be_u64(&hdr[32..40]);
        let map_offset = be_u64(&hdr[40..48]);
        let meta_offset = be_u64(&hdr[48..56]);
        let hunk_bytes = be_u32(&hdr[56..60]) as usize;
        let unit_bytes = be_u32(&hdr[60..64]) as usize;
        if hunk_bytes == 0 || hunk_bytes > MAX_CHD_HUNK_BYTES || unit_bytes == 0 {
            return Err("Invalid CHD v5 hunk/unit size".into());
        }
        let total_hunks_u64 = logical_bytes.div_ceil(hunk_bytes as u64);
        if total_hunks_u64 > MAX_CHD_HUNKS as u64 {
            return Err("CHD v5 hunk count exceeds limit".into());
        }
        let total_hunks = total_hunks_u64 as usize;
        let codecs = compressors.map(parse_chd_codec);

        let map = if compressors[0] == [0; 4] {
            let mut raw = vec![0u8; total_hunks * 4];
            file.seek(SeekFrom::Start(map_offset))
                .map_err(|_| "Cannot seek CHD v5 uncompressed map")?;
            file.read_exact(&mut raw)
                .map_err(|_| "Cannot read CHD v5 uncompressed map")?;
            raw.chunks_exact(4)
                .map(|c| {
                    let block = be_u32(c) as u64;
                    if block == 0 {
                        ChdMapEntry::Zero
                    } else {
                        ChdMapEntry::Uncompressed {
                            offset: block * hunk_bytes as u64,
                        }
                    }
                })
                .collect()
        } else {
            decompress_v5_map(file, map_offset, total_hunks, hunk_bytes, codecs)?
        };
        Ok((hunk_bytes, unit_bytes, meta_offset, map))
    }

    fn load_hunk(
        &mut self,
        hunk_idx: u32,
        depth: usize,
    ) -> Result<Option<(Vec<u8>, usize)>, String> {
        if depth > 16 {
            return Err("CHD self-hunk cycle detected".into());
        }
        let Some(&entry) = self.map.get(hunk_idx as usize) else {
            return Ok(None);
        };
        match entry {
            ChdMapEntry::Zero => Ok(Some((vec![0u8; self.hunk_bytes], self.unit_bytes))),
            ChdMapEntry::Mini(val) => {
                let bytes = val.to_be_bytes();
                let mut buf = vec![0u8; self.hunk_bytes];
                for (i, b) in buf.iter_mut().enumerate() {
                    *b = bytes[i & 7];
                }
                Ok(Some((buf, self.unit_bytes)))
            }
            ChdMapEntry::SelfHunk(target) => self.load_hunk(target, depth + 1),
            ChdMapEntry::Parent => Err("Delta CHD with external parent is not supported".into()),
            ChdMapEntry::Uncompressed { offset } => {
                self.file
                    .seek(SeekFrom::Start(offset))
                    .map_err(|_| "Cannot seek CHD uncompressed hunk")?;
                let mut buf = vec![0u8; self.hunk_bytes];
                self.file
                    .read_exact(&mut buf)
                    .map_err(|_| "Cannot read CHD uncompressed hunk")?;
                Ok(Some((buf, self.unit_bytes)))
            }
            ChdMapEntry::Compressed {
                codec,
                offset,
                length,
            } => {
                if (length as usize) > self.hunk_bytes.saturating_mul(2).max(16 * 1024) {
                    return Err("CHD compressed hunk length exceeds limit".into());
                }
                self.file
                    .seek(SeekFrom::Start(offset))
                    .map_err(|_| "Cannot seek CHD compressed hunk")?;
                self.raw_buf.resize(length as usize, 0);
                self.file
                    .read_exact(&mut self.raw_buf)
                    .map_err(|_| "Cannot read CHD compressed hunk")?;
                let raw = std::mem::take(&mut self.raw_buf);
                let res = self.decompress_hunk(codec, &raw);
                self.raw_buf = raw;
                res
            }
        }
    }

    fn decompress_hunk(
        &self,
        codec: ChdCodec,
        raw: &[u8],
    ) -> Result<Option<(Vec<u8>, usize)>, String> {
        match codec {
            ChdCodec::Zlib => {
                let data = inflate_raw(raw, self.hunk_bytes)
                    .or_else(|_| inflate_zlib(raw, self.hunk_bytes))
                    .map_err(|e| format!("CHD zlib hunk failed: {e}"))?;
                Ok(Some((data, self.unit_bytes)))
            }
            ChdCodec::Lzma => {
                let data = decompress_lzma1(raw, self.hunk_bytes, 3, 0, 2)
                    .map_err(|e| format!("CHD lzma hunk failed: {e}"))?;
                Ok(Some((data, self.unit_bytes)))
            }
            ChdCodec::CdZl | ChdCodec::CdLz => {
                let frames = self.hunk_bytes / CD_FRAME_BYTES;
                if frames == 0 {
                    return Err("Invalid CD CHD hunk size".into());
                }
                let ecc_bytes = frames.div_ceil(8);
                let complen_bytes = if self.hunk_bytes < 65536 { 2 } else { 3 };
                let header_bytes = ecc_bytes + complen_bytes;
                if raw.len() < header_bytes {
                    return Err("Truncated CD CHD hunk header".into());
                }
                let mut complen_base =
                    ((raw[ecc_bytes] as usize) << 8) | (raw[ecc_bytes + 1] as usize);
                if complen_bytes > 2 {
                    complen_base = (complen_base << 8) | (raw[ecc_bytes + 2] as usize);
                }
                if header_bytes + complen_base > raw.len() {
                    return Err("Corrupt CD CHD hunk base length".into());
                }
                let base_src = &raw[header_bytes..header_bytes + complen_base];
                let base_out_len = frames * CD_RAW_SECTOR_BYTES;
                let mut base = match codec {
                    ChdCodec::CdZl => inflate_raw(base_src, base_out_len)
                        .or_else(|_| inflate_zlib(base_src, base_out_len))
                        .map_err(|e| format!("CHD cdzl hunk failed: {e}"))?,
                    ChdCodec::CdLz => decompress_lzma1(base_src, base_out_len, 3, 0, 2)
                        .map_err(|e| format!("CHD cdlz hunk failed: {e}"))?,
                    _ => unreachable!(),
                };
                // Restore the 12-byte sync header stripped by chdman's ECC pass.
                for f in 0..frames {
                    if (raw[f / 8] & (1 << (f % 8))) != 0 {
                        let start = f * CD_RAW_SECTOR_BYTES;
                        if start + CD_SYNC.len() <= base.len() {
                            base[start..start + CD_SYNC.len()].copy_from_slice(&CD_SYNC);
                        }
                    }
                }
                Ok(Some((base, CD_RAW_SECTOR_BYTES)))
            }
            ChdCodec::Unsupported(tag) => {
                let label = String::from_utf8_lossy(&tag);
                Err(format!("Unsupported CHD codec: {label}"))
            }
        }
    }
}

impl SectorReader for ChdReader {
    fn read_sector(&mut self, lba: u32, out: &mut [u8; SECTOR_USER_BYTES]) -> Result<bool, String> {
        if let Some(limit) = self.track_frames {
            if lba >= limit {
                return Ok(false);
            }
        }
        let abs_frame = self
            .track_start_frame
            .checked_add(lba)
            .ok_or("CHD frame overflow")?;
        let hunk_idx = abs_frame / self.frames_per_hunk;
        let frame_in_hunk = (abs_frame % self.frames_per_hunk) as usize;

        let cache_hit = self
            .cached_hunk
            .as_ref()
            .is_some_and(|(idx, _, _)| *idx == hunk_idx);
        if !cache_hit {
            let Some((data, stride)) = self.load_hunk(hunk_idx, 0)? else {
                return Ok(false);
            };
            self.cached_hunk = Some((hunk_idx, data, stride));
        }
        let (_, ref data, stride) = *self.cached_hunk.as_ref().unwrap();
        let start = frame_in_hunk * stride + self.data_offset;
        if start + SECTOR_USER_BYTES > data.len() {
            return Ok(false);
        }
        out.copy_from_slice(&data[start..start + SECTOR_USER_BYTES]);
        Ok(true)
    }
}

fn parse_chd_codec(tag: [u8; 4]) -> ChdCodec {
    match &tag {
        b"zlib" => ChdCodec::Zlib,
        b"lzma" => ChdCodec::Lzma,
        b"cdzl" => ChdCodec::CdZl,
        b"cdlz" => ChdCodec::CdLz,
        _ => ChdCodec::Unsupported(tag),
    }
}

fn parse_chd_cd_metadata(
    file: &mut File,
    mut meta_offset: u64,
) -> Result<(u32, Option<u32>, usize), String> {
    let mut tracks: Vec<(u32, String, u32, u32, String)> = Vec::new();
    let mut guard = 0usize;
    while meta_offset != 0 && guard < 1024 {
        guard += 1;
        file.seek(SeekFrom::Start(meta_offset))
            .map_err(|_| "Cannot seek CHD metadata")?;
        let mut hdr = [0u8; 16];
        file.read_exact(&mut hdr)
            .map_err(|_| "Cannot read CHD metadata header")?;
        let tag = [hdr[0], hdr[1], hdr[2], hdr[3]];
        let length = ((hdr[5] as usize) << 16) | ((hdr[6] as usize) << 8) | (hdr[7] as usize);
        let next_offset = be_u64(&hdr[8..16]);

        if matches!(&tag, b"CHT2" | b"CHTR" | b"CHGD") && length <= 4096 {
            let mut payload = vec![0u8; length];
            file.read_exact(&mut payload)
                .map_err(|_| "Cannot read CHD track metadata")?;
            let text = String::from_utf8_lossy(&payload);
            let text = text.trim_end_matches('\0');
            if let Some(parsed) = parse_chd_track_entry(text) {
                tracks.push(parsed);
            }
        }
        meta_offset = next_offset;
    }

    if tracks.is_empty() {
        return Ok((0, None, 24));
    }
    tracks.sort_by_key(|t| t.0);

    let mut chd_frame = 0u32;
    for (_, track_type, frames, pregap, pgtype) in tracks {
        let padded = (frames + 3) & !3;
        if let Some(data_offset) = chd_track_data_offset(&track_type) {
            // Virtual pregap (PGTYPE starting with 'V') is stored inside the
            // track's CHD frames before logical sector 0.
            let pregap_offset = if pgtype.starts_with('V') { pregap } else { 0 };
            let logical_frames = frames.saturating_sub(pregap_offset);
            return Ok((chd_frame + pregap_offset, Some(logical_frames), data_offset));
        }
        chd_frame = chd_frame.saturating_add(padded);
    }
    Err("CHD image contains no data track".into())
}

fn parse_chd_track_entry(text: &str) -> Option<(u32, String, u32, u32, String)> {
    let mut track_num = None;
    let mut track_type = String::new();
    let mut frames = 0u32;
    let mut pregap = 0u32;
    let mut pgtype = String::new();

    for token in text.split_whitespace() {
        let Some((k, v)) = token.split_once(':') else {
            continue;
        };
        match k {
            "TRACK" => track_num = v.parse().ok(),
            "TYPE" => track_type = v.to_ascii_uppercase(),
            "FRAMES" => frames = v.parse().unwrap_or(0),
            "PREGAP" => pregap = v.parse().unwrap_or(0),
            "PGTYPE" => pgtype = v.to_ascii_uppercase(),
            _ => {}
        }
    }
    Some((track_num?, track_type, frames, pregap, pgtype))
}

fn chd_track_data_offset(track_type: &str) -> Option<usize> {
    match track_type {
        "MODE2_RAW" => Some(24),
        "MODE1_RAW" => Some(16),
        "MODE2" | "MODE2_FORM_MIX" => Some(8),
        "MODE1" | "MODE2_FORM1" => Some(0),
        "AUDIO" => None,
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// CHD v5 compressed hunk map decoder (MAME / libchdr Huffman + RLE)
// ---------------------------------------------------------------------------

struct MsbBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> MsbBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn fill(&mut self) {
        while self.bits <= 56 && self.pos < self.data.len() {
            self.buf = (self.buf << 8) | self.data[self.pos] as u64;
            self.pos += 1;
            self.bits += 8;
        }
    }

    fn peek(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.bits < n {
            self.fill();
        }
        if self.bits >= n {
            ((self.buf >> (self.bits - n)) & ((1u64 << n) - 1)) as u32
        } else {
            ((self.buf << (n - self.bits)) & ((1u64 << n) - 1)) as u32
        }
    }

    fn remove(&mut self, n: u32) {
        if n >= self.bits {
            self.buf = 0;
            self.bits = 0;
        } else {
            self.bits -= n;
            let mask = if self.bits >= 64 {
                u64::MAX
            } else {
                (1u64 << self.bits) - 1
            };
            self.buf &= mask;
        }
    }

    fn read(&mut self, n: u32) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        if n > 32 {
            return Err("CHD v5 map bit width exceeds 32".into());
        }
        if self.bits < n {
            self.fill();
            if self.bits < n {
                return Err("Unexpected end of CHD v5 map bitstream".into());
            }
        }
        let val = ((self.buf >> (self.bits - n)) & ((1u64 << n) - 1)) as u32;
        self.remove(n);
        Ok(val)
    }
}

struct ChdHuffman {
    // Fixed 16-symbol, max-8-bit lookup table; each entry packs `(symbol << 5) | bit_length`.
    lookup: [u16; 256],
}

impl ChdHuffman {
    fn import_tree_rle(reader: &mut MsbBitReader<'_>) -> Result<Self, String> {
        let mut lengths = [0u8; 16];
        let mut cur = 0usize;
        while cur < 16 {
            let val = reader.read(4)? as u8;
            if val != 1 {
                lengths[cur] = val;
                cur += 1;
            } else {
                let next = reader.read(4)? as u8;
                if next == 1 {
                    lengths[cur] = 1;
                    cur += 1;
                } else {
                    let count = reader.read(4)? as usize + 3;
                    if cur + count > 16 {
                        return Err("CHD Huffman RLE tree overflow".into());
                    }
                    lengths[cur..cur + count].fill(next);
                    cur += count;
                }
            }
        }
        Self::from_lengths(&lengths)
    }

    fn from_lengths(lengths: &[u8; 16]) -> Result<Self, String> {
        // MAME / libchdr canonical order: longer codes start at 0, shorter at 1.
        let mut bithisto = [0u32; 9];
        for &l in lengths {
            if l > 8 {
                return Err("CHD Huffman code length exceeds 8 bits".into());
            }
            bithisto[l as usize] += 1;
        }
        let mut cur_start = 0u32;
        for codelen in (1..=8).rev() {
            let next_start = (cur_start + bithisto[codelen]) >> 1;
            bithisto[codelen] = cur_start;
            cur_start = next_start;
        }
        let mut lookup = [0u16; 256];
        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let code = bithisto[len as usize];
            bithisto[len as usize] += 1;
            let shift = 8 - len as u32;
            let start = (code as usize) << shift;
            let end = ((code as usize) + 1) << shift;
            if end > 256 {
                return Err("Corrupt CHD Huffman canonical tree".into());
            }
            let packed = ((sym as u16) << 5) | (len as u16);
            lookup[start..end].fill(packed);
        }
        Ok(Self { lookup })
    }

    fn decode(&self, reader: &mut MsbBitReader<'_>) -> Result<u8, String> {
        let entry = self.lookup[reader.peek(8) as usize];
        let bits = (entry & 0x1F) as u32;
        if bits == 0 {
            return Err("Invalid CHD Huffman symbol".into());
        }
        reader.remove(bits);
        Ok((entry >> 5) as u8)
    }
}

fn decompress_v5_map(
    file: &mut File,
    map_offset: u64,
    total_hunks: usize,
    hunk_bytes: usize,
    codecs: [ChdCodec; 4],
) -> Result<Vec<ChdMapEntry>, String> {
    file.seek(SeekFrom::Start(map_offset))
        .map_err(|_| "Cannot seek CHD v5 compressed map")?;
    let mut map_hdr = [0u8; 16];
    file.read_exact(&mut map_hdr)
        .map_err(|_| "Cannot read CHD v5 compressed map header")?;

    let map_bytes = be_u32(&map_hdr[0..4]) as usize;
    let first_offs = be_u48(&map_hdr[4..10]);
    let length_bits = map_hdr[12] as u32;
    let self_bits = map_hdr[13] as u32;
    let parent_bits = map_hdr[14] as u32;

    if length_bits > 32 || self_bits > 32 || parent_bits > 32 {
        return Err("CHD v5 map bit width exceeds 32".into());
    }
    if map_bytes > 64 * 1024 * 1024 {
        return Err("CHD v5 compressed map too large".into());
    }
    let mut compressed = vec![0u8; map_bytes];
    file.read_exact(&mut compressed)
        .map_err(|_| "Cannot read CHD v5 compressed map payload")?;

    let mut reader = MsbBitReader::new(&compressed);
    let huff = ChdHuffman::import_tree_rle(&mut reader)?;

    // Pass 1: decode per-hunk compression type codes.
    let mut types = vec![0u8; total_hunks];
    let mut last_comp = 0u8;
    let mut rep_count = 0usize;
    for slot in &mut types {
        if rep_count > 0 {
            *slot = last_comp;
            rep_count -= 1;
        } else {
            let val = huff.decode(&mut reader)?;
            if val == CHD_COMP_RLE_SMALL {
                *slot = last_comp;
                rep_count = 2 + huff.decode(&mut reader)? as usize;
            } else if val == CHD_COMP_RLE_LARGE {
                *slot = last_comp;
                let hi = huff.decode(&mut reader)? as usize;
                let lo = huff.decode(&mut reader)? as usize;
                rep_count = 2 + 16 + (hi << 4) + lo;
            } else {
                last_comp = val;
                *slot = val;
            }
        }
    }

    // Pass 2: read hunk lengths, self/parent indices, and CRCs.
    let mut map = Vec::with_capacity(total_hunks);
    let mut cur_offset = first_offs;
    let mut last_self = 0u32;

    for &kind in &types {
        let entry = match kind {
            0..=3 => {
                let length = reader.read(length_bits)?;
                let _crc = reader.read(16)?;
                let offset = cur_offset;
                cur_offset = cur_offset
                    .checked_add(length as u64)
                    .ok_or("CHD v5 hunk offset overflow")?;
                ChdMapEntry::Compressed {
                    codec: codecs[kind as usize],
                    offset,
                    length,
                }
            }
            CHD_COMP_NONE => {
                let _crc = reader.read(16)?;
                let offset = cur_offset;
                cur_offset = cur_offset
                    .checked_add(hunk_bytes as u64)
                    .ok_or("CHD v5 hunk offset overflow")?;
                ChdMapEntry::Uncompressed { offset }
            }
            CHD_COMP_SELF => {
                last_self = reader.read(self_bits)?;
                ChdMapEntry::SelfHunk(last_self)
            }
            CHD_COMP_SELF_0 => ChdMapEntry::SelfHunk(last_self),
            CHD_COMP_SELF_1 => {
                last_self = last_self.wrapping_add(1);
                ChdMapEntry::SelfHunk(last_self)
            }
            CHD_COMP_PARENT => {
                let _ = reader.read(parent_bits)?;
                ChdMapEntry::Parent
            }
            CHD_COMP_PARENT_SELF | CHD_COMP_PARENT_0 | CHD_COMP_PARENT_1 => ChdMapEntry::Parent,
            _ => return Err(format!("Unknown CHD v5 map entry type: {kind}")),
        };
        map.push(entry);
    }
    Ok(map)
}

fn read_exact_or_eof(file: &mut impl Read, buf: &mut [u8]) -> Result<bool, String> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => return Ok(false),
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("Error reading disc image".into()),
        }
    }
    Ok(true)
}

fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn be_u48(b: &[u8]) -> u64 {
    ((b[0] as u64) << 40)
        | ((b[1] as u64) << 32)
        | ((b[2] as u64) << 24)
        | ((b[3] as u64) << 16)
        | ((b[4] as u64) << 8)
        | (b[5] as u64)
}

fn be_u64(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::psx_decompress::tests::encode_deflate_stored;

    /// Build a minimal valid PS-X EXE (2048-byte header + `payload`).
    pub(crate) fn build_psx_exe(payload: &[u8]) -> Vec<u8> {
        let mut exe = vec![0u8; 0x800 + payload.len()];
        exe[0..8].copy_from_slice(b"PS-X EXE");
        exe[0x1C..0x20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        exe[0x800..].copy_from_slice(payload);
        exe
    }

    pub(crate) fn expected_psx_md5(exe_name: &str, exe_bytes: &[u8]) -> String {
        let mut md5 = md5::Context::new();
        md5.consume(exe_name.as_bytes());
        md5.consume(exe_bytes);
        format!("{:x}", md5.compute())
    }

    fn iso_dir_record(lba: u32, size: u32, is_dir: bool, name: &[u8]) -> Vec<u8> {
        let mut len = 33 + name.len();
        if len % 2 == 1 {
            len += 1;
        }
        let mut rec = vec![0u8; len];
        rec[0] = len as u8;
        rec[2..6].copy_from_slice(&lba.to_le_bytes());
        rec[6..10].copy_from_slice(&lba.to_be_bytes());
        rec[10..14].copy_from_slice(&size.to_le_bytes());
        rec[14..18].copy_from_slice(&size.to_be_bytes());
        rec[25] = if is_dir { 0x02 } else { 0x00 };
        rec[32] = name.len() as u8;
        rec[33..33 + name.len()].copy_from_slice(name);
        rec
    }

    /// Build a minimal ISO9660 disc image (2048-byte sectors) containing an
    /// optional `SYSTEM.CNF` and an executable either in root or a subdir.
    pub(crate) fn build_synthetic_iso(
        system_cnf: Option<&[u8]>,
        subdir: Option<&str>,
        exe_name: &str,
        exe_bytes: &[u8],
    ) -> Vec<u8> {
        let root_lba = 18u32;
        let mut next_lba = 19u32;

        let cnf_lba = system_cnf.map(|_| {
            let l = next_lba;
            next_lba += 1;
            l
        });
        let sub_lba = subdir.map(|_| {
            let l = next_lba;
            next_lba += 1;
            l
        });
        let exe_lba = next_lba;
        let exe_sectors = exe_bytes.len().div_ceil(SECTOR_USER_BYTES) as u32;
        let total_sectors = exe_lba + exe_sectors + 2;

        let mut img = vec![0u8; total_sectors as usize * SECTOR_USER_BYTES];

        // Primary Volume Descriptor at LBA 16.
        let pvd = &mut img[16 * SECTOR_USER_BYTES..17 * SECTOR_USER_BYTES];
        pvd[0] = 0x01;
        pvd[1..6].copy_from_slice(b"CD001");
        pvd[6] = 0x01;
        let root_rec = iso_dir_record(root_lba, SECTOR_USER_BYTES as u32, true, &[0]);
        pvd[156..156 + root_rec.len()].copy_from_slice(&root_rec);

        // Volume Descriptor Set Terminator at LBA 17.
        let term = &mut img[17 * SECTOR_USER_BYTES..18 * SECTOR_USER_BYTES];
        term[0] = 0xFF;
        term[1..6].copy_from_slice(b"CD001");
        term[6] = 0x01;

        // Root directory at LBA 18.
        let mut root_dir = Vec::new();
        root_dir.extend_from_slice(&iso_dir_record(
            root_lba,
            SECTOR_USER_BYTES as u32,
            true,
            &[0],
        ));
        root_dir.extend_from_slice(&iso_dir_record(
            root_lba,
            SECTOR_USER_BYTES as u32,
            true,
            &[1],
        ));
        if let (Some(cnf), Some(lba)) = (system_cnf, cnf_lba) {
            root_dir.extend_from_slice(&iso_dir_record(
                lba,
                cnf.len() as u32,
                false,
                b"SYSTEM.CNF;1",
            ));
        }
        if let (Some(dir_name), Some(lba)) = (subdir, sub_lba) {
            root_dir.extend_from_slice(&iso_dir_record(
                lba,
                SECTOR_USER_BYTES as u32,
                true,
                dir_name.as_bytes(),
            ));
        } else {
            let entry_name = format!("{exe_name};1");
            root_dir.extend_from_slice(&iso_dir_record(
                exe_lba,
                exe_bytes.len() as u32,
                false,
                entry_name.as_bytes(),
            ));
        }
        img[root_lba as usize * SECTOR_USER_BYTES
            ..root_lba as usize * SECTOR_USER_BYTES + root_dir.len()]
            .copy_from_slice(&root_dir);

        if let (Some(cnf), Some(lba)) = (system_cnf, cnf_lba) {
            let start = lba as usize * SECTOR_USER_BYTES;
            img[start..start + cnf.len()].copy_from_slice(cnf);
        }
        if let Some(lba) = sub_lba {
            let mut sub_dir = Vec::new();
            sub_dir.extend_from_slice(&iso_dir_record(lba, SECTOR_USER_BYTES as u32, true, &[0]));
            sub_dir.extend_from_slice(&iso_dir_record(
                root_lba,
                SECTOR_USER_BYTES as u32,
                true,
                &[1],
            ));
            let entry_name = format!("{exe_name};1");
            sub_dir.extend_from_slice(&iso_dir_record(
                exe_lba,
                exe_bytes.len() as u32,
                false,
                entry_name.as_bytes(),
            ));
            let start = lba as usize * SECTOR_USER_BYTES;
            img[start..start + sub_dir.len()].copy_from_slice(&sub_dir);
        }
        let exe_start = exe_lba as usize * SECTOR_USER_BYTES;
        img[exe_start..exe_start + exe_bytes.len()].copy_from_slice(exe_bytes);
        img
    }

    /// Wrap 2048-byte ISO sectors into raw MODE2/2352 CD sectors.
    fn iso_to_mode2_2352(iso: &[u8]) -> Vec<u8> {
        let sectors = iso.len() / SECTOR_USER_BYTES;
        let mut raw = vec![0u8; sectors * CD_RAW_SECTOR_BYTES];
        for s in 0..sectors {
            let dst = &mut raw[s * CD_RAW_SECTOR_BYTES..(s + 1) * CD_RAW_SECTOR_BYTES];
            dst[0..12].copy_from_slice(&CD_SYNC);
            dst[15] = 0x02; // Mode 2
            dst[24..24 + SECTOR_USER_BYTES]
                .copy_from_slice(&iso[s * SECTOR_USER_BYTES..(s + 1) * SECTOR_USER_BYTES]);
        }
        raw
    }

    /// Build a valid single-disc or multi-disc `.pbp` from MODE2/2352 sectors.
    fn build_synthetic_pbp(raw_bin: &[u8], multi_disc: bool) -> Vec<u8> {
        let mut pbp = vec![0u8; 40];
        pbp[0..4].copy_from_slice(b"\0PBP");
        pbp[4..8].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        let psar_offset: u32 = 40;
        pbp[0x24..0x28].copy_from_slice(&psar_offset.to_le_bytes());

        let disc_rel: u32 = if multi_disc { 0x1000 } else { 0 };
        if multi_disc {
            let mut title = vec![0u8; disc_rel as usize];
            title[0..16].copy_from_slice(b"PSTITLEIMG000000");
            title[0x200..0x204].copy_from_slice(&disc_rel.to_le_bytes());
            pbp.extend_from_slice(&title);
        }

        let mut disc = vec![0u8; 0x100000];
        disc[0..12].copy_from_slice(b"PSISOIMG0000");

        let mut blocks_data = Vec::new();
        let num_blocks = raw_bin.len().div_ceil(PBP_BLOCK_BYTES);
        for b in 0..num_blocks {
            let start = b * PBP_BLOCK_BYTES;
            let end = (start + PBP_BLOCK_BYTES).min(raw_bin.len());
            let mut chunk = vec![0u8; PBP_BLOCK_BYTES];
            chunk[..end - start].copy_from_slice(&raw_bin[start..end]);

            // Compress even blocks with raw deflate, leave odd blocks uncompressed.
            let stored = if b % 2 == 0 {
                let comp = encode_deflate_stored(&chunk);
                if comp.len() < PBP_BLOCK_BYTES {
                    comp
                } else {
                    chunk
                }
            } else {
                chunk
            };
            let rel = blocks_data.len() as u32;
            let size = stored.len() as u32;
            let idx = 0x4000 + b * 32;
            disc[idx..idx + 4].copy_from_slice(&rel.to_le_bytes());
            disc[idx + 4..idx + 8].copy_from_slice(&size.to_le_bytes());
            blocks_data.extend_from_slice(&stored);
        }
        disc.extend_from_slice(&blocks_data);
        pbp.extend_from_slice(&disc);
        pbp
    }

    struct MsbBitWriter {
        bytes: Vec<u8>,
        cur: u8,
        bits: u8,
    }

    impl MsbBitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                cur: 0,
                bits: 0,
            }
        }

        fn write(&mut self, val: u32, count: u32) {
            for i in (0..count).rev() {
                self.cur = (self.cur << 1) | (((val >> i) & 1) as u8);
                self.bits += 1;
                if self.bits == 8 {
                    self.bytes.push(self.cur);
                    self.cur = 0;
                    self.bits = 0;
                }
            }
        }

        fn finish(mut self) -> Vec<u8> {
            if self.bits > 0 {
                self.cur <<= 8 - self.bits;
                self.bytes.push(self.cur);
            }
            self.bytes
        }
    }

    /// Build a valid CHD v5 file with `cdzl` compressed hunks and a Huffman+RLE
    /// compressed v5 map + `CHT2` Track 1 metadata.
    fn build_synthetic_chd_v5(raw_bin: &[u8]) -> Vec<u8> {
        let frames_per_hunk = 8usize;
        let hunk_bytes = frames_per_hunk * CD_FRAME_BYTES; // 19584
        let total_frames = raw_bin.len() / CD_RAW_SECTOR_BYTES;
        let total_hunks = total_frames.div_ceil(frames_per_hunk);
        let logical_bytes = (total_hunks * hunk_bytes) as u64;

        // Compress each hunk with `cdzl` (1 byte ECC bitmap + 2 byte base len + raw deflate).
        let mut hunk_payloads = Vec::with_capacity(total_hunks);
        for h in 0..total_hunks {
            let mut base = vec![0u8; frames_per_hunk * CD_RAW_SECTOR_BYTES];
            let mut ecc_byte = 0u8;
            for f in 0..frames_per_hunk {
                let abs_f = h * frames_per_hunk + f;
                if abs_f < total_frames {
                    let src =
                        &raw_bin[abs_f * CD_RAW_SECTOR_BYTES..(abs_f + 1) * CD_RAW_SECTOR_BYTES];
                    let dst = &mut base[f * CD_RAW_SECTOR_BYTES..(f + 1) * CD_RAW_SECTOR_BYTES];
                    dst.copy_from_slice(src);
                    // Strip sync bytes and set ECC bit just like chdman does.
                    dst[0..12].fill(0);
                    ecc_byte |= 1 << f;
                }
            }
            let base_comp = encode_deflate_stored(&base);
            let sub_comp = encode_deflate_stored(&vec![0u8; frames_per_hunk * 96]);
            let mut payload = Vec::new();
            payload.push(ecc_byte);
            payload.extend_from_slice(&(base_comp.len() as u16).to_be_bytes());
            payload.extend_from_slice(&base_comp);
            payload.extend_from_slice(&sub_comp);
            hunk_payloads.push(payload);
        }

        let header_len = 124usize;
        let meta_offset = header_len as u64;
        let meta_str = format!(
            "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:{total_frames} PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0"
        );
        let meta_len = meta_str.len();
        let map_offset = meta_offset + 16 + meta_len as u64;

        // Build compressed v5 map: all hunks use COMPRESSION_TYPE_0 (`cdzl`).
        // Give symbol 0 length 1 (code `1`) and symbol 7 (`RLE_SMALL`) length 1 (code `0`)
        // Wait: MAME canonical with 2 symbols of length 1 assigns sym 0 -> `0`, sym 7 -> `1`.
        let length_bits = 16u32;
        let mut bw = MsbBitWriter::new();
        for sym in 0..16 {
            let bits = if sym == 0 || sym == 7 { 1 } else { 0 };
            if bits == 1 {
                // RLE escape: literal length 1 is encoded as (1, 1).
                bw.write(1, 4);
                bw.write(1, 4);
            } else {
                bw.write(0, 4);
            }
        }
        // Pass 1: emit symbol 0 (`0`) for every hunk.
        for _ in 0..total_hunks {
            bw.write(0, 1);
        }
        // Pass 2: emit length (16 bits) + crc16 (16 bits) for each hunk.
        for payload in &hunk_payloads {
            bw.write(payload.len() as u32, length_bits);
            bw.write(0x1234, 16);
        }
        let map_bits = bw.finish();
        let first_offs = map_offset + 16 + map_bits.len() as u64;

        let mut chd = vec![0u8; header_len];
        chd[0..8].copy_from_slice(b"MComprHD");
        chd[8..12].copy_from_slice(&(header_len as u32).to_be_bytes());
        chd[12..16].copy_from_slice(&5u32.to_be_bytes());
        chd[16..20].copy_from_slice(b"cdzl");
        chd[20..24].copy_from_slice(b"cdlz");
        chd[32..40].copy_from_slice(&logical_bytes.to_be_bytes());
        chd[40..48].copy_from_slice(&map_offset.to_be_bytes());
        chd[48..56].copy_from_slice(&meta_offset.to_be_bytes());
        chd[56..60].copy_from_slice(&(hunk_bytes as u32).to_be_bytes());
        chd[60..64].copy_from_slice(&(CD_FRAME_BYTES as u32).to_be_bytes());

        // Metadata entry at meta_offset.
        chd.extend_from_slice(b"CHT2");
        chd.push(0x01); // flags
        chd.push(((meta_len >> 16) & 0xFF) as u8);
        chd.push(((meta_len >> 8) & 0xFF) as u8);
        chd.push((meta_len & 0xFF) as u8);
        chd.extend_from_slice(&0u64.to_be_bytes()); // next_offset = 0
        chd.extend_from_slice(meta_str.as_bytes());

        // Compressed v5 map header (16 bytes) + bitstream.
        chd.extend_from_slice(&(map_bits.len() as u32).to_be_bytes());
        chd.push(((first_offs >> 40) & 0xFF) as u8);
        chd.push(((first_offs >> 32) & 0xFF) as u8);
        chd.push(((first_offs >> 24) & 0xFF) as u8);
        chd.push(((first_offs >> 16) & 0xFF) as u8);
        chd.push(((first_offs >> 8) & 0xFF) as u8);
        chd.push((first_offs & 0xFF) as u8);
        chd.extend_from_slice(&0u16.to_be_bytes()); // crc16
        chd.push(length_bits as u8);
        chd.push(8); // self_bits
        chd.push(8); // parent_bits
        chd.push(0); // reserved
        chd.extend_from_slice(&map_bits);

        for payload in hunk_payloads {
            chd.extend_from_slice(&payload);
        }
        chd
    }

    #[test]
    fn psx_hash_matches_rcheevos_across_iso_cue_m3u_pbp_and_chd() {
        let dir = tempfile::tempdir().unwrap();
        let payload: Vec<u8> = (0..5000u32).map(|i| ((i * 31 + 7) & 0xFF) as u8).collect();
        let exe = build_psx_exe(&payload);
        let cnf = b"BOOT = cdrom:\\SLUS_007.07;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFFF0\r\n";
        let iso = build_synthetic_iso(Some(cnf), None, "SLUS_007.07", &exe);
        let raw_bin = iso_to_mode2_2352(&iso);
        let want = expected_psx_md5("SLUS_007.07", &exe);

        // 1. .iso
        let iso_path = dir.path().join("game.iso");
        std::fs::write(&iso_path, &iso).unwrap();
        assert_eq!(hash_psx(&iso_path).unwrap(), want, ".iso mismatch");
        assert_eq!(
            crate::library::content_hash(&iso_path).unwrap(),
            want,
            "content_hash .iso mismatch"
        );
        assert_eq!(crate::hash_psx_file(&iso_path).unwrap(), want);

        // 2. .cue + .bin (MODE2/2352)
        let bin_path = dir.path().join("Game (Track 1).bin");
        let cue_path = dir.path().join("Game.cue");
        std::fs::write(&bin_path, &raw_bin).unwrap();
        std::fs::write(
            &cue_path,
            "FILE \"Game (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        assert_eq!(hash_psx(&cue_path).unwrap(), want, ".cue/.bin mismatch");

        // 3. .m3u playlist pointing to .cue (with comments and blank lines)
        let m3u_path = dir.path().join("Game.m3u");
        std::fs::write(
            &m3u_path,
            "# Multi-disc set\n\nGame.cue\nGame (Disc 2).cue\n",
        )
        .unwrap();
        assert_eq!(hash_psx(&m3u_path).unwrap(), want, ".m3u mismatch");

        // 4. .pbp (single-disc and multi-disc)
        let pbp_path = dir.path().join("game.pbp");
        std::fs::write(&pbp_path, build_synthetic_pbp(&raw_bin, false)).unwrap();
        assert_eq!(
            hash_psx(&pbp_path).unwrap(),
            want,
            "single-disc .pbp mismatch"
        );

        let multi_pbp_path = dir.path().join("multi.pbp");
        std::fs::write(&multi_pbp_path, build_synthetic_pbp(&raw_bin, true)).unwrap();
        assert_eq!(
            hash_psx(&multi_pbp_path).unwrap(),
            want,
            "multi-disc .pbp mismatch"
        );

        // 5. .chd v5 with compressed `cdzl` hunks and Huffman-compressed map
        let chd_path = dir.path().join("game.chd");
        std::fs::write(&chd_path, build_synthetic_chd_v5(&raw_bin)).unwrap();
        assert_eq!(hash_psx(&chd_path).unwrap(), want, ".chd v5 mismatch");
    }

    #[test]
    fn psx_hash_preserves_mixed_case_and_subdirectory_verbatim_and_matches_rcheevos_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let payload = vec![0xABu8; 3072];
        let exe = build_psx_exe(&payload);

        // Mixed-case BOOT filename (e.g. Gex: Enter the Gecko's `Slus_005.98`):
        // ISO9660 lookup is case-insensitive, while MD5 hashes the exact case
        // from SYSTEM.CNF (`Slus_005.98`, never uppercased `SLUS_005.98`).
        let mixed_cnf = b"BOOT=cdrom:\\Slus_005.98;1\r\nTCB=4\r\nEVENT=10\r\nSTACK=801FFFF0\r\n";
        let mixed_iso = build_synthetic_iso(Some(mixed_cnf), None, "SLUS_005.98", &exe);
        let mixed_path = dir.path().join("mixed.iso");
        std::fs::write(&mixed_path, &mixed_iso).unwrap();
        let mixed_hash = hash_psx(&mixed_path).unwrap();
        assert_eq!(mixed_hash, expected_psx_md5("Slus_005.98", &exe));
        assert_ne!(mixed_hash, expected_psx_md5("SLUS_005.98", &exe));

        // Subdirectory boot path in SYSTEM.CNF: must hash the verbatim relative
        // path (`BIN\SLUS_001.23`), not just the trailing filename.
        let sub_cnf = b"BOOT2 = cdrom0:\\IGNORED;1\nBOOT = cdrom:\\BIN\\SLUS_001.23;1\n";
        let sub_iso = build_synthetic_iso(Some(sub_cnf), Some("BIN"), "SLUS_001.23", &exe);
        let sub_path = dir.path().join("subdir.iso");
        std::fs::write(&sub_path, &sub_iso).unwrap();
        let sub_hash = hash_psx(&sub_path).unwrap();
        assert_eq!(sub_hash, expected_psx_md5("BIN\\SLUS_001.23", &exe));
        assert_ne!(sub_hash, expected_psx_md5("SLUS_001.23", &exe));

        // Non-PS-X-EX header magic falls back to the ISO9660 file size instead
        // of returning an error.
        let non_magic_bytes: Vec<u8> = (0..2500u32).map(|i| ((i * 13 + 5) & 0xFF) as u8).collect();
        let non_magic_cnf = b"BOOT = cdrom:\\CUSTOM.BIN;1\r\n";
        let non_magic_iso =
            build_synthetic_iso(Some(non_magic_cnf), None, "CUSTOM.BIN", &non_magic_bytes);
        let non_magic_path = dir.path().join("nonmagic.iso");
        std::fs::write(&non_magic_path, &non_magic_iso).unwrap();
        assert_eq!(
            hash_psx(&non_magic_path).unwrap(),
            expected_psx_md5("CUSTOM.BIN", &non_magic_bytes)
        );

        // Missing SYSTEM.CNF falls back to PSX.EXE in root.
        let fallback_iso = build_synthetic_iso(None, None, "PSX.EXE", &exe);
        let fallback_path = dir.path().join("fallback.iso");
        std::fs::write(&fallback_path, &fallback_iso).unwrap();
        assert_eq!(
            hash_psx(&fallback_path).unwrap(),
            expected_psx_md5("PSX.EXE", &exe)
        );

        // SYSTEM.CNF pointing to a missing BOOT target falls back to PSX.EXE.
        let missing_target_cnf = b"BOOT = cdrom:\\DOES_NOT.EXI;1\r\n";
        let missing_target_iso =
            build_synthetic_iso(Some(missing_target_cnf), None, "PSX.EXE", &exe);
        let missing_target_path = dir.path().join("missing-target.iso");
        std::fs::write(&missing_target_path, &missing_target_iso).unwrap();
        assert_eq!(
            hash_psx(&missing_target_path).unwrap(),
            expected_psx_md5("PSX.EXE", &exe)
        );
    }

    #[test]
    fn psx_hash_reads_chd_v5_cdlz_with_real_lzma1_and_self_hunk_map() {
        let dir = tempfile::tempdir().unwrap();
        // Real liblzma (lc=3, lp=0, pb=2) compressed 8-frame MODE2/2352 hunk
        // containing LBA 16..23 (PVD, root dir, SYSTEM.CNF -> SLPM_860.01, PS-X EXE).
        let cdlz_base_hex =
            "00006cfe9f0ab429bdeabb5aad0fffa4ca4b95dc3b4aed7c5f3d1e68933a6a6c19fcc7d5\
             6663100bdb370770b61667813bea3c6801f28f07129fc46f7c0bbbe5a661699557ce22dc\
             a958035c8cf1d078a199729c8c9b6b39f61fd151f515197fcdab6a7a7c7cc863ed76bceb\
             704f95558cf323a587f976af2b04f312f0e0f0d6be2cf7fb03a4e89f35dd71daf2d3f1ae\
             6e2a7cb0d53e8b92b182fc00217acf1db8e34785bb2a8c07c0f26f04081513f566ae7516\
             2d9e0435ee63e6b3c00719bd5191ea90489e8a2451ef6300525e090a7d958fb9fd05a0b2\
             2cac0b8d6ec0d8574c322d8578f381eced9ec81d1810052f38658fe1064ad3bddbc98d7a\
             cfac5a892d77891a0a436b537e801c4294e50a345b6a8f6bf7d36d99c3369a240d021200\
             9cf650f347fe79333e65b5f7963f4ac5ebe410c68a8f00ed77929a947f555dde0c588988\
             745d3fcb08cea164b35c7734731392996bc7072455c5627bc70651ee2d74389a4afdc6c0\
             5b7fcb22ac04725e1d383bcdc651b638f62070f1d7748ec7048883c9f5a87c54a01513df\
             e77767c54d0a39dab220da1b85e621683d7ad327f05cb08a85a7486b9887ae59ffffb91b\
             247f";
        let cdlz_base: Vec<u8> = (0..cdlz_base_hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&cdlz_base_hex[i..i + 2], 16).unwrap())
            .collect();
        let sub_comp = encode_deflate_stored(&[0u8; 8 * 96]);
        let mut hunk2 = Vec::new();
        hunk2.push(0xFF); // ECC stripped on all 8 frames
        hunk2.extend_from_slice(&(cdlz_base.len() as u16).to_be_bytes());
        hunk2.extend_from_slice(&cdlz_base);
        hunk2.extend_from_slice(&sub_comp);

        let hunk_bytes = 8 * CD_FRAME_BYTES;
        let hunk0_raw = vec![0u8; hunk_bytes];
        let total_frames = 24u32;
        let logical_bytes = (3 * hunk_bytes) as u64;

        let header_len = 124usize;
        let meta_offset = header_len as u64;
        let meta_str = format!(
            "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:{total_frames} PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0"
        );
        let meta_len = meta_str.len();
        let map_offset = meta_offset + 16 + meta_len as u64;

        // Compressed v5 map using 3 symbols:
        //   sym 0 (cdlz) -> len 1 (code `1`)
        //   sym 4 (NONE) -> len 2 (code `00`)
        //   sym 5 (SELF) -> len 2 (code `01`)
        // Hunk 0 = NONE (4), Hunk 1 = SELF (5 -> 0), Hunk 2 = cdlz (0).
        let length_bits = 16u32;
        let self_bits = 8u32;
        let mut bw = MsbBitWriter::new();
        for sym in 0..16 {
            let bits = match sym {
                0 => 1,
                4 | 5 => 2,
                _ => 0,
            };
            if bits == 1 {
                bw.write(1, 4);
                bw.write(1, 4);
            } else {
                bw.write(bits, 4);
            }
        }
        // Pass 1: types for hunks 0, 1, 2.
        bw.write(0b00, 2); // hunk 0 = NONE
        bw.write(0b01, 2); // hunk 1 = SELF
        bw.write(0b1, 1); // hunk 2 = cdlz (type 0)
                          // Pass 2: per-hunk params.
        bw.write(0xAAAA, 16); // hunk 0 NONE crc
        bw.write(0, self_bits); // hunk 1 SELF -> hunk 0
        bw.write(hunk2.len() as u32, length_bits); // hunk 2 cdlz length
        bw.write(0xBBBB, 16); // hunk 2 cdlz crc
        let map_bits = bw.finish();
        let first_offs = map_offset + 16 + map_bits.len() as u64;

        let mut chd = vec![0u8; header_len];
        chd[0..8].copy_from_slice(b"MComprHD");
        chd[8..12].copy_from_slice(&(header_len as u32).to_be_bytes());
        chd[12..16].copy_from_slice(&5u32.to_be_bytes());
        chd[16..20].copy_from_slice(b"cdlz");
        chd[20..24].copy_from_slice(b"cdzl");
        chd[32..40].copy_from_slice(&logical_bytes.to_be_bytes());
        chd[40..48].copy_from_slice(&map_offset.to_be_bytes());
        chd[48..56].copy_from_slice(&meta_offset.to_be_bytes());
        chd[56..60].copy_from_slice(&(hunk_bytes as u32).to_be_bytes());
        chd[60..64].copy_from_slice(&(CD_FRAME_BYTES as u32).to_be_bytes());

        chd.extend_from_slice(b"CHT2");
        chd.push(0x01);
        chd.push(((meta_len >> 16) & 0xFF) as u8);
        chd.push(((meta_len >> 8) & 0xFF) as u8);
        chd.push((meta_len & 0xFF) as u8);
        chd.extend_from_slice(&0u64.to_be_bytes());
        chd.extend_from_slice(meta_str.as_bytes());

        chd.extend_from_slice(&(map_bits.len() as u32).to_be_bytes());
        chd.push(((first_offs >> 40) & 0xFF) as u8);
        chd.push(((first_offs >> 32) & 0xFF) as u8);
        chd.push(((first_offs >> 24) & 0xFF) as u8);
        chd.push(((first_offs >> 16) & 0xFF) as u8);
        chd.push(((first_offs >> 8) & 0xFF) as u8);
        chd.push((first_offs & 0xFF) as u8);
        chd.extend_from_slice(&0u16.to_be_bytes());
        chd.push(length_bits as u8);
        chd.push(self_bits as u8);
        chd.push(8);
        chd.push(0);
        chd.extend_from_slice(&map_bits);
        chd.extend_from_slice(&hunk0_raw);
        chd.extend_from_slice(&hunk2);

        let path = dir.path().join("cdlz.chd");
        std::fs::write(&path, &chd).unwrap();
        assert_eq!(hash_psx(&path).unwrap(), "55ee4bd9d3e2f3bf69bdc8b17e846447");

        // Extensionless path (as Android /proc/self/fd/<fd> provides) sniffs magic bytes.
        let fd_like = dir.path().join("42");
        std::fs::write(&fd_like, &chd).unwrap();
        assert_eq!(
            hash_psx(&fd_like).unwrap(),
            "55ee4bd9d3e2f3bf69bdc8b17e846447"
        );
    }

    #[test]
    fn psx_hash_reads_bom_and_tab_indented_cue_sheets() {
        let dir = tempfile::tempdir().unwrap();
        let exe = build_psx_exe(&vec![0x77u8; 4096]);
        let cnf = b"BOOT = cdrom:\\SLUS_012.34;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFFF0\r\n";
        let iso = build_synthetic_iso(Some(cnf), None, "SLUS_012.34", &exe);
        let raw = iso_to_mode2_2352(&iso);
        let want = expected_psx_md5("SLUS_012.34", &exe);

        std::fs::write(dir.path().join("Disc 1.bin"), &raw).unwrap();

        // UTF-8 BOM on line 0 + tabs after FILE, TRACK, and INDEX.
        let cue_bom_tabs = "\u{feff}FILE\t\"Disc 1.bin\"\tBINARY\r\n\tTRACK\t01\tMODE2/2352\r\n\t\tINDEX\t01\t00:00:00\r\n";
        let cue_path = dir.path().join("Disc 1.cue");
        std::fs::write(&cue_path, cue_bom_tabs.as_bytes()).unwrap();
        assert_eq!(hash_psx(&cue_path).unwrap(), want);

        // Unquoted filename with tab separator + lowercase keywords.
        std::fs::write(dir.path().join("disc1.bin"), &raw).unwrap();
        let cue_unquoted =
            "\u{feff}file\tdisc1.bin\tBINARY\n\ttrack\t01\tmode2/2352\n\t\tindex\t01\t00:00:00\n";
        let cue_unquoted_path = dir.path().join("disc1.cue");
        std::fs::write(&cue_unquoted_path, cue_unquoted.as_bytes()).unwrap();
        assert_eq!(hash_psx(&cue_unquoted_path).unwrap(), want);
    }
}
