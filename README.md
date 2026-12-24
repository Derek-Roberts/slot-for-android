<p align="center"><img src=".github/resources/slot-for-android-hero.png" alt="slot. for Android on an Anbernic RG Rotate, a KONKR Pocket Advance, a Retroid Pocket Classic and a KONKR Pocket Block" width="100%"></p>

# slot. for Android

**A cartridge-first playshell for Android handhelds.**

An unofficial Android port of [slot.](https://slot-cfw.fyi/#hero). Games appear as cartridges on a shelf: pick one, insert it and play.

**[Download the latest version](https://github.com/Baggio94/slot-for-android/releases/latest)** · **[Read the Wiki](https://github.com/Baggio94/slot-for-android/wiki)**

## Why I made this port

When I watched [Russ from Retro Game Corps showcase slot.](https://www.youtube.com/watch?v=vndbnpH0QoE&t=1167s), I thought it would be perfect for the KONKR Pocket Advance, a handheld I mostly use for Game Boy Advance games.

The round button on top of the KONKR fits slot. naturally: press it to insert a cartridge, hold it while playing to eject it. It feels close to handling a real cartridge.

The port has since grown to other Android handhelds and more systems. The goal stays the same as the original: less time in menus, more time playing.

## Highlights

- **Cartridges first.** Games are cartridges on a shelf, with their real labels, insert and eject animations and sounds.
- **15 systems, and Android.** From Game Boy to Neo Geo, PC Engine and PICO-8, with a choice of cores, and PokeDaisy for the Pokémon games. Android games have their own cartridges and shelf too.
- **Collections.** Custom shelves with games from any system, hidden games and systems, and an edit mode to sort everything.
- **Cart Studio and themes.** Labels, shell colours and shapes edited on the handheld, with a theme and a wallpaper per shelf.
- **Screen options.** LCD and CRT shaders, overlays and effects, per system or per game, plus custom RetroArch shaders and overlays.
- **Multiplayer.** Link Cable and two-player netplay with rollback, on the same Wi-Fi or over the Internet, and Cart Share to share a game with another handheld.
- **slot. folder.** Saves, labels, collections and settings carried to another handheld, compatible with RetroArch and Syncthing.
- **RomM.** Game and BIOS downloads, and save sync, with a self-hosted RomM server.
- **Cheats.** RetroArch's cheat database built in, plus custom cheat files.
- **RetroAchievements**, online or offline.

## Getting Started

1. Download the APK from [Releases](https://github.com/Baggio94/slot-for-android/releases/latest) and install it on an Android handheld (Android 12 or later).
2. Open slot., press **START → Library → Choose ROM Folder**, and select the games folder.
3. Pick a cartridge, insert it, and play.

For PICO-8, place the Raspberry Pi build (`pico-8_*_raspi.zip`) in the BIOS folder and refresh the library to unlock the Splore cartridge. Games added to favorites in Splore automatically appear on the PICO-8 shelf.

The [Tour](https://github.com/Baggio94/slot-for-android/wiki/Tour) explains slot. in five minutes.

## Controls

The **slot. cap** is the KONKR's round top button, the Retroid Pocket Classic's centre key and the RG Rotate's middle button. Other handhelds use **A** and the **SELECT** shortcuts.

| Button | On the shelf (press · hold) | While playing |
| --- | --- | --- |
| **A** / slot. cap | Play · play from the start | slot. cap: game menu · hold: save and eject |
| **B** | All shelves · other shelves page | |
| **X** | Cart Studio · share the game | **SELECT + X**: game menu |
| **Y** | Favorite · add to a collection | **SELECT + Y**: screen settings |
| **SELECT** | Choose the core · edit mode | Hotkey button |
| **START** | Main menu | **SELECT + START**: save and eject |
| **L1 / R1** | Previous / next shelf | **SELECT + L1 / R1**: load / save a state |
| **L2 / R2** | Systems ⇄ collections · hold both: delete | Hold: rewind / fast forward |

Touch: swipe to browse, tap the middle cartridge to play, hold one finger for the edit mode, two fingers for Cart Studio, swipe two fingers up to share. Every shortcut and gesture is on [Controls & Hotkeys](https://github.com/Baggio94/slot-for-android/wiki/Controls-and-Hotkeys).

## Documentation

The [Wiki](https://github.com/Baggio94/slot-for-android/wiki) covers everything, from installing to every setting, and [Troubleshooting & FAQ](https://github.com/Baggio94/slot-for-android/wiki/Troubleshooting-and-FAQ) lists common problems.

## Credits & License


Thanks to **[Brandon Kowalski](https://github.com/BrandonKowalski/slot)**, creator of the original [slot.](https://slot-cfw.fyi/), **[Markus](https://github.com/MarkusMaribu)** for its artwork, **[cloudwithax/unslot](https://github.com/cloudwithax/unslot)** (GPL-3.0) for its analog stick / radial deadzone, seated disc spin-up, and disc fallback label fit designs, and to the authors of the emulation cores, shaders, overlays and tools slot. for Android uses.

The full list of contributors and third-party acknowledgements is available on the [Credits](https://github.com/Baggio94/slot-for-android/wiki/Credits) page.

This is an unofficial community port, not affiliated with or endorsed by the original Slot developers or any handheld manufacturer. The Slot-derived source code is distributed under the [GNU GPL-3.0](LICENSE). Third-party components keep their own licenses, listed in [licenses](licenses).
