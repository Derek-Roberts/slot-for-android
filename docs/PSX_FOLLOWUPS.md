# PlayStation 1 Audit Follow-Ups

Reference notes from comparing `feat/psx-support` against `cloudwithax/unslot`
(`main` at `ec39be5`).

## Completed on `feat/psx-support`

- **R1 — Root PSX core licenses:** Added `licenses/swanstation-GPL-3.0.txt`
  (pinned `libretro/swanstation` `c79458aa0b1ec2b19705e4d1f2a9971db9b2590e`
  `LICENSE`, GPL-3.0) and `licenses/pcsx_rearmed-GPL-2.0.txt` (pinned
  `libretro/pcsx_rearmed` `e18c57469424764a191275868fa292da5899cb42`
  `COPYING`, GPL-2.0-or-later).
- **R2 — `RETRO_DEVICE_ANALOG` 4-axis stick plumbing:** Added
  `slot_retro::Sticks = [i16; 4]`, `RetroCore::set_sticks` (forwarded through
  `slot_achievements::Tracked`), `device & 0xff` subclass masking and
  `DEVICE_INDEX_ANALOG_BUTTON` in `slot-retro/src/libretro.rs`, 7% rescaled
  radial deadzone in `crates/slot-android/src/controls.rs`,
  `nativePadSticks` JNI bridge (coalesced per device), and `pollAnalogSticks`
  in `MainInput.kt`. Attribution added to `README.md` for `cloudwithax/unslot`
  (GPL-3.0).
- **Seated disc spin-up & fallback label fit:** Added seated PSX disc spin-up
  (`DISC_SPIN_S = 0.9s`, `DISC_SPIN_UP_S = 0.5s`, `DISC_SPIN_RAD_S = 4π`,
  `DISC_DARK_S = 0.35s`) fading to black before initializing heavy PSX cores,
  and updated `generated_label` on `HomeMould::Psx` to place fallback text in
  the upper print arc with an `off_print` shrink loop against `label_frame`.

## Pending Follow-Ups (for future chats)

### R3 — Unlock `L3` / `R3` for PSX + Pad Mode (DualShock / Digital) + D-Pad-as-Left-Stick
- **Why:** Currently `PSX` in `crates/slot-android/src/controls.rs` exposes 14
  buttons (no `L3`/`R3`), `runtime/keys.rs` consumes keycodes `106`/`107`
  (`L3`/`R3`) early before PSX mapping, and `bit::SLOT_L2`/`bit::SLOT_R2` occupy
  bits `14`/`15` of the `u16` button state (which collide with
  `ButtonMask::L3`/`ButtonMask::R3`).
- **Scope:**
  1. Decouple slot.'s internal button bitmask from the 16-bit libretro
     `ButtonMask` (e.g., widen internal button state to `u32` or track
     `SLOT_L2`/`SLOT_R2` separately from `L3`/`R3`).
  2. Add `L3` and `R3` to the `PSX` console layout in `controls.rs` and let
     `106`/`107` reach PSX games in `runtime/keys.rs`.
  3. Add a PS1 **Pad Mode** setting (`DualShock` vs `Digital`) for early PS1
     games that ignore input when a DualShock controller is attached.
  4. Add a **D-Pad as Left Stick** toggle (inspired by `unslot`'s
     `dpad_as_stick`) for stickless Android handhelds (Retroid Pocket Classic,
     KONKR Pocket Block).
  5. Revisit Android `FLAG_FALLBACK` left-stick-to-D-pad forwarding when
     playing PSX in DualShock analog mode vs. digital mode (currently left
     untouched so digital-only PS1 games stay playable with the left stick).
- **Licensing:** If porting `dpad_as_stick` from `cloudwithax/unslot`
  (GPL-3.0-or-later), retain `cloudwithax/unslot` attribution.

### R4 — `GET_VARIABLE` declared-default fallback in `slot-retro`
- **Why:** `unslot` (commit `cb892d0`) stores each declared option's default
  value (`defaults: HashMap<String, CString>`) and returns it from
  `GET_VARIABLE` when the frontend never explicitly set that key (preventing
  cores like PCSX ReARMed from dropping options/memory cards when a new
  upstream option is added).
