//! Opening a game: the core loaded with its ROM, save, state and options,
//! solo or linked.
use super::*;

/// Recognized PlayStation 1 BIOS filenames in storage/BIOS/ (512 KiB each).
pub(crate) const PSX_BIOS_FILES: [&str; 5] = [
    "scph5501.bin", "scph5500.bin", "scph5502.bin", "scph1001.bin", "psxonpsp660.bin",
];

/// Returns true when at least one recognized PS1 BIOS file is staged in `bios`.
pub(crate) fn psx_bios_present(bios: &Path) -> bool {
    PSX_BIOS_FILES.iter().any(|name| bios.join(name).is_file())
}

/// Core options applied to SwanStation before `retro_load_game` (authentic
/// BIOS boot intro instead of Android's Fast Boot default, threaded Software
/// GPU for RetroAchievements and CRT shaders, threaded CD-ROM with 8-sector
/// readahead and authentic 1x seek/read timing so streaming games and BIOS
/// intros stay in sync, Libretro Memory Card 1 for .srm saves, DualShock
/// with digital D-pad + rumble, ARM64 recompiler with LUT fastmem).
pub(crate) const SWANSTATION_OPTIONS: [(&str, &str); 16] = [
    ("swanstation_BIOS_PatchFastBoot", "false"),
    ("swanstation_GPU_Renderer", "Software"),
    ("swanstation_GPU_UseThread", "true"),
    ("swanstation_GPU_ResolutionScale", "1"),
    ("swanstation_GPU_TrueColor", "false"),
    ("swanstation_CDROM_ReadThread", "true"),
    ("swanstation_CDROM_ReadaheadSectors", "8"),
    ("swanstation_CDROM_SeekSpeedup", "1"),
    ("swanstation_CDROM_ReadSpeedup", "1"),
    ("swanstation_MemoryCards_Card1Type", "Libretro"),
    ("swanstation_MemoryCards_Card2Type", "None"),
    ("swanstation_Controller1_ForceAnalog", "false"),
    ("swanstation_Controller1_AnalogDPadInDigitalMode", "true"),
    ("swanstation_Controller1_VibrationBias", "8"),
    ("swanstation_CPU_ExecutionMode", "Recompiler"),
    ("swanstation_CPU_FastmemMode", "LUT"),
];

/// Core options applied to PCSX ReARMed before `retro_init` (BIOS discovery
/// runs in `retro_init`) and `retro_load_game`: real BIOS with authentic Sony
/// boot intro (`enabled_no_pcsx`, without the PCSX ad string), ARM64 Ari64
/// dynamic recompiler, threaded NEON software GPU at native 1x resolution
/// with dithering and fast RGB565 output, authentic 1x CD-ROM speed with
/// 12-sector async readahead, Libretro Memory Card 1 (.srm) only, DualShock
/// vibration, and Gaussian SPU interpolation with reverb.
pub(crate) const PCSX_REARMED_OPTIONS: [(&str, &str); 23] = [
    ("pcsx_rearmed_region", "auto"),
    ("pcsx_rearmed_bios", "auto"),
    ("pcsx_rearmed_show_bios_bootlogo", "enabled_no_pcsx"),
    ("pcsx_rearmed_drc", "enabled"),
    ("pcsx_rearmed_drc_thread", "auto"),
    ("pcsx_rearmed_gpu_thread_rendering", "auto"),
    ("pcsx_rearmed_neon_enhancement_enable", "disabled"),
    ("pcsx_rearmed_neon_interlace_enable_v2", "auto"),
    ("pcsx_rearmed_dithering", "enabled"),
    ("pcsx_rearmed_rgb32_output", "disabled"),
    ("pcsx_rearmed_frameskip_type", "disabled"),
    ("pcsx_rearmed_cd_readahead", "12"),
    ("pcsx_rearmed_cd_turbo", "disabled"),
    ("pcsx_rearmed_memcard1", "libretro"),
    ("pcsx_rearmed_memcard2", "none"),
    ("pcsx_rearmed_vibration", "enabled"),
    ("pcsx_rearmed_analog_axis_modifier", "square"),
    ("pcsx_rearmed_analog_combo", "disabled"),
    ("pcsx_rearmed_spu_reverb", "enabled"),
    ("pcsx_rearmed_spu_interpolation", "gaussian"),
    ("pcsx_rearmed_nocdaudio", "enabled"),
    ("pcsx_rearmed_noxadecoding", "enabled"),
    ("pcsx_rearmed_display_info", "disabled"),
];

/// Cache identifier extracted from a staged ROM path: single-file carts use
/// `rom-cache/<hex>.<ext>`, while multi-file PSX sets stage into
/// `rom-cache/<hex>/<name>.m3u` or `.cue`. Check the parent directory first
/// for PSX so games with hex-looking filenames (e.g. `D.m3u`, `007.cue`,
/// `Ace.cue`) still resolve to `<hex>` instead of their filename stem.
pub(crate) fn cache_id_from_rom_path<'a>(rom: &'a Path, platform: Platform) -> Option<&'a str> {
    let is_hex = |v: &str| !v.is_empty() && v.bytes().all(|c| c.is_ascii_hexdigit());
    let from_parent = (platform == Platform::Psx)
        .then(|| rom.parent().and_then(|p| p.file_name()).and_then(|v| v.to_str()))
        .flatten()
        .filter(|v| is_hex(v));
    from_parent.or_else(|| rom.file_stem().and_then(|v| v.to_str()).filter(|v| is_hex(v)))
}

impl GameSession {
    pub fn open(rom: &Path, core_file: &Path, storage: &Path,
                which: Core, platform: Platform, resume_state: bool,
                rom_stem: &str, gb_palette: Option<&str>,
                colour_correction: bool,
                achievements: Option<&slot_achievements::Service>) -> Result<Self, String> {
        Self::open_internal(rom, core_file, storage, which, platform, resume_state,
            rom_stem, gb_palette, colour_correction, achievements, None, "auto", None, None,
            &crate::link::net::PeerBios::Same)
    }

    /// Slot upstream treats GBA Cable/Wireless as a gpSP core option fixed
    /// at ROM load. For link-mode switches, reload the core with the selected
    /// official gpsp_serial option and restore the saved solo timeline.
    pub fn open_gpsp_serial(rom: &Path, core_file: &Path, storage: &Path,
                            rom_stem: &str, colour_correction: bool,
                            achievements: Option<&slot_achievements::Service>,
                            serial: &'static str) -> Result<Self, String> {
        if !matches!(serial, "auto" | "rfu" | "mul_poke" | "mul_aw1" | "mul_aw2") {
            return Err("Unsupported gpSP GBA serial mode".into());
        }
        Self::open_internal(rom, core_file, storage, Core::Gpsp, Platform::Gba,
            true, rom_stem, None, colour_correction, achievements, None, serial, None, None,
            &crate::link::net::PeerBios::Same)
    }

    /// A post-Link solo rebuild must not consume an old RetroArch auto-state,
    /// pre-Link checkpoint or one-shot cross-core guard before the live local
    /// GBA snapshot has been verified and durably promoted.
    pub fn open_gpsp_solo_unresumed(rom: &Path, core_file: &Path, storage: &Path,
                                   rom_stem: &str, colour_correction: bool,
                                   achievements: Option<&slot_achievements::Service>,
                                   serial: &'static str) -> Result<Self, String> {
        if !matches!(serial, "auto" | "rfu" | "mul_poke" | "mul_aw1" | "mul_aw2") {
            return Err("Unsupported gpSP solo serial mode".into());
        }
        Self::open_internal(rom, core_file, storage, Core::Gpsp, Platform::Gba,
            false, rom_stem, None, colour_correction, achievements, None, serial, None, None,
            &crate::link::net::PeerBios::Same)
    }

    /// Reopen a *fresh* two-console mGBA instance (two GBAs, or two Game
    /// Boys). The libretro link options must be set BEFORE retro_load_game;
    /// an existing solo core cannot switch.
    /// Never pass RetroAchievements to this experimental dual-instance session.
    pub fn open_mgba_linked(rom: &Path, core_file: &Path, storage: &Path,
                            platform: Platform, rom_stem: &str,
                            gb_palette: Option<&str>, colour_correction: bool,
                            role: Role, solo_state: &[u8],
                            peer_rom: Option<&Path>,
                            peer_bios: &crate::link::net::PeerBios) -> Result<Self, String> {
        // Fail BEFORE any filesystem writes or a dropped solo core if the
        // source state cannot fit as a valid single-console Link seed.
        crate::link::storage::validate_solo_snapshot(solo_state)?;
        Self::open_internal(rom, core_file, storage, Core::Mgba, platform,
            false, rom_stem, gb_palette, colour_correction, None, Some(role), "auto",
            Some(solo_state), peer_rom, peer_bios)
    }

    /// gpSP requires a NEW libretro instance whose GET_SAVE_DIRECTORY is
    /// private from the moment retro_load_game runs. Merely redirecting
    /// GameSession.save/.rtc on a live solo core does not isolate libretro's
    /// own cached directory pointer or potential core-side battery writes.
    pub fn open_gpsp_linked(rom: &Path, core_file: &Path, storage: &Path,
                            rom_stem: &str, colour_correction: bool,
                            role: Role, solo_state: &[u8],
                            serial: &'static str) -> Result<Self, String> {
        if !matches!(serial, "auto" | "rfu" | "mul_poke" | "mul_aw1" | "mul_aw2") {
            return Err("Unsupported gpSP Link serial mode".into());
        }
        crate::link::storage::validate_solo_snapshot(solo_state)?;
        Self::open_internal(rom, core_file, storage, Core::Gpsp, Platform::Gba,
            false, rom_stem, None, colour_correction, None, Some(role), serial,
            Some(solo_state), None, &crate::link::net::PeerBios::Same)
    }