- **Scope:** Record defaults across `SET_VARIABLES`, `SET_CORE_OPTIONS[_INTL]`,
  and `SET_CORE_OPTIONS_V2[_INTL]` in `crates/slot-retro/src/libretro.rs`, and
  answer unset keys from `defaults`. Verify intentional fallback behavior on
  `bsnes` (HLE vs LLE), `gambatte` (`gambatte_rumble_level`), `pce`,
  `swanstation`, and `pcsx_rearmed`.
- **Licensing:** Design pattern from `cloudwithax/unslot` (GPL-3.0-or-later);
  retain attribution.

### R5 — Keep `feat/psx-support` As-Is (Explicitly Do Not Port from `unslot`)
- **Cores & build pipeline:** Keep pinned Android NDK r27c builds of
  **SwanStation** (GPL-3.0) + **PCSX ReARMed** (GPL-2.0-or-later) with static
  `libc++`, 16 KiB page alignment, and strict 512 KiB BIOS validation. Never
  use modern DuckStation (CC BY-NC-ND 4.0, GPL-incompatible).
- **Storage / SAF / RomM:** Keep recursive SAF staging, 4 GiB `PsxDiscCache` LRU
  eviction, parent-digest cache IDs, `.m3u`/`.cue` dedup, RomM 5.x unpack +
  auto-`.m3u`, and shared 128 KiB `.srm` memory cards across both cores.
- **UI & themes:** Keep the 3x procedural CD mould (`tools/psx-mould/make.py`),
  custom PSX slot bars, Disc-Flip & Cyan Laser-Burn core picker, Cart Studio,
  and all 4 themes (`dark`, `light`, `oled`, `original`). Do **not** import
  `unslot`'s 1x `disc_neutral.png` (337×337) or its separately licensed
  wallpapers (CC BY 4.0), bezels (CC BY-SA 4.0), or sounds (CC0).
- **Hardware renderer (`SET_HW_RENDER`):** Do **not** port `unslot`'s offscreen
  GLES3 FBO readback for PSX (`unslot` only uses it for N64/Dreamcast/PSP).
  Keep threaded Software GPU on Android for EGL recovery, CRT shaders, and RA.
- **RetroAchievements:** Keep zero-dependency `psx_hash.rs` (supports `.pbp` and
  `/proc/self/fd/<fd>` SAF hashing, unlike `unslot`'s `rcheevos` + `chd 0.4`).
  Do **not** add the `chd` crate (BSD-3-Clause).

### R6 (Optional) — Zstd-compressed CHD support (`cdzs` / `zstd`) in `psx_hash.rs`
- **Why:** Neither `psx_hash.rs` nor `unslot`'s `chd = "0.4"` currently hashes
  `chdman 0.258+ -c cdzs` CHDs; standard `cdzl`/`cdlz` CHDs already work.
- **Scope:** If needed, add `cdzs`/`zstd` hunk decompression to
  `crates/slot-achievements/src/psx_hash.rs` (verify license of any pure-Rust
  Zstd crate such as `ruzstd` MIT before adding).

### R7 — Open CD Tray Slot Bar Polish (Not Final)
- **Status:** The current procedural open PlayStation 1 CD tray artwork
  (`tools/psx-mould/make.py` and `assets/home/slot_{back,front}_psx{,_dark,_light}.png`)
  is **not the finalized CD tray** — it is good enough for now and should be
  improved further in a future pass.
- **Keep aligned:** Any future tray update must preserve `720×58` (`2160×174`
  master), `refit_band`'s safe center (`x = 200..520`) with `160 * K`
  horizontal tiling, and the optical lens anchor (`BAR_LENS_X = 340.0`,
  `BAR_LENS_Y = 60.0` matching `disc_burn::tray_laser_origin`), as well as the
  `HomeMould::Psx` open-bay disc z-order in `slot_chrome.rs`.

## `AGENTS.md` Invariants Reminder
- Preserve `fyi.slot.konkr`, `Java_fyi_slot_konkr_*`, existing config filenames
  (`slot-konkr-settings.json`, etc.), and the `KONKR` sticker model code.
- Every theme in `crates/slot-ui/themes/` must cover every shelf and console.
- Keep `runtime::bridge::tests` passing for every Kotlin/Rust JNI function.
- Zero AI tool attribution anywhere in commits, files, or changelogs.