    pub(super) fn open_internal(rom: &Path, core_file: &Path, storage: &Path,
                     which: Core, platform: Platform, resume_state: bool,
                     rom_stem: &str, gb_palette: Option<&str>,
                     colour_correction: bool,
                     achievements: Option<&slot_achievements::Service>,
                     linked_boot: Option<Role>,
                     gpsp_serial: &'static str,
                     linked_resume: Option<&[u8]>,
                     peer_rom: Option<&Path>,
                     peer_bios: &crate::link::net::PeerBios) -> Result<Self, String> {
        let opening_at = Instant::now();
        // gpSP is GBA-only; mGBA also links two Game Boys.
        if linked_boot.is_some() && ((platform != Platform::Gba && which != Core::Mgba) ||
            resume_state || achievements.is_some()) ||
            (linked_boot.is_some() != linked_resume.is_some()) {
            return Err("Invalid isolated Multiplayer boot configuration".into());
        }
        // The pinned bsnes exposes no game memory, so no achievement can ever
        // trigger: it runs without RetroAchievements and shows none of its
        // notices, as RetroArch with that core (Snes9x keeps them).
        let achievements = achievements.filter(|_| which != Core::Bsnes);
        // PokeDaisy plays with RetroAchievements as mGBA does, in slot.'s
        // softcore (its companion's FLY or PC anywhere would end hardcore).
        if peer_rom.is_some() && (linked_boot.is_none() || which != Core::Mgba) {
            return Err("A remote cartridge is only valid inside mGBA Cable Link".into());
        }
        if let Some(peer) = peer_rom {
            let wanted = if platform == Platform::Gba { "gba" } else { "gb" };
            if !peer.is_file() || peer.extension().and_then(|v|v.to_str()) != Some(wanted)
                || !peer.to_string_lossy().contains("/link-peer-cache/") {
                return Err("Unverified remote ROM cache location".into());
            }
        }
        // The other player's own BIOS (or none) for its GBA in mGBA Cable.
        let peer_bios_option = match peer_bios {
            crate::link::net::PeerBios::Same => None,
            _ if linked_boot.is_none() || which != Core::Mgba || platform != Platform::Gba =>
                return Err("A remote BIOS is only valid inside GBA mGBA Cable Link".into()),
            crate::link::net::PeerBios::BuiltIn => Some("hle".to_owned()),
            crate::link::net::PeerBios::File(path) => {
                let sized = path.metadata().is_ok_and(|m|
                    m.is_file() && m.len() == crate::link::net::GBA_BIOS_SIZE as u64);
                if !sized || !path.to_string_lossy().contains("/link-peer-cache/") {
                    return Err("Unverified remote BIOS cache location".into());
                }
                Some(path.to_str().ok_or("Remote BIOS path is not UTF-8")?.to_owned())
            }
        };
        if !rom.exists() || !core_file.exists() {
            return Err(format!("ROM cache or {} core missing", which.text()));
        }
        let root = storage.join("Saves");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let id = cache_id_from_rom_path(rom, platform)
            .ok_or_else(|| "Unsafe ROM cache file name".to_owned())?;
        // The last eject's big state, written off the screen's thread, first
        // when it is this game's.
        await_state_writes(id);
        // Canonical private layout matches RetroArch's per-core filenames.
        // The opaque ROM URI hash is retained for internal cache / state-ring IDs.
        if rom_stem.is_empty() || rom_stem.chars().count() > 200 ||
            rom_stem == "." || rom_stem == ".." ||
            rom_stem.chars().any(|c| c == '/' || c == '\\' || c.is_control()) {
            return Err("Unsafe ROM save filename".into());
        }
        let solo_core_root = root.join(which.text());
        // Every Link attempt starts from live SOLO progress and gets a
        // unique private save timeline. Existing pre-a6 Multiplayer
        // Host/Join files and every earlier session remain untouched.
        let core_root = if let Some(role) = linked_boot {
            let name = if role == Role::Host { "host" } else { "join" };
            crate::link::storage::fresh_session_for_core(&root, which.text(), id, name)
                .map_err(|e| format!("Cannot allocate private Link session: {e}"))?
        } else { solo_core_root.clone() };
        std::fs::create_dir_all(&core_root).map_err(|e| e.to_string())?;
        // PokeDaisy's in-game save is mGBA's own file (the same emulator);
        // its save states and its companion's settings stay in its folder.
        let battery_root = if which == Core::PokeDaisy && linked_boot.is_none() {
            let mgba = root.join(Core::Mgba.text());
            std::fs::create_dir_all(&mgba).map_err(|e| e.to_string())?;
            mgba
        } else { core_root.clone() };
        let save = battery_root.join(format!("{rom_stem}.srm"));
        let rtc = battery_root.join(format!("{rom_stem}.rtc"));
        if linked_boot.is_some() {
            // Preserve the exact pre-Link solo SRAM/RTC and state identity in
            // the unique private session. Check the original files have not
            // changed before promoting any Link gameplay to SOLO.
            for (ext, target) in [("srm", &save), ("rtc", &rtc)] {
                let source = solo_core_root.join(format!("{rom_stem}.{ext}"));
                crate::link::storage::copy_solo_battery(&source, target)
                    .map_err(|e| format!("Cannot seed private Link {ext}: {e}"))?;
                let baseline = core_root.join(format!("{rom_stem}.prelink.{ext}"));
                crate::link::storage::copy_solo_battery(&source, &baseline)
                    .map_err(|e| format!("Cannot stage Link baseline {ext}: {e}"))?;
            }
            if let Some(snapshot) = linked_resume {
                atomic_write(&core_root.join("prelink.state"), snapshot)
                    .map_err(|e| format!("Cannot stage Link state baseline: {e}"))?;
            }
            // A13r3: compare the generation that SOLO will actually promote,
            // not a stale legacy export abandoned by cross-core migration.
            let ra_name = active_export_filename(&root, id, which)?;
            atomic_write(&core_root.join("prelink.retroarch-export-target.name"),
                ra_name.as_bytes()).map_err(|e|
                format!("Cannot stage Link RetroArch generation identity: {e}"))?;
            let ra_before = root.join(&ra_name);
            log_launch_timing(&format!(
                "Link export generation checkpoint: {}", if ra_name.contains(".gen-") {
                    "protected" } else { "standard" }));
            match std::fs::read(&ra_before) {
                Ok(data) => {
                    if data.is_empty() || data.len() > crate::link::storage::MAX_SOLO_SNAPSHOT {
                        return Err("Existing RetroArch export exceeds Link rollback limit".into());
                    }
                    atomic_write(&core_root.join("prelink.retroarch-export.state.auto"), &data)
                        .map_err(|e| format!("Cannot stage Link RetroArch baseline: {e}"))?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(format!("Cannot inspect Link RetroArch baseline: {e}")),
            }
        }
        // Save states belong to their specific emulator core. Incompatible
        // mGBA/gpSP states must never be deserialized in the other core.
        // Legacy single-core .state files are still readable by mGBA only.
        let state_root = if linked_boot.is_some() { &core_root } else { &root };
        let mut state = state_root.join(format!("{id}.{}.state", which.as_str()));
        let mut retroarch_export = state_root.join(format!("{id}.{}.retroarch-export.state.auto", which.as_str()));
        // A cross-core SRAM import intentionally skips a possibly older
        // save-state. Its next Save & Eject must write a NEW generation,
        // never overwrite the ignored state or its RetroArch auto export.
        let generation_record = root.join(format!("{id}.{}.state-generation.active", which.as_str()));
        let generation_export_guard = root.join(format!("{id}.{}.state-export-protected", which.as_str()));
        let retroarch_import = state_root.join(format!("{id}.{}.retroarch-import.state.auto", which.as_str()));
        let manual_dir = state_root.join("ManualExports");
        std::fs::create_dir_all(&manual_dir).map_err(|e| e.to_string())?;
        let manual_export_prefix = manual_dir.join(format!("{id}.{}", which.as_str()));
        let ring = StateRing::new(
            if linked_boot.is_some() { core_root.as_path() } else { storage },
            platform, which, id);
        // RetroArch's manual states become Polaroids off the launch, on a
        // low-priority thread (beta17.1: four PICO-8 states held Splore
        // back 6 s); Android hands over the ones it brings in afterwards.
        {
            let staged = root.join("ManualImports").join(format!("{id}.{}", which.as_str()));
            let ring_root = if linked_boot.is_some() { core_root.clone() } else { storage.to_path_buf() };
            *MANUAL_ADOPT.lock().unwrap_or_else(|e| e.into_inner()) = linked_boot.is_none()
                .then(|| (ring_root, platform, which, id.to_string(), staged));
            adopt_manual_states_later();
        }
        // mGBA's libretro core looks for gba_bios.bin / gb_bios.bin /
        // gbc_bios.bin in RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY.
        // Keep the user-selected SAF folder external and read-only: Android
        // has already staged only allowed BIOS files into this private folder.
        let bios = storage.join("BIOS");
        std::fs::create_dir_all(&bios).map_err(|e| e.to_string())?;
        // Both Neo Geo cores need a BIOS: neogeo.zip (Geolith's AES can do
        // with aes.zip alone). Say which, rather than "the core refused".
        // Geolith reads its system and region in retro_init, before the
        // options below are set: they go with the core's opening, and its
        // AES BIOS may be neogeo.zip's own.
        let extras = crate::settings::CoreExtras::current();
        let (system_dir, geolith_aes) = if which == Core::Geolith {
            geolith_system_dir(storage, &bios, extras.neogeo_region == 2)
                .map_err(|e| format!("Cannot prepare the Neo Geo BIOS: {e}"))?
        } else { (bios.clone(), false) };
        if platform == Platform::NeoGeo && !bios.join("neogeo.zip").is_file()
            && !(which == Core::Geolith && neogeo_system(extras.neogeo_bios, geolith_aes) == "aes") {
            return Err("Neo Geo needs neogeo.zip (BIOS folder or next to the games)".into());
        }
        if platform == Platform::Psx && !psx_bios_present(&bios) {
            return Err("PlayStation needs a BIOS file (scph5501.bin, scph5500.bin, scph5502.bin, scph1001.bin, or psxonpsp660.bin) in the BIOS folder".into());
        }
        // Gambatte decides on the boot ROM in retro_init, before the
        // options below are set.
        let init_options = match which {
            Core::Gambatte => vec![("gambatte_gb_bootloader".to_string(), "enabled".to_string())],
            Core::Geolith => vec![
                ("geolith_system_type".to_string(), neogeo_system(extras.neogeo_bios, geolith_aes).to_string()),
                ("geolith_region".to_string(), geolith_region(extras.neogeo_region).to_string()),
                ("geolith_palette".to_string(), GEOLITH_PALETTE.to_string()),
            ],
            Core::SwanStation => SWANSTATION_OPTIONS.iter()
                .map(|&(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            Core::PcsxRearmed => PCSX_REARMED_OPTIONS.iter()
                .map(|&(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            _ => Vec::new(),
        };
        // FinalBurn Neo keeps a game's NVRAM (<set>.fs) and memory card
        // (<set>.memcard) in <save directory>/fbneo/, as in RetroArch: that
        // folder is Saves/FinalBurn Neo itself, so they sit beside every
        // other core's save (Share Saves, RomM, backups).
        let save_dir = if which == Core::FbNeo && linked_boot.is_none() {
            fbneo_save_dir(storage, &core_root).unwrap_or_else(|_| core_root.clone())
        } else { core_root.clone() };
        let core_open_at = Instant::now();
        let mut core = LibretroCore::open_with_options(core_file, &system_dir, &save_dir, &init_options)
            .map_err(|e| e.to_string())?;
        let core_open_ms = core_open_at.elapsed().as_millis();
        // Home consoles hand over frames of varying size (SNES hi-res, MD
        // H32/H40): keep each as it is instead of the GBA canvas.
        // PokeDaisy's canvas is the panel's shape at a whole game scale.
        core.set_native_video(!platform.handheld() || which == Core::PokeDaisy);
        // Exact upstream Slot libretro options for colour and Game Boy palettes.
        // Read only the 336-byte header: never read the entire cached ROM.
        // Game Boy carts only: byte 0x143 of a NES, SNES or Mega Drive ROM
        // is game data and once let SELECT+L2/R2 switch "palettes" there.
        let dmg_only = matches!(platform, Platform::Gb | Platform::Gbc) && which != Core::Gpsp
            && std::fs::File::open(rom).and_then(|mut file| {
                let mut header = [0u8; 0x150];
                file.read_exact(&mut header)?;
                Ok(header[0x143] & 0x80 == 0)
            }).unwrap_or(false);
        let palette_live = dmg_only && gb_palette.is_some();
        let solar = solar_cart(rom, which, platform);
        let motion = motion_cart(rom, which, platform);
        slot_retro::sensors::set_light_wanted(false);
        slot_retro::sensors::set_tilt_inverted(platform != Platform::Gba);
        match which {
            Core::Mgba => {
                if let Some(role) = linked_boot {
                    core.set_option("mgba_link", "on");
                    core.set_option("mgba_link_player", if role == Role::Host { "0" } else { "1" });
                    if let Some(path) = peer_rom {
                        core.set_option("mgba_link_peer_rom", path.to_str()
                            .ok_or("Remote ROM path is not UTF-8")?);
                    }
                    // Unset: the other player's GBA uses this console's BIOS
                    // (the two are the same). See scripts/patch-mgba-link-peer-bios.py.
                    if let Some(value) = peer_bios_option.as_deref() {
                        core.set_option("mgba_link_peer_bios", value);
                    }
                } else {
                    core.set_option("mgba_link", "off");
                }
                core.set_option("mgba_use_bios", "ON");
                core.set_option("mgba_skip_bios", "OFF");
                core.set_option("mgba_sgb_borders", "OFF");
                // Drill Dozer's built-in rumble is not Game Boy Player
                // hardware. Keep normal mGBA behavior for all other ROMs.
                let force_gbp = !drill_dozer_mgba_gbp_bypass(rom, which, platform);
                core.set_option("mgba_force_gbp", if force_gbp { "ON" } else { "OFF" });
                if !force_gbp {
                    log_launch_timing("Drill Dozer or GBA Video on mGBA: Game Boy Player OFF");
                }
                if let Some(name) = gb_palette.filter(|_| dmg_only) {
                    core.set_option("mgba_gb_model", "Game Boy");
                    core.set_option("mgba_gb_colors_preset", "0");
                    core.set_option("mgba_gb_colors", name);
                } else {
                    core.set_option("mgba_gb_model", "Autodetect");
                    core.set_option("mgba_gb_colors_preset", "1");
                    core.set_option("mgba_gb_colors", "GBC Dark Green →A");
                }
                core.set_option("mgba_color_correction",
                    if colour_correction { "Auto" } else { "OFF" });
            }
            // PokeDaisy is mGBA 0.10.5 with its companion over it: mGBA's
            // own options as slot. sets them (no Link), then its canvas
            // for this panel with EXPAND, the map out to the screen's edges.
            Core::PokeDaisy => {
                core.set_option("mgba_use_bios", "ON");
                core.set_option("mgba_skip_bios", "OFF");
                core.set_option("mgba_sgb_borders", "OFF");
                if let Some(name) = gb_palette.filter(|_| dmg_only) {
                    core.set_option("mgba_gb_model", "Game Boy");
                    core.set_option("mgba_gb_colors_preset", "0");
                    core.set_option("mgba_gb_colors", name);
                } else {
                    core.set_option("mgba_gb_model", "Autodetect");
                    core.set_option("mgba_gb_colors_preset", "1");
                    core.set_option("mgba_gb_colors", "GBC Dark Green →A");
                }
                core.set_option("mgba_color_correction",
                    if colour_correction { "Auto" } else { "OFF" });
                let (w, h) = crate::runtime::panel_size();
                core.set_option("pokedaisy_panel", &format!("{w}x{h}"));
                // ZOOM, EXPAND or ORIGINAL, as this game was last shown.
                core.set_option("pokedaisy_aspect",
                    &crate::pokedaisy_view::view_for(storage, rom_stem).option());
                // INTRO: the start-up screens in ORIGINAL or EXPAND.
                core.set_option("pokedaisy_intro", crate::pokedaisy_view::intro_option(
                    crate::pokedaisy_view::intro_expands(storage, rom_stem)));
            }
            Core::Gpsp => {
                // Replicate official Slot/fork's core.rs: this option must
                // precede core.load(), and reloading is necessary to switch.
                core.set_option("gpsp_serial", gpsp_serial);
                core.set_option("gpsp_bios", "auto");
                core.set_option("gpsp_boot_mode", "bios");
                core.set_option("gpsp_color_correction",
                    if colour_correction { "enabled" } else { "disabled" });
            }
            Core::Gambatte => {
                // Same choices as mGBA: the GB/GBC boot ROM when the user
                // supplied one, GBC colours for DMG carts unless a Slot
                // palette is picked, and GBC colour correction on request.
                core.set_option("gambatte_gb_hwmode", "Auto");
                core.set_option("gambatte_gb_bootloader", "enabled");
                core.set_option("gambatte_up_down_allowed", "disabled");
                // RetroArch's default. Without a value Gambatte reads 0
                // and rumble carts (Pokémon Pinball) never vibrate.
                core.set_option("gambatte_rumble_level", "10");
                match gb_palette.and_then(crate::gb_core_switch::gambatte_palette) {
                    Some(name) => {
                        core.set_option("gambatte_gb_colorization", "internal");
                        core.set_option("gambatte_gb_internal_palette", name);
                        if let Some(twb64) = gb_palette.and_then(crate::gb_core_switch::gambatte_twb64) {
                            core.set_option("gambatte_gb_palette_twb64_1", twb64);
                        }
                    }
                    None => core.set_option("gambatte_gb_colorization", "GBC"),
                }
                core.set_option("gambatte_gbc_color_correction",
                    if colour_correction { "GBC only" } else { "disabled" });
            }
            // The home console cores run on their own defaults, exactly as
            // RetroArch starts them: region, palette and pads automatic.
            // On a near-square screen the NES hides its overscan lines.
            Core::Fceumm | Core::Nestopia => {
                if let Some(lines) = crate::video_mode::nes_overscan_lines(crate::runtime::panel_size()) {
                    let key = if which == Core::Fceumm { "fceumm" } else { "nestopia" };
                    core.set_option(&format!("{key}_overscan_v_top"), lines);
                    core.set_option(&format!("{key}_overscan_v_bottom"), lines);
                }
            }
            Core::Snes9x => {}
            Core::Bsnes => {
                // States made before 3.2.3 ran the DSP chips at low level (the
                // core's own fallback): keep it, so they still load. RetroArch's
                // default (HLE) is lighter but not state-compatible.
                core.set_option("bsnes_coprocessor_prefer_hle", "OFF");
                // RetroArch's defaults: the core's own fallback blurs the
                // picture (hi-res blending) and applies its hotfixes.
                core.set_option("bsnes_blur_emulation", "OFF");
                core.set_option("bsnes_hotfixes", "OFF");
            }
            Core::GenesisPlusGx => {
                // Sega CD and the lock-on adapters are not carts slot. shows.
                core.set_option("genesis_plus_gx_lock_on", "disabled");
                // Sega boot ROMs are optional. Follow core defaults even when
                // firmware was imported or fetched: avoid Gearsystem's Sonic
                // cold-boot freeze and BIOS mapping on resumed states.
                core.set_option("genesis_plus_gx_bios", "disabled");
            }
            // fake-08 needs no options: its defaults are PICO-8's.
            // An Android game never opens here: Android starts it.
            Core::Picodrive | Core::Fake08 | Core::Android => {}
            // Splore fetches through slot. (cores/pico8real has no HTTP of its own).
            Core::Pico8 => {
                crate::pico8::install_http();
                core.set_option("pico8_boot", if crate::pico8::splore() { "splore" } else { "cart" });
            }
            Core::Gearsystem => {
                core.set_option("gearsystem_bios_gg", "Disabled");
                core.set_option("gearsystem_bios_sms", "Disabled");
            }
            Core::Neopop => {}
            // RetroArch's "auto" gives 48 kHz on this output; slot. answers no
            // target rate, so the core fell back to 44.1 kHz.
            Core::Race => core.set_option("race_audio_samplerate", "48000"),
            // A game held upright is turned on screen, its buttons with it
            // (Beetle Cygne's own Auto mapping); never SELECT to rotate.
            Core::BeetleCygne => {
                core.set_option("wswan_rotate_display", if ws_upright(rom) { "portrait" } else { "landscape" });
                core.set_option("wswan_rotate_keymap", "auto");
                core.set_option("wswan_60hz_mode", if crate::runtime::handheld_core_60hz(75.47) {
                    "enabled"
                } else { "disabled" });
            }
            // A Lynx game held upright is turned on screen, its buttons
            // with it: both cores' own Auto, as RetroArch starts them.
            // SELECT turns the screen by hand in Beetle Lynx's Manual
            // mode only; slot. never maps SELECT for the Lynx.
            // Handy at 60 Hz, as RetroArch starts it, unless the screen
            // itself runs at the Lynx's 75 Hz (left unset, Handy takes 75).
            Core::Handy => {
                core.set_option("handy_rot", "Auto");
                core.set_option("handy_refresh_rate", if crate::runtime::handheld_core_60hz(75.0) {
                    "60"
                } else { "75" });
            }
            Core::BeetleLynx => core.set_option("lynx_rot_screen", "auto"),
            // PokeMini runs on its own defaults, as RetroArch starts it (the
            // cart's rumble on the device), its LCD Filter the player's
            // (Settings > Systems > Pokemon mini), and its LCD drawn at the
            // scale that leaves the screen a whole multiple (KPA: 5x, then
            // x2), else 4x as RetroArch.
            // FinalBurn Neo finds the set's BIOS in neogeo.zip (the game's
            // folder, then system/); a BIOS it lacks falls back to the
            // set's own DIP switch (MVS), as in RetroArch.
            Core::FbNeo => {
                let aes = bios.join("aes.zip").is_file();
                let extras = crate::settings::CoreExtras::current();
                core.set_option("fbneo-neogeo-mode",
                    crate::settings::fbneo_neogeo_mode(extras.neogeo_bios, extras.neogeo_region, aes));
                // Each game its own memory card, as Geolith's (the AES saves
                // its games there).
                core.set_option("fbneo-memcard-mode", "per-game");
                // RetroArch's defaults, which FinalBurn Neo only takes when
                // asked: 4-point sound and FM, 32-bit colours, high scores.
                core.set_option("fbneo-sample-interpolation", "4-point 3rd order");
                core.set_option("fbneo-fm-interpolation", "4-point 3rd order");
                core.set_option("fbneo-allow-depth-32", "enabled");
                core.set_option("fbneo-hiscores", "enabled");
            }
            // Geolith reads aes.zip for the AES, neogeo.zip for the MVS and
            // the Universe BIOS; AES without aes.zip starts on the MVS.
            Core::Geolith => {
                core.set_option("geolith_system_type", neogeo_system(extras.neogeo_bios, geolith_aes));
                core.set_option("geolith_region", geolith_region(extras.neogeo_region));
                core.set_option("geolith_palette", GEOLITH_PALETTE);
            }
            // 224 lines, as the SNES and the NES with their overscan hidden
            // (Siham 2026-11-27).
            Core::BeetlePceFast => {
                core.set_option("pce_fast_initial_scanline", "11");
                core.set_option("pce_fast_last_scanline", "234");
            }
            Core::BeetlePce => {
                core.set_option("pce_initial_scanline", "11");
                core.set_option("pce_last_scanline", "234");
                // No side overscan (the core's own fallback; "auto" would
                // change the frame's width under the PC Engine overlays).
                core.set_option("pce_h_overscan", "disabled");
                // RetroArch's defaults for its sound: the CoreGrafx PSG and
                // the lightest resampler (the core's fallbacks: auto and 3).
                core.set_option("pce_psgrevision", "HuC6280A");
                core.set_option("pce_resamp_quality", "0");
            }
            Core::PokeMini => {
                let scale = crate::video_mode::pokemini_scale(crate::runtime::panel_size());
                core.set_option("pokemini_video_scale", &format!("{scale}x"));
                core.set_option("pokemini_60hz_mode", if crate::runtime::handheld_core_60hz(72.0) {
                    "enabled"
                } else { "disabled" });
                // The cart's rumble at RetroArch's level (left unset: 0, none).
                core.set_option("pokemini_rumble_lv", "10");
            }
            Core::SwanStation => {
                for &(key, value) in &SWANSTATION_OPTIONS {
                    core.set_option(key, value);
                }
            }
            Core::PcsxRearmed => {
                for &(key, value) in &PCSX_REARMED_OPTIONS {
                    core.set_option(key, value);
                }
            }
        }
        // The 3.0 systems' own options from Settings > Systems (sprite
        // limit, language, palettes, the Pokemon mini's LCD).
        for (key, value) in crate::settings::CoreExtras::current().options(platform, which) {
            core.set_option(key, value);
        }
        // rcheevos shares ONE evaluator, protected against cross-console
        // memory reads. GB=4 / GBA=5 / GBC=6 use their own libretro maps.
        // Speculative frames never reach it (including GB/GBC Run-Ahead).
        let console = platform.system().retroachievements;
        // Second-instance Run-Ahead boots its copy from these, solo only.
        // Skip on PS1 cores: multi-megabyte states (SwanStation ~11.5 MB,
        // PCSX ReARMed ~4.25 MB) are too heavy for Run-Ahead.
        let runahead_secondary_spec = (linked_boot.is_none()
            && !matches!(which, Core::SwanStation | Core::PcsxRearmed))
            .then(|| crate::runahead_secondary::Spec {
            core_file: core_file.to_path_buf(),
            system_dir: bios.clone(),
            scratch_dir: storage.join("RunAheadInstance"),
            rom: rom.to_path_buf(),
            options: core.options(),
            primary_id: core.instance_id(),
            native_video: !platform.handheld() || which == Core::PokeDaisy,
        });
        // A system slot. has no RetroAchievements for (PICO-8: 0) is never
        // wrapped. The Neo Geo's sets are RetroAchievements' Arcade ones,
        // made on FinalBurn Neo's memory; Geolith's .neo (rcheevos 12.4
        // hash) reads the same RAM once its words are swapped (slot-retro
        // home_map 27), softcore as everywhere (Siham 2026-11-28).
        let ra_core = console != 27 || matches!(which, Core::FbNeo | Core::Geolith);
        let mut core: Box<dyn RetroCore> = match achievements {
            Some(service) if slot_achievements::supported_console(console) && ra_core =>
                service.wrap_for_console(Box::new(core), console),
            _ => Box::new(core),
        };
        // bsnes keeps its battery itself, named after the ROM file and
        // written to the save directory when the game unloads, as in
        // RetroArch. Hand it the cart under its own name, so the file is
        // Saves/bsnes/<game>.srm like every other core's. Handy (.eeprom),
        // PokeMini (.eep), Beetle NeoPop (.flash) and RACE (.ngf) name
        // theirs the same way, as in RetroArch; fake-08 (.p8d.txt, the
        // game's first cartdata, and .p8key, its id) by slot.'s patch.
        // 3.0-rc1 let NeoPop and RACE name their flash after the cached ROM
        // file: that save becomes the game's own once.
        if linked_boot.is_none() {
            if let (Some(ext), Some(cached)) = (match which {
                Core::Neopop => Some("flash"), Core::Race => Some("ngf"), _ => None,
            }, rom.file_stem().and_then(|s| s.to_str())) {
                let old = core_root.join(format!("{cached}.{ext}"));
                let new = core_root.join(format!("{rom_stem}.{ext}"));
                if cached != rom_stem && old.is_file() && !new.exists() {
                    let _ = std::fs::rename(&old, &new);
                }
            }
        }
        // FinalBurn Neo knows a Neo Geo game by its set's file name
        // (mslug.zip), Geolith names its saves after the file: both get the
        // cart's own name too.
        let alias_at = Instant::now();
        let named_rom = if matches!(which, Core::Bsnes | Core::Handy | Core::PokeMini
                | Core::Neopop | Core::Race | Core::Fake08 | Core::FbNeo | Core::Geolith)
            && linked_boot.is_none() {
            Some(named_rom_alias(storage, rom, rom_stem, which == Core::FbNeo)?)
        } else { None };
        let alias_ms = alias_at.elapsed().as_millis();
        // The player's own PICO-8 plays the game's save: fake-08's with Share
        // Core Saves, else its own (Saves/PICO-8).
        let pico8_saves = (which == Core::Pico8 && linked_boot.is_none() && !crate::pico8::splore())
            .then(|| crate::pico8::SaveBridge::open(
                &root.join(if crate::gb_core_switch::sharing() { Core::Fake08 } else { Core::Pico8 }.text()),
                &core_root.join("pico-8"), rom_stem));
        // A Neo Geo Pocket core reads its flash file as the game loads: the
        // other core's newer one is written its way first (Share Core Saves).
        let carried_flash = platform == Platform::Ngp && linked_boot.is_none()
            && crate::gb_core_switch::sharing() && match
            crate::gb_core_switch::carry_ngp_flash(&root, rom_stem, which, rom) {
            Ok(carried) => carried,
            Err(error) => {
                crate::log_warn(&format!("flash carry from the other core skipped: {error}"));
                false
            }
        };
        let cheat_stage_at = Instant::now();
        // FinalBurn Neo turns <system>/fbneo/cheats/<set>.ini into options
        // as the game loads: the set's cheats are written there first.
        if which == Core::FbNeo {
            let loaded = named_rom.as_deref().unwrap_or(rom);
            if let Some(set) = loaded.file_stem().and_then(|s| s.to_str()) {
                if let Err(error) = crate::cheats::stage_fbneo(&system_dir, set) {
                    crate::log_warn(&format!("FinalBurn Neo cheats not written: {error}"));
                }
            }
        }
        let cheat_stage_ms = cheat_stage_at.elapsed().as_millis();
        let core_load_at = Instant::now();
        core.load(named_rom.as_deref().unwrap_or(rom)).map_err(|e| e.to_string())?;
        if which == Core::FbNeo {
            log_launch_timing(&format!("FBNeo launch: open={core_open_ms}ms, ROM alias={alias_ms}ms, cheats={cheat_stage_ms}ms, load ROM={}ms",
                core_load_at.elapsed().as_millis()));
        }
        let load_ms = opening_at.elapsed().as_millis();
        let restore_started = Instant::now();
        // With Share Saves, a GB/GBC cart switched between mGBA and Gambatte
        // brings its newer battery along; that core's older state must not resume.
        let carried_battery = carried_flash || linked_boot.is_none() && crate::gb_core_switch::sharing() && match
            crate::gb_core_switch::carry_battery_for(&root, rom_stem, which, platform, Some(rom)) {
            Ok(carried) => carried,
            Err(error) => {
                crate::log_warn(&format!("battery carry from the other core skipped: {error}"));
                false
            }
        };
        // Share Core Saves off: a Pokemon game PokeDaisy now plays by default
        // finds the other core's save the first time (carry_first_battery).
        let carried_battery = carried_battery || linked_boot.is_none() && !crate::gb_core_switch::sharing()
            && match crate::gb_core_switch::carry_first_battery(&root, rom_stem, which, platform) {
            Ok(carried) => carried,
            Err(error) => {
                crate::log_warn(&format!("battery carry to PokeDaisy skipped: {error}"));
                false
            }
        };
        if carried_battery {
            log_launch_timing(&format!(
                "{}: newer battery from the other GB core, save state not resumed", which.text()));
        }
        let ram = std::fs::read(&save).or_else(|err| {
            if linked_boot.is_none() && err.kind() == std::io::ErrorKind::NotFound {
                // Migrate the pre-0.0.7 hashed cache non-destructively.
                std::fs::read(root.join(format!("{id}.{}.srm", which.as_str())))
                    .or_else(|_| {
                        if which == Core::Mgba {
                            std::fs::read(root.join(format!("{id}.srm")))
                        } else { Err(err) }
                    })
            } else { Err(err) }
        });
        // What the launch line says came back, for a save that "didn't load".
        let mut sram_note = String::from("none");
        let mut state_note = String::from(if resume_state { "none" } else { "off" });
        let mut resume_refused = false;
        if let Ok(ram) = ram {
            sram_note = format!("{} bytes", ram.len());
            if let Err(error) = core.load_save_ram(&ram) {
                // Never continue with blank RAM and subsequently export it
                // over a verified shared save from the OTHER emulator.
                let marker = root.join(format!("{id}.{}.skip-resume.once", which.as_str()));
                if linked_boot.is_some() || marker.is_file() {
                    // A fresh Link session must never continue with blank
                    // battery data when the exact solo SRAM copy was refused.
                    // Abandon this isolated attempt and restore the solo core.
                    return Err(format!("Core rejected required GBA SRAM; originals preserved: {error}"));
                }
                crate::log_warn(&format!("SRAM restore skipped: {error}"));
                sram_note = format!("refused ({error})");
            }
        }
        if let Ok(bytes) = std::fs::read(&rtc) {
            if let Err(error) = core.load_rtc(&bytes) {
                crate::log_warn(&format!("RTC restore skipped: {error}"));
                sram_note.push_str(&format!(", RTC refused ({error})"));
            } else {
                sram_note.push_str(", RTC");
            }
        }
        // Both Link cores start from this player's exact live SOLO snapshot
        // and private SRAM/RTC. mGBA wraps it as a two-GBA SLK1 container;
        // gpSP restores the original single-GBA state in a NEW sandboxed
        // core with the desired serial mode already set before ROM load.
        // Neither may silently restart at the title screen on a bad state.
        if let Some(solo) = linked_resume {
            if which == Core::Mgba {
                // Another cartridge or another BIOS: this console's state
                // fits only its own GBA. The other player's GBA starts fresh
                // and receives that player's own state in the exchange.
                let own_half_only = peer_rom.is_some() || peer_bios_option.is_some();
                let combined = if own_half_only {
                    let fresh = core.serialize().map_err(|e|
                        format!("Cannot capture the fresh Link pair: {e}"))?;
                    let player = if linked_boot == Some(Role::Host) { 0 } else { 1 };
                    crate::link::state::with_local_player(&fresh, player, solo)
                        .ok_or("Cannot restore own state without modifying peer cartridge")?
                } else { crate::link::state::pair(solo) };
                core.unserialize(&combined).map_err(|error|
                    format!("Cannot restore live solo game into Link engine: {error}"))?;
                let verified = core.serialize().map_err(|error|
                    format!("Cannot verify new SLK1 link session: {error}"))?;
                if !crate::link::state::is_pair(&verified) {
                    return Err("mGBA Link restored without two-GBA SLK1 state".into());
                }
                log_launch_timing(if own_half_only {
                    "mGBA Link: distinct ROMs or BIOS, own solo state only; private peer kept fresh"
                } else {
                    "mGBA Link: loaded live solo progress into isolated SLK1 pair"
                });
            } else {
                core.unserialize(solo).map_err(|error|
                    format!("Cannot restore live gpSP progress into private Link core: {error}"))?;
                let verified = core.serialize().map_err(|error|
                    format!("Cannot verify private gpSP Link restore: {error}"))?;
                crate::link::storage::validate_solo_snapshot(&verified)?;
                log_launch_timing("gpSP Link: loaded solo progress into private libretro save directory");
            }
        }
        // Switching GBA emulation cores can import a newer battery save from
        // the other core. A stale same-core .state.auto would roll progress
        // backwards despite correct SRAM syncing. Kotlin stages a one-shot
        // marker ONLY when the imported save comes from the other core.
        let skip_resume_marker = root.join(format!("{id}.{}.skip-resume.once", which.as_str()));
        // The same guard after a session that saved in-game but ejected
        // without a state: the old auto-state is older than the battery.
        let stale_state = root.join(format!("{id}.{}.state-stale.once", which.as_str()));
        // Link sessions never consume a pending solo mGBA/gpSP
        // cross-core guard; it belongs exclusively to solo resume.
        // mGBA and PokeDaisy run one battery: the other one saved since
        // this core's states were made, so they are older than the save.
        let shares_battery = linked_boot.is_none() && Core::pokedaisy_system(platform)
            && matches!(which, Core::Mgba | Core::PokeDaisy);
        if shares_battery {
            if crate::gb_core_switch::battery_changed_hands(&save, which) && !stale_state.exists() {
                atomic_write(&stale_state, &[1])
                    .map_err(|e| format!("Cannot set aside the older save states: {e}"))?;
                log_launch_timing(&format!(
                    "{}: the save changed under the other core, its states not resumed", which.text()));
            }
            if let Err(error) = crate::gb_core_switch::mark_battery_holder(&save, which) {
                crate::log_warn(&format!("battery holder not noted: {error}"));
            }
        }
        let cross_core_import = linked_boot.is_none()
            && (skip_resume_marker.exists() || stale_state.exists());
        if cross_core_import {
            use std::time::{SystemTime, UNIX_EPOCH};
            let nonce = SystemTime::now().duration_since(UNIX_EPOCH)
                .map_err(|e| format!("Invalid system clock for state generation: {e}"))?
                .as_nanos();
            let key = format!("{id}.{}.gen-{nonce}", which.as_str());
            state = root.join(format!("{key}.state"));
            retroarch_export = root.join(format!("{key}.retroarch-export.state.auto"));
            // Fail closed BEFORE consuming the legacy one-shot guard: if
            // storage is unavailable the user cannot accidentally overwrite
            // old states or resume the wrong historical timeline.
            atomic_write(&generation_export_guard, b"preserve previous auto-state")
                .map_err(|e| format!("Cannot guard existing RetroArch states: {e}"))?;
            atomic_write(&generation_record, key.as_bytes())
                .map_err(|e| format!("Cannot record protected save-state generation: {e}"))?;
            for marker in [&skip_resume_marker, &stale_state] {
                if marker.exists() {
                    std::fs::remove_file(marker)
                        .map_err(|e| format!("Cannot clear cross-core resume guard: {e}"))?;
                }
            }
            log_launch_timing("Cross-core SRAM selected: new immutable state generation; old auto states protected");
        } else if linked_boot.is_none() {
            if let Some(key) = active_state_generation(&root, id, which)? {
                state = root.join(format!("{key}.state"));
                retroarch_export = root.join(format!("{key}.retroarch-export.state.auto"));
            }
        }
        let gambatte_legacy_export = which == Core::Gambatte && std::fs::read(&retroarch_import)
            .ok().and_then(|bytes| retroarch_state::decode(&bytes).ok())
            .is_some_and(|raw| crate::gambatte_state::lacks_sachen(&raw));
        if resume_state && (cross_core_import || carried_battery) {
            state_note = String::from("set aside, the save is newer");
        }
        if resume_state && linked_boot.is_none() && !cross_core_import && !carried_battery {
            // Prefer a successfully decoded RetroArch auto state, then the
            // Slot private state. A compressed/unrecognized external file is
            // kept intact and is NEVER interpreted as raw emulator memory.
            let external = std::fs::read(&retroarch_import)
                .ok().and_then(|bytes| match retroarch_state::decode(&bytes) {
                    // An older RetroArch Gambatte's state gets today's layout.
                    Ok(raw) if gambatte_legacy_export =>
                        Some(crate::gambatte_state::add_sachen(&raw).unwrap_or(raw)),
                    Ok(raw) => Some(raw),
                    Err(error) => {
                        crate::log_warn(&format!("external {} savestate skipped: {error}", which.text()));
                        None
                    }
                });
            let local = || std::fs::read(&state).or_else(|err| {
                if which == Core::Mgba && err.kind() == std::io::ErrorKind::NotFound {
                    std::fs::read(root.join(format!("{id}.state")))
                } else {
                    Err(err)
                }
            }).ok();
            // Re-entering solo after mGBA Link must resume the *fresh*
            // solo snapshot preserved before switching cores. Older
            // RetroArch imports must not silently roll back that timeline.
            let marker = state.with_extension("prefer-solo-after-link.once");
            let prefer_private = marker.is_file();
            let from_retroarch = external.is_some();
            let (chosen, used_private) = if state != root.join(format!("{id}.{}.state", which.as_str()))
                && generation_export_guard.is_file() {
                // A state deliberately skipped during SharedGBA migration
                // cannot reappear through an old external RetroArch auto.
                // Android lifts the guard once that old auto-state is backed
                // up and the generation's own state has reached RetroArch.
                (std::fs::read(&state).ok(), false)
            } else if prefer_private {
                match local() {
                    Some(bytes) => (Some(bytes), true),
                    None => (external, false),
                }
            } else { (external.or_else(local), false) };
            let source = if from_retroarch && !used_private { "RetroArch" } else { "slot." };
            if let Some(bytes) = chosen {
                // Keep all other cores' existing resume policy. FBNeo's raw
                // scan has no self-describing layout and may partially mutate
                // the freshly loaded game before refusing an older state.
                if which == Core::FbNeo {
                    let fresh = core.serialize().unwrap_or_else(|e| {
                        crate::log_warn(&format!("Cannot verify FBNeo state size: {e}"));
                        Vec::new()
                    });
                    log_launch_timing(&format!("FBNeo resume: incoming {} bytes, expected {} bytes",
                        bytes.len(), fresh.len()));
                    if !fbneo_resume_size_matches(&fresh, &bytes) {
                        let key = protect_rejected_fbneo_state(&root, id, &bytes)?;
                        state = root.join(format!("{key}.state"));
                        retroarch_export = root.join(format!("{key}.retroarch-export.state.auto"));
                        resume_refused = true;
                        state_note = format!("{source}'s refused ({} bytes; expected {})", bytes.len(), fresh.len());
                        crate::log_warn("FBNeo state size mismatch; original preserved, no memory restored");
                    } else {
                        // FBNeo writes these files when its core unloads.
                        // Preserve the on-disk battery and memory card before
                        // attempting a restore, so a failed scan cannot replace
                        // them during the clean reload.
                        let persistent = ["fs", "memcard"].into_iter().map(|ext| {
                            let path = save_dir.join("fbneo").join(format!("{rom_stem}.{ext}"));
                            let bytes = match std::fs::read(&path) {
                                Ok(bytes) => Some(bytes),
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                                Err(e) => return Err(format!("Cannot protect FBNeo save: {e}")),
                            };
                            Ok((path, bytes))
                        }).collect::<Result<Vec<_>, String>>()?;
                        match core.unserialize(&bytes) {
                            Ok(()) => state_note = format!("{source}'s, {} bytes", bytes.len()),
                            Err(error) => {
                                protect_rejected_fbneo_state(&root, id, &bytes)?;
                                crate::log_warn(&format!("FBNeo resume refused; reopening clean: {error}"));
                                // Best effort to restore the known fresh core
                                // before its destructor; never run it again.
                                let _ = core.unserialize(&fresh);
                                drop(core);
                                for (path, data) in persistent {
                                    match data {
                                        Some(bytes) => atomic_write(&path, &bytes).map_err(|e| e.to_string())?,
                                        None => match std::fs::remove_file(&path) {
                                            Ok(()) => (),
                                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                                            Err(e) => return Err(e.to_string()),
                                        },
                                    }
                                }
                                let mut session = Self::open_internal(rom, core_file, storage, which,
                                    platform, false, rom_stem, gb_palette, colour_correction, achievements,
                                    linked_boot, gpsp_serial, linked_resume, peer_rom, peer_bios)?;
                                session.resume_refused = true;
                                return Ok(session);
                            }
                        }
                    }
                } else { match core.unserialize(&bytes) {
                    Ok(()) if used_private => {
                        std::fs::remove_file(&marker).map_err(|e|
                            format!("Cannot clear one-shot solo-state guard: {e}"))?;
                        state_note = format!("slot.'s, {} bytes", bytes.len());
                    }
                    Ok(()) => state_note = format!("{source}'s, {} bytes", bytes.len()),
                    Err(error) => {
                        crate::log_warn(&format!("{} state resume skipped: {error}", which.text()));
                        state_note = format!("{source}'s refused ({error}, {} bytes)", bytes.len());
                    }
                } }
            }
        }
        log_launch_timing(&format!(
            "Core init + ROM: {load_ms}ms, SRAM/RTC/state restore: {}ms, resume={resume_state}, total: {}ms; \
             {}: save {sram_note}; state {state_note}",
            restore_started.elapsed().as_millis(), opening_at.elapsed().as_millis(), which.text()
        ));
        let sample_rate = core.av_info().sample_rate.round() as i32;
        let fps = core.av_info().fps.clamp(30.0, 120.0);
        let flash_guard = mgba_flash_runahead_guard(rom, which, platform);
        let sma4_guard = sma4_runahead_guard(rom, platform);
        if flash_guard && linked_boot.is_none() {
            log_launch_timing("mGBA Flash safety: Run-Ahead OFF for Pokemon Gen III, including after End Link; gpSP unchanged");
        }
        if sma4_guard {
            log_launch_timing("Super Mario Advance 4: Run-Ahead OFF for mGBA/gpSP to protect SRAM");
        }
        // A worker only owns immutable copies of SOLO battery files. Private
        // Link sessions retain their existing synchronous checkpointing.
        // Thread startup failure safely falls back to the old GL writes.
        let battery_writer = if linked_boot.is_none() {
            match BatteryWriter::spawn() {
                Ok(worker) => Some(worker),
                Err(error) => {
                    log_launch_timing(&format!(
                        "F7 async battery unavailable; using synchronous writes: {error}"));
                    None
                }
            }
        } else { None };
        let opening_battery = core.save_ram_verified().ok().flatten().map(|ram| battery_hash(&ram));
        let mut session = Self {
            resume_refused,
            stale_state: linked_boot.is_none().then_some(stale_state), opening_battery,
            core, link: None, game_link: None, link_touched: false, home_netplay: None,
            link_peer_bios: peer_bios_option.is_some(), linked_boot, gpsp_serial,
            rom_path: rom.to_path_buf(), rom_stem: rom_stem.to_owned(),
            save, rtc, manual_export_prefix, state, retroarch_export,
            gambatte_legacy_export, ring,
            rewind: RewindThread::spawn(REWIND_BYTES), rewind_frames: 0,
            frame_count: 0, palette_live, core_kind: which, core_runahead: 0,
            full_pad: matches!(platform, Platform::Snes | Platform::Md | Platform::Ws | Platform::NeoGeo | Platform::Psx),
            upright: which == Core::BeetleCygne && ws_upright(rom),
            square_listed: crate::square_games::listed(platform, rom),
            colour: colour_cart(platform, rom),
            // The Game Gear, Neo Geo Pocket and WonderSwan have no second
            // pad: their link cable is another console.
            second_player: !platform.handheld() && !matches!(platform,
                Platform::Gg | Platform::Ngp | Platform::Ws | Platform::Lynx | Platform::Pokemini
                | Platform::Pico8),
            port2: 0, layouts: [None, None],
            blending: None, slot_blending: crate::frame_blend::Mode::Off,
            runahead_video: Vec::new(), runahead_size: (0, 0), runahead_state: Vec::new(),
            // bsnes shows the frame before an unserialize on the first run
            // after it, so a predicted picture would be stale: no Run-Ahead.
            // The player's own PICO-8: a 33 MB state, none while Splore downloads.
            // fake-08's state holds its Lua heap: too heavy to run ahead for PICO-8's games.
            // SwanStation (~11.5 MB) and PCSX ReARMed (~4.25 MB): multi-megabyte PS1
            // states make per-frame Run-Ahead unsuitable on handhelds.
            runahead_unavailable: matches!(which, Core::Bsnes | Core::Pico8 | Core::Fake08
                | Core::SwanStation | Core::PcsxRearmed),
            runahead_rollback_failed: false,
            runahead_discard_confirm: false,
            runahead_probe: RunaheadProbe::default(),
            runahead_secondary_spec, runahead_secondary: None,
            runahead_secondary_unavailable: false,
            preempt: crate::preemptive::Preempt::default(),
            last_step_timings: FrameStepTimings::default(),
            mgba_flash_runahead_guard: flash_guard,
            kept_flash_save: false,
            sma4_runahead_guard: sma4_guard,
            solar, motion, sun_luminance: None, sun_auto_minutes: None,
            pending_undo: None, last_sram: Instant::now(), battery_writer,
            cheat_file: linked_boot.is_none()
                .then(|| crate::cheats::saved_path(storage, platform, rom_stem)),
            cheats: Vec::new(),
            sample_rate: core_sample_rate(sample_rate),
            fps,
            _pico8_saves: pico8_saves,
            save_parts: String::new(),
        };
        // The handheld's default sun until the runtime applies this game's own.
        let light = slot_retro::sensors::available() & slot_retro::sensors::ILLUMINANCE != 0;
        session.set_sun(crate::emulation::default_sun(light));
        if let Some(path) = session.cheat_file.as_ref() {
            session.cheats = crate::cheats::read_for_start(path);
            if !session.cheats.is_empty() {
                log_launch_timing(&format!("Cheats: {} turned on", session.cheats.len()));
                session.apply_cheats();
            }
        }
        Ok(session)
    }
}

#[cfg(test)]
mod psx_open_tests {
    use super::*;

    #[test]
    fn playstation_requires_a_recognized_bios_and_stages_single_or_multi_disc_ids() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!psx_bios_present(dir.path()));
        for name in PSX_BIOS_FILES {
            let file = dir.path().join(name);
            std::fs::write(&file, b"bios").unwrap();
            assert!(psx_bios_present(dir.path()), "{name}");
            std::fs::remove_file(&file).unwrap();
        }
        assert!(!psx_bios_present(dir.path()));
        assert_eq!(
            cache_id_from_rom_path(Path::new("/cache/rom-cache/0123abcd.chd"), Platform::Psx),
            Some("0123abcd")
        );
        assert_eq!(
            cache_id_from_rom_path(
                Path::new("/cache/rom-cache/0123abcd/Final Fantasy VII (USA).m3u"),
                Platform::Psx
            ),
            Some("0123abcd")
        );
        // Hex-looking disc stems (D.m3u, 007.cue, Ace.cue) must still use the
        // staged parent digest directory, never the filename stem.
        assert_eq!(
            cache_id_from_rom_path(
                Path::new("/cache/rom-cache/0123abcd/D.m3u"),
                Platform::Psx
            ),
            Some("0123abcd")
        );
        assert_eq!(
            cache_id_from_rom_path(
                Path::new("/cache/rom-cache/0123abcd/007.cue"),
                Platform::Psx
            ),
            Some("0123abcd")
        );
        assert_eq!(
            cache_id_from_rom_path(
                Path::new("/cache/rom-cache/0123abcd/Ace.cue"),
                Platform::Psx
            ),
            Some("0123abcd")
        );
        assert_eq!(
            cache_id_from_rom_path(
                Path::new("/cache/rom-cache/not-hex/Final Fantasy VII (USA).m3u"),
                Platform::Psx
            ),
            None
        );
        assert_eq!(
            cache_id_from_rom_path(
                Path::new("/cache/rom-cache/0123abcd/Game.gba"),
                Platform::Gba
            ),
            None
        );
    }

    #[test]
    fn swanstation_options_use_software_gpu_libretro_memcard_and_dualshock_rumble() {
        let opt = |key: &str| SWANSTATION_OPTIONS.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v);
        assert_eq!(SWANSTATION_OPTIONS.len(), 16);
        assert_eq!(opt("swanstation_BIOS_PatchFastBoot"), Some("false"));
        assert_eq!(opt("swanstation_GPU_Renderer"), Some("Software"));
        assert_eq!(opt("swanstation_GPU_UseThread"), Some("true"));
        assert_eq!(opt("swanstation_GPU_ResolutionScale"), Some("1"));
        assert_eq!(opt("swanstation_GPU_TrueColor"), Some("false"));
        assert_eq!(opt("swanstation_CDROM_ReadThread"), Some("true"));
        assert_eq!(opt("swanstation_CDROM_ReadaheadSectors"), Some("8"));
        assert_eq!(opt("swanstation_CDROM_SeekSpeedup"), Some("1"));
        assert_eq!(opt("swanstation_CDROM_ReadSpeedup"), Some("1"));
        assert_eq!(opt("swanstation_MemoryCards_Card1Type"), Some("Libretro"));
        assert_eq!(opt("swanstation_MemoryCards_Card2Type"), Some("None"));
        assert_eq!(opt("swanstation_Controller1_Type"), None);
        assert_eq!(opt("swanstation_Controller1_ForceAnalogOnReset"), None);
        assert_eq!(opt("swanstation_Controller1_ForceAnalog"), Some("false"));
        assert_eq!(opt("swanstation_Controller1_AnalogDPadInDigitalMode"), Some("true"));
        assert_eq!(opt("swanstation_Controller1_VibrationBias"), Some("8"));
        assert_eq!(opt("swanstation_CPU_ExecutionMode"), Some("Recompiler"));
        assert_eq!(opt("swanstation_CPU_FastmemMode"), Some("LUT"));
    }

    #[test]
    fn pcsx_rearmed_options_use_arm64_dynarec_software_gpu_libretro_memcard_and_rumble() {
        let opt = |key: &str| PCSX_REARMED_OPTIONS.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v);
        assert_eq!(PCSX_REARMED_OPTIONS.len(), 23);
        assert_eq!(opt("pcsx_rearmed_region"), Some("auto"));
        assert_eq!(opt("pcsx_rearmed_bios"), Some("auto"));
        assert_eq!(opt("pcsx_rearmed_show_bios_bootlogo"), Some("enabled_no_pcsx"));
        assert_eq!(opt("pcsx_rearmed_drc"), Some("enabled"));
        assert_eq!(opt("pcsx_rearmed_drc_thread"), Some("auto"));
        assert_eq!(opt("pcsx_rearmed_gpu_thread_rendering"), Some("auto"));
        assert_eq!(opt("pcsx_rearmed_neon_enhancement_enable"), Some("disabled"));
        assert_eq!(opt("pcsx_rearmed_neon_interlace_enable_v2"), Some("auto"));
        assert_eq!(opt("pcsx_rearmed_dithering"), Some("enabled"));
        assert_eq!(opt("pcsx_rearmed_rgb32_output"), Some("disabled"));
        assert_eq!(opt("pcsx_rearmed_frameskip_type"), Some("disabled"));
        assert_eq!(opt("pcsx_rearmed_cd_readahead"), Some("12"));
        assert_eq!(opt("pcsx_rearmed_cd_turbo"), Some("disabled"));
        assert_eq!(opt("pcsx_rearmed_memcard1"), Some("libretro"));
        assert_eq!(opt("pcsx_rearmed_memcard2"), Some("none"));
        assert_eq!(opt("pcsx_rearmed_vibration"), Some("enabled"));
        assert_eq!(opt("pcsx_rearmed_analog_axis_modifier"), Some("square"));
        assert_eq!(opt("pcsx_rearmed_analog_combo"), Some("disabled"));
        assert_eq!(opt("pcsx_rearmed_spu_reverb"), Some("enabled"));
        assert_eq!(opt("pcsx_rearmed_spu_interpolation"), Some("gaussian"));
        assert_eq!(opt("pcsx_rearmed_nocdaudio"), Some("enabled"));
        assert_eq!(opt("pcsx_rearmed_noxadecoding"), Some("enabled"));
        assert_eq!(opt("pcsx_rearmed_display_info"), Some("disabled"));
    }
}
