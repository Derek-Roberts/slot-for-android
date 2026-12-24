//! The engine's start: what slot. builds before its first frame (settings,
//! shelves, faces, the textures of the theme on screen) and the pictures
//! made off the GL thread for it (start_pixels). The other themes' console
//! bars follow a few per frame once the first frames are out.
use super::*;

impl Engine {
    pub(super) fn new(library_version: u64, library: Option<&[RomEntry]>) -> Result<Self, String> {
        let mut steps = crate::frame_watch::Steps::new();
        let size = panel_size();
        // The canvas stays 480 high and takes the panel's shape (720 wide on
        // the KONKR's 3:2). Text, glyphs and vector art are drawn for the
        // panel, not stretched. Set both before the first face is built.
        slot_gfx::set_canvas_for_panel(size);
        slot_ui::density::set_scale(size.1 as f32 / OUT_H as f32);
        let device = crate::settings::Device {
            konkr: is_konkr(),
            retroid_pocket_classic: RPC_DEFAULT_RESPONSIVE.load(Ordering::Acquire),
            three_two: crate::settings::Device::is_three_two(size),
        };
        // The player's themes before the settings, which may name one.
        let theme_root = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(root, _)| root.clone());
        let theme_problems = theme_root.as_deref().map(themes_ui::load_player_themes).unwrap_or_default();
        if let Some(first) = theme_problems.first() { set_message(format!("Theme {first}")); }
        let mut settings = PATHS.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().map(|(root, _)| Settings::load_for_device(root, device))
            .unwrap_or_else(|| Settings::first_install_defaults_for_device(device));
        // Only the active bar theme's console bars decode before frame 1;
        // the two inactive themes follow off-thread once the shelf is up.
        let bar_theme = settings.appearance.bar_theme();
        let start_pixels = start_pixels(bar_theme);
        settings.own_bezels_by_room(size);
        settings.bezels_3_2_by_room(size);
        settings.bezels_3_2_2_by_room(size);
        crate::settings::CoreExtras::store(&settings);
        ANDROID_OPTIONS.store(crate::settings::android_options(&settings, slot_cap_device(), slot_cap_centre()), Ordering::Release);
        // General's wallpaper too (a blur takes a moment): Default's mosaic
        // follows the shelf on screen, not known yet, and is made once the
        // engine is (with_shelf_wallpapers).
        let visuals_root = PATHS.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().map(|(root, _)| root.clone());
        let general_wallpaper = {
            let (root, pick, look) = (visuals_root.clone(), settings.wallpaper.clone(), settings.wallpaper_look);
            let theme = settings.appearance.def();
            let make = move || wallpaper_pixels(root.as_deref(), &pick, look, None, theme);
            std::thread::Builder::new().name("slot-wallpaper-start".into()).spawn(make.clone())
                .map_err(|_| make)
        };
        let mut gpu = Compositor::new(&AndroidSurface { size }).map_err(|e| e.to_string())?;
        steps.mark("gl");
        let mut controls = PATHS.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().map(|(root, _)| crate::controls::Controls::load(root))
            .unwrap_or_default();
        // Until Android lists the controllers: L3/R3 only if seen before.
        controls.hotkeys.sticks = controls.builtin_sticks;
        // Upstream Slot delegates colour correction to libretro core options.
        // Disable the dev13 approximate GPU grade to avoid double correction.
        gpu.enable_context_recovery();
        // Bind the palette to this renderer's thread before the first draw.
        // A matching global fallback must not leave the local palette unset.
        menu_style::set_palette(None);
        menu_style::set_oled(settings.appearance.def().black);
        gpu.set_colour_correction(false);
        FF_AUDIO_ENABLED.store(settings.ff_sound, Ordering::Release);
        let custom_wallpaper_present = visuals_root.as_deref()
            .is_some_and(|root| root.join("Wallpapers/user.png").is_file());
        let user_wallpaper_stamp = visuals_root.as_deref().and_then(user_wallpaper_stamp);
        let (wallpaper_pixels, wallpaper_personal) = match general_wallpaper {
            Ok(worker) => worker.join().unwrap_or((None, false)),
            Err(make) => make(),
        };
        steps.mark("settings and wallpaper read");
        let wallpaper_top_luma = wallpaper_pixels.as_deref()
            .map(|rgba| slot_ui::top_line_luma(rgba, slot_ui::native_w()));
        let wallpaper_texture = wallpaper_pixels.map(|rgba|
            gpu.create_texture(slot_ui::native_w(), slot_ui::native_h(), &rgba));
        steps.mark("wallpaper upload");
        let (pictures, made) = start_pixels.join().unwrap_or_else(|_| {
            crate::log_warn("start pictures decoded on the GL thread (a worker failed)");
            (StartJob::initial(bar_theme).iter().map(StartJob::make).collect(), StartMade::default())
        });
        steps.mark("start pictures");
        crate::log_info(&format!("Start pictures: {} from the cache, {} made, ready {} ms after the start",
            made.cached, made.made, made.ready_ms));
        let mut pixels = pictures.into_iter();
        let mut next = || pixels.next().expect("every start picture decoded");
        // Both official themes are cached once. Toggling doesn't allocate
        // textures on the GL thread or shift the original Slot animation.
        let slot_dark_faces = (upload_start_picture(&mut gpu, next()), upload_start_picture(&mut gpu, next()));
        let slot_light_faces = (upload_start_picture(&mut gpu, next()), upload_start_picture(&mut gpu, next()));
        let footer_inked_dark_at_start = settings.appearance.def().light;
        // The console bars of the theme on screen now; the other two themes'
        // (two thirds of them) decode on a background worker and upload after
        // the first frames, a few at a time. Their textures exist already.
        let mut deferred_bar_jobs = Vec::new();
        let home_slot_themes = [0usize, 1, 2].map(|theme| {
            std::array::from_fn(|family| {
                if theme == bar_theme {
                    (upload_start_picture(&mut gpu, next()), upload_start_picture(&mut gpu, next()))
                } else {
                    let back_tex = gpu.create_texture(1, 1, &[0; 4]);
                    let front_tex = gpu.create_texture(1, 1, &[0; 4]);
                    let (back_png, front_png) = slot_ui::bitmaps::home_slot_png(family, theme);
                    deferred_bar_jobs.push((back_tex, StartJob::ConsoleBand(back_png, family, false)));
                    deferred_bar_jobs.push((front_tex, StartJob::ConsoleBand(front_png, family, true)));
                    (back_tex, front_tex)
                }
            })
        });
        let (pending_bars, pending_bars_rx) = deferred_bar_pixels(deferred_bar_jobs);
        steps.mark("slot bars");
        let home_slot_faces = home_slot_themes[settings.appearance.bar_theme()];
        // The home consoles' bars are open recesses like the GB/GBA bar
        // (Siham 2026-11-02): no flap or doors close them any more.
        let home_closers: [Option<slot_ui::SlotCloser>; 4] = [None; 4];
        let slot_faces = Some(if settings.appearance.def().light { slot_light_faces } else { slot_dark_faces });
        // Official 720x480 GB/GBC screen bezels, sampled once for KONKR.
        let gb_bezel_tex = upload_start_picture(&mut gpu, next());
        let gbc_bezel_tex = upload_start_picture(&mut gpu, next());

        steps.mark("bezels");
        let mut shelves = Vec::new();

        // First-run empty shelf: never synthesize fake demo cartridges.
        let organization = crate::organizer::load(visuals_root.as_deref());
        let (systems, video_carts) = library_carts(library, visuals_root.as_deref(), &organization);
        for carts in systems { shelves.push(Shelf::new_by_title(carts)); }
        // The rack following all supported systems mirrors ten recent ROMs.
        // Do not modify the system shelves or their ROM roots.
        let recent_ids=visuals_root.as_deref().map(crate::recents::load)
            .unwrap_or_default();
        let system_carts: Vec<&[slot_store::Cart]> = shelves.iter()
            .take(Platform::ALL.len()).map(|shelf| shelf.carts.as_slice())
            .chain(std::iter::once(video_carts.as_slice())).collect();
        let recent_carts=crate::recents::carts(&recent_ids, &system_carts);
        shelves.push(Shelf::new(if settings.show_recents {
            recent_carts
        } else { Vec::new() }));
        // The Favorites rack contains cartridges from every supported system.
        // URI identity keeps identical ROM filenames in distinct folders separate.
        let favorite_ids=visuals_root.as_deref().map(crate::favorites::load)
            .unwrap_or_default();
        let system_carts: Vec<&[slot_store::Cart]> = shelves.iter()
            .take(Platform::ALL.len()).map(|shelf| shelf.carts.as_slice())
            .chain(std::iter::once(video_carts.as_slice())).collect();
        let favorite_carts=crate::favorites::carts(&favorite_ids, &system_carts);
        shelves.push(Shelf::new_by_title(favorite_carts));
        debug_assert_eq!(shelves.len(), VIDEO_RACK);
        shelves.push(Shelf::new_by_title(video_carts));
        // Library > RomM's page has its rack but no shelf: an empty one
        // keeps the 3.0 test shelf at its own rack (3.0.0-cartes1).
        shelves.push(Shelf::new(Vec::new()));
        debug_assert_eq!(shelves.len(), TEST_RACK);
        shelves.push(Shelf::new(if settings.test_shelf { test_carts() } else { Vec::new() }));
        debug_assert_eq!(shelves.len(), COLLECTION_BASE);
        let sources: Vec<&[slot_store::Cart]> = shelves.iter().take(Platform::ALL.len())
            .chain(shelves.get(VIDEO_RACK)).map(|s| s.carts.as_slice()).collect();
        let collections = organization.racks(&sources);
        for carts in collections { shelves.push(Shelf::new_by_title(carts)); }

        // Original Slot names, not abbreviations: Game Boy Advance,
        // Game Boy, Game Boy Color. Keep the existing 3x antialiased 16px
        // font, centered placement and official 200/1200/800ms fade.
        // Cache textures once rather than rebuilding on every L1/R1.
        steps.mark("library");
        let platform_faces = Platform::ALL.map(|platform| {
            let face = platform_name_face(platform.name());
            let tex = gpu.create_face(&face);
            Printed::new(tex, face.w)
        });

        let recent_label = platform_name_face("RECENTS");
        let recents_platform_face=Printed::new(
            gpu.create_face(&recent_label),
            recent_label.w);
        let favorites_label=platform_name_face("FAVORITES");
        let favorites_platform_face=Printed::new(
            gpu.create_face(&favorites_label),
            favorites_label.w);
        let video_label=platform_name_face("Game Boy Advance Video");
        let video_platform_face=Printed::new(gpu.create_face(&video_label), video_label.w);
        let test_label=platform_name_face("3.0 TEST");
        let test_platform_face=Printed::new(gpu.create_face(&test_label), test_label.w);

        let collection_faces = (0..COLLECTION_COUNT).map(|slot| {
            let collection = organization.collection(slot)?;
            let name = platform_name_face(&collection.name);
            let platform = Printed::new(gpu.create_face(&name), name.w);
            let tile = quick_value_face(&collection.name, true);
            Some((collection.name.clone(), platform, (gpu.create_face(&tile), tile.w, tile.h)))
        }).collect();

        steps.mark("platform names");
        let gba = upload_start_picture(&mut gpu, next());
        let gb = upload_start_picture(&mut gpu, next());
        let gbc = upload_start_picture(&mut gpu, next());
        let home_shadows = slot_ui::HomeMould::ALL.map(|m| (m, upload_start_picture(&mut gpu, next())));
        // The exact original Slot 9x9 pixel star, bright yellow with dark rim.
        steps.mark("shadows");
        let star=slot_ui::star_face(2, [0xf6,0xc3,0x2c]);
        let star_tex=gpu.create_face(&star);
        for shelf in &mut shelves {
            shelf.set_shadow(gba);
            shelf.set_gb_shadow(GbShell::Notched, gb);
            shelf.set_gb_shadow(GbShell::Rounded, gbc);
            for (m, tex) in home_shadows { shelf.set_home_shadow(m, tex); }
            shelf.set_star(star_tex,star.w,star.h);
            shelf.mark_starred(|cart|crate::favorites::holds(&favorite_ids,
                cart.rom.to_string_lossy().as_ref()));
        }

        steps.mark("shelf faces");
        let art = slot_ui::link_marks();
        let mut sprite = |face: slot_ui::CartFace| Sprite {
            tex: gpu.create_face(&face), w: face.w, h: face.h,
        };
        let link_marks = Marks {
            arcs_right: art.arcs_right.map(&mut sprite),
            arcs_left: art.arcs_left.map(&mut sprite),
            clicks: sprite(art.clicks),
            arrow_left: sprite(art.arrow_left),
            arrow_right: sprite(art.arrow_right),
        };
        let menu_textures = MENU_TEXT.iter().map(|label| {
            let face = quick_value_face(narrow_label(label), true);
            let tex = gpu.create_face(&face);
            (tex, face.w, face.h)
        }).collect();
        let menu_hints = [("A", "Select"), ("B", "Back")].map(|(key, label)| {
            let face = hint_face(key, label);
            let tex = gpu.create_face(&face);
            (tex, face.w)
        });
        let about_logs_hint = {
            let face = hint_face("X", "Logs");
            (gpu.create_face(&face), face.w)
        };
        // Authentic Slot raster/keycap for a clean library. Render it in the
        // GL scene rather than above it in an Android TextView.
        let first_run_hint = {
            let face = onboarding_instruction_face(
                "PRESS", "START", ", THEN SELECT LIBRARY TO ADD GAMES");
            (gpu.create_face(&face), face.w)
        };
        let shelf_no_games_hint = {
            let face = onboarding_instruction_face(
                "PRESS", "START", "TO SELECT YOUR ROM FOLDER");
            (gpu.create_face(&face), face.w)
        };
        let onboarding_note = {
            let face = onboarding_note_face("(ZIP ROMS SUPPORTED)");
            (gpu.create_face(&face), face.w)
        };
        let shelf_status_faces = SHELF_STATUS_TEXT.map(|label| {
            let face = quick_value_face(label, true);
            (gpu.create_face(&face), face.w, face.h)
        });
        let shelf_status_start = {
            let face = hint_face("START", "Open Library");
            (gpu.create_face(&face), face.w)
        };
        // Original Slot keycap typography also describes the actual in-game
        // shortcuts, so users need not guess physical controller buttons.
        let game_menu_hints = [
            ("B", "Back"), ("SEL+R1", "Save"), ("SEL+L1", "Load"),
        ].map(|(key, label)| {
            let face = hint_face(key, label);
            let tex = gpu.create_face(&face);
            (tex, face.w)
        });
        let make_link_text = |gpu: &mut Compositor, label: &str| {
            // Identical font, 30px scale, ink, centering and side padding
            // to original slot/src/frontend.rs menu_faces(), not our
            // Android Settings quick_value_face fallback.
            let face = menu_face(label);
            (gpu.create_face(&face), face.w, face.h)
        };
        let link_role_faces = LinkRow::ALL
            .map(|role| make_link_text(&mut gpu, role.text()));
        let link_step_faces = LinkStep::ALL
            .map(|step| make_link_text(&mut gpu, step.line()));
        let link_fail_faces = LinkFail::SHOWN
            .map(|failure| make_link_text(&mut gpu, failure.line()));
        let link_connected_face = make_link_text(&mut gpu, "Linked");
        let mut link_hint = |key, label, ink| {
            let face = if key == "SWAP" { slot_ui::arrows_hint_face_ink(label, ink) }
                else { slot_ui::hint_face_ink(key, label, ink) };
            (gpu.create_face(&face), face.w)
        };
        let inks = [[246,244,239], [23,23,25]];
        let link_switch_hints = inks.map(|ink| [("B","Cancel"), ("SELECT","Mode"),
            ("SWAP","Swap"), ("A","Link")].map(|(k,v)| link_hint(k,v,ink)));
        let link_hints = link_switch_hints.map(|[cancel, _, swap, link]| [cancel, swap, link]);
        let link_connected_hints = inks.map(|ink| [("B","Back"), ("A","End Link")]
            .map(|(k,v)| link_hint(k,v,ink)));
        let link_failed_hints = inks.map(|ink| [link_hint("A","OK",ink)]);
        let link_inet_hints = inks.map(|ink| [("R1","WAN"), ("L1","LAN"),
            ("Y","Share"), ("UP","Digit"), ("SWAP","Move"), ("A","Join")]
            .map(|(k,v)| link_hint(k,v,ink)));
        let net_switch_faces = [slot_ui::NetPart::Track, slot_ui::NetPart::Knob,
            slot_ui::NetPart::House, slot_ui::NetPart::Globe].map(|part| {
            let face = slot_ui::net_switch_face(part);
            (gpu.create_face(&face), face.w, face.h)
        });
        // The arrows alone, for a legend too wide for a narrow screen.
        let link_swap_icon = inks.map(|ink| {
            let face = slot_ui::arrows_hint_face_ink("", ink);
            (gpu.create_face(&face), face.w)
        });
        steps.mark("link faces");
        let theme_names = slot_ui::themes::all().iter().map(|theme| theme.name.as_str());
        let setting_values = SETTING_VALUE_NAMES
            .into_iter().chain(theme_names).map(|value| {
                let face = quick_value_face(value, true);
                let tex = gpu.create_face(&face);
                (tex, face.w, face.h)
            }).collect::<Vec<_>>();
        // Library's own values (2.5): the slot. folder's place, RomM's sync.
        let library_values = LIBRARY_VALUE_NAMES.map(|value| {
            let face = quick_value_face(value, true);
            (gpu.create_face(&face), face.w, face.h)
        });
        let short_values = SHORT_VALUES.iter().filter_map(|&(whole, short)| {
            let full = SETTING_VALUE_NAMES.iter().position(|v| *v == whole)
                .and_then(|at| setting_values.get(at))
                .or_else(|| LIBRARY_VALUE_NAMES.iter().position(|v| *v == whole).map(|at| &library_values[at]))?;
            let face = quick_value_face(short, true);
            Some((full.0, (gpu.create_face(&face), face.w, face.h)))
        }).collect::<Vec<_>>();
        let slot_copy_face = {
            let face = quick_value_face("COPYING...", true);
            (gpu.create_face(&face), face.w, face.h)
        };
        let palette_values = slot_store::GbPalette::all().map(|palette| {
            let face = quick_value_face(palette.label(), true);
            (gpu.create_face(&face), face.w, face.h)
        }).collect();
        let wallpaper_name_face = match &settings.wallpaper {
            crate::settings::WallpaperPick::File(_) => {
                let name = settings.wallpaper.label();
                let short: String = name.chars().take(18).collect();
                let face = quick_value_face(&short, true);
                Some((gpu.create_face(&face), face.w, face.h))
            }
            _ => None,
        };
        let shelf_name_faces = crate::wallpaper::SHELF_KEYS.iter().map(|key| {
            let face = quick_value_face(key, true);
            (gpu.create_face(&face), face.w, face.h)
        }).collect();
        let emulation_core_labels = Core::ALL.map(|core| {
            let face = quick_value_face(core.text(), true);
            (gpu.create_face(&face), face.w, face.h)
        });
        let menu_pill = menu_style::pill_faces().map(|face| (gpu.create_face(&face), face.w, face.h));
        let menu_opens = {
            let face = menu_style::menu_opens_face();
            (gpu.create_face(&face), face.w, face.h)
        };
        let update_badge = {
            let face = menu_style::update_badge_face();
            (gpu.create_face(&face), face.w, face.h)
        };
        let setting_carets = [false, true].map(|right| {
            let face = quick_caret_face(right);
            let tex = gpu.create_face(&face);
            (tex, face.w, face.h)
        });
        let settings_hints = [
            hint_face("B", "Back"), arrows_hint_face("Change")
        ].map(|face| {
            let tex = gpu.create_face(&face);
            (tex, face.w)
        });
        let android_home_hints = [hint_face("A", "Set as Home"), hint_face("A", "Change")]
            .map(|face| (gpu.create_face(&face), face.w));
        let screen_size_hint = {
            let face = hint_face("L1+R1", "Size");
            (gpu.create_face(&face), face.w)
        };
        let screen_key_hints = [hint_face("B", ""), hint_face("L1+R1", ""), arrows_hint_face("")]
            .map(|face| (gpu.create_face(&face), face.w));
        // Rasterize the detailed barcode About label only when opened.
        // Creating SVG / fonts during every cold boot needlessly delays shelf.
        steps.mark("menu faces");
        let about_texture = None;
        let chip = chip_face(Some(Core::Mgba));
        let chip_texture = gpu.create_face(&chip);
        let socket_textures = Core::ALL.map(|core| {
            let face = socket_face(core);
            gpu.create_face(&face)
        });
        let chip_textures = Core::ALL.map(|core| {
            if core == Core::Mgba { return chip_texture; }
            let face = chip_face(Some(core));
            gpu.create_face(&face)
        });
        let blank = chip_face(None);
        let chip_blank = gpu.create_face(&blank);
        // GB/GBC boards hop their own big pak chip between two footprints.
        let pak_chip_textures = Core::ALL.map(|core| gpu.create_face(&pak_chip_face(Some(core))));
        let pak_chip_blank = gpu.create_face(&pak_chip_face(None));
        let home_chip_blanks = [Platform::Nes, Platform::Snes, Platform::Md, Platform::Sms, Platform::Gg,
            Platform::Ngp, Platform::Ws, Platform::Lynx, Platform::Pokemini, Platform::Pico8]
            .map(|p| gpu.create_face(&slot_ui::home_chip_face(p, None)));
        let shadow = chip_shadow_face();
        let chip_shadow = gpu.create_face(&shadow);
        // Both shadow algorithms share the existing raster workers.
        for shelf in &mut shelves {
            shelf.set_cart_shadow_level(settings.cart_shadow);
        }
        // The actual Slot legend is a set of three compact keycaps, not
        // oversized menu labels. These are the original Slot UI generators.
        let core_legend_faces = [
            hint_face("B", "Cancel"),
            arrows_hint_face("Swap"),
            hint_face("A", "Choose"),
        ].map(|face| {
            let texture = gpu.create_face(&face);
            (texture, face.w)
        });
        let low_battery_badge = gpu.create_face(&slot_ui::low_battery_badge());
        let dark_ink = menu_style::DARK_INK;
        let core_legend_dark = [
            slot_ui::hint_face_ink("B", "Cancel", dark_ink),
            slot_ui::arrows_hint_face_ink("Swap", dark_ink),
            slot_ui::hint_face_ink("A", "Choose", dark_ink),
        ].map(|face| {
            let texture = gpu.create_face(&face);
            (texture, face.w)
        });

        // Use the original Slot toast faces and HUD, not Android text banners.
        steps.mark("chips");
        let mut hud = Hud::new();
        let toasts = Toast::all().into_iter().map(|toast| {
            let face = toast_face(toast);
            gpu.create_face(&face)
        }).collect();
        hud.set_toasts(toasts);
        // The upstream glyph subset is already packaged. Enable its exact
        // fast-forward badge and rewind progress icon in the Android HUD.
        let icons = Icon::ALL.into_iter().map(|icon| {
            let face = icon_face(icon, slot_ui::HUD_ICON_PX, HUD_INK);
            gpu.create_face(&face)
        }).collect();
        hud.set_icons(icons);
        // Exact upstream slot. Link badge glyphs, colour and 24px halo.
        // The HUD already places these in the top-right of the game image,
        // but Android previously never populated its link texture atlas.
        let link_faces = LinkBadge::FACES.into_iter().map(|badge| {
            let glyph = badge.badge().expect("only visible LinkBadge variants");
            let colour = badge.colour().expect("visible LinkBadge has a colour");
            let face = badge_face(glyph, slot_ui::HUD_ICON_PX, colour);
            gpu.create_face(&face)
        }).collect();
        hud.set_link_faces(link_faces);
        let bolt = icon_face(Icon::Charging, BOLT_PX, slot_ui::footer_ink(false));
        let bolt_texture = gpu.create_face(&bolt);
        let bolt = icon_face(Icon::Charging, BOLT_PX, slot_ui::footer_ink(true));
        let bolt_light_texture = gpu.create_face(&bolt);

        // On a GBA-only library do not begin on an empty GB or GBC shelf.
        steps.mark("hud");
        let saved_focus=visuals_root.as_deref().and_then(crate::selection::load);
        let active=saved_focus.as_ref().and_then(|focus|restore_saved_focus(&mut shelves,focus))
            .unwrap_or_else(||shelves.iter().position(|s|!s.carts.is_empty()).unwrap_or(0));
        let now = Instant::now();
        let has_multiple_systems = shelves.iter().filter(|s| !s.carts.is_empty()).count() > 1;
        steps.mark("rest");
        crate::game::log_launch_timing(&steps.line());
        // All themes stay preloaded. Pack only the static CPU recovery copies
        // after startup uploads, not on the GL thread or for live cart faces.
        if let Some(tex) = wallpaper_texture { gpu.pack_static_recovery(tex); }
        for (back, front) in std::iter::once(slot_dark_faces)
            .chain(std::iter::once(slot_light_faces))
            .chain(home_slot_themes.iter().flatten().copied()) {
            gpu.pack_static_recovery(back);
            gpu.pack_static_recovery(front);
        }
        Ok(Self {
            gpu,
            size,
            shelves,
            organization,
            collection_faces,
            collection_return: if active < COLLECTION_BASE { active } else { 0 },
            last_collection_rack: (active>=COLLECTION_BASE).then_some(active),
            shelves_back_hold: None,
            menu_back_hold: None,
            organizer_hold: None,
            organizer_hold_fired: None,
            tab_strip_start: std::cell::Cell::new(0),
            shelf_toast_y: None,
            org_page: organizer_ui::OrgPage::Home,
            org_stack: Vec::new(),
            org_return: ShelfOverlay::None,
            system_settings_return: None,
            org_scopes: None,
            ra_popup: Default::default(),
            shelves_back_fired: false,
            collection_picker: None,
            collection_edit:None,
            collection_edit_fan:Vec::new(),
            ghosts: Default::default(),
            leaving: Vec::new(),
            label_scene: None,
            scene_textures: Default::default(),
            label_arrivals: Vec::new(),
            label_fetch: None,
            share_out: None,
            share_in: None,
            share_tex: None,
            hidden_badge: None,
            share: Default::default(),
            group_slide: None,
            last_swipe_hidden: None,
            two_finger_lift: None,
            edit_touch: None,
            edit_move_dx: 0.0,
            edit_move_settle: None,
            studio_tap: None,
            collection_edit_started:Instant::now(),
            collection_edit_faces:None,
            collection_picker_faces: None,
            last_collection_target: None,
            active,
            inserted: false,
            progress: 0.0,
            refusal: None,
            insert_started: None,
            screen_power: 0.0,
            exiting_screen: false,
            eject_hold_remaining: 0.0,
            select_down_at: None,
            select_home_consumed: false,
            select_chorded: false,
            select_forwarded: false,
            select_tap_frames: 0,
            chord_releases: 0,
            born: now,
            last: now,
            library_version,
            has_library: library.is_some(),
            library_has_games: library.is_some_and(|entries| !entries.is_empty()),
            texture_cache: VecDeque::new(),
            cast_shadows: std::collections::HashMap::new(),
            relabel: VecDeque::new(),
            relabelled: Vec::new(),
            last_cart_navigation: now,
            cart_render: CartRender::start(visuals_root.as_deref(), settings.cart_shadow)?,
            clear_material: None,
            game: None,
            pending_game: None,
            link_identity: None,
            link_role: LinkRow::Host,
            link_mode: LinkKind::Cable,
            link_mode_override: None,
            link_phase: LinkMenu::Pick(LinkRow::Host),
            link_entry: LinkEntry::GameMenu,
            link_worked_at: 0,
            link_starter: None,
            link_inet: Default::default(),
            link_inet_face: None,
            link_inet_face_text: String::new(),
            link_art: None,
            link_marks,
            ra_service: None,
            ra_signing_out: false,
            buttons: 0,
            controls,
            pad_devices: Vec::new(),
            pad_held: Default::default(),
            buttons2: 0,
            sticks: [[0; 4]; 2],
            unseen2: 0,
            held_releases2: 0,
            controls_listen: None,
            controls_faces: Default::default(),
            controls_spare_faces: Vec::new(),
            controls_hint_faces: Default::default(),
            ink_hints: Vec::new(),
            hint_ink: None,
            hint_swap_ab: false,
            controls_view: Default::default(),
            cheat_sources: Vec::new(),
            cheat_source: 0,
            port2_remote_noticed: false,
            builtin_seen: false,
            controls_rev: 0,
            layouts_for: None,
            hk_mod_down: false,
            hk_chorded: false,
            hk_forwarded: false,
            hk_releases: Default::default(),
            hk_listen_mod: false,
            menu_reveal_at: None,
            states_from_menu: false,
            mode_double_press: false,
            footer: 0.0,
            screen_closing: false,
            screen_direct: false,
            screen_hotkey_held: false,
            frame_blend: Default::default(),
            dither_blend: Default::default(),
            tilt: Default::default(),
            tilt_on: false,
            unseen_presses: 0,
            held_releases: 0,
            ff_held: false,
            ff_latched: false,
            ff_last_release: None,
            rewind_held: false,
            rewind_accum: 0.0,
            awaiting_game: false,
            android_handed: false,
            android_powering: false,
            android_back_at: None,
            android_lid: false,
            android_since: None,
            requested_uri: None,
            prepared_rom: None,
            game_accum: 0.0,
            ra_clock: crate::ra_clock::Clock::default(),
            ra_sync_steps: crate::ra_sync::VsyncSteps::default(),
            ra_resampler: crate::ra_sync::Resampler::default(),
            ra_resampled: Vec::with_capacity(4096),
            home_pcm_resampler: crate::ra_sync::Resampler::default(),
            link_audio_tail: Vec::new(),
            link_waits: 0,
            home_pcm_active: false,
            ra_adjust: 1.0,
            frame_delay: crate::ra_sync::FrameDelay::default(),
            frame_delay_used_ns: None,
            perf_last: now,
            perf_rendered: 0,
            perf_emulated: 0,
            perf_catchup: 0,
            perf_step0: 0,
            perf_step1: 0,
            perf_step_multi: 0,
            external_pending: false,
            overlay: ShelfOverlay::None,
            studio: None,
            cart_library: None,
            apps: Default::default(),
            romm: None,
            triggers: Default::default(),
            touch: None,
            shelves_grid: Default::default(),
            studio_flight: None,
            studio_when_settled: false,
            gba_video: false,
            studio_pool: Vec::new(),
            settings,
            game_emulation: None,
            emulation_core_labels,
            video_mode: VideoMode::Actual,
            pokedaisy_view: crate::pokedaisy_view::View::Expand,
            pokedaisy_intro: true,
            screen_ready: None,
            disk_fill: (0, 0, 0, 0),
            pokedaisy_hud: Default::default(),
            pokedaisy_menu: false,
            wallpaper_texture,
            wallpaper_personal,
            wallpaper_top_luma,
            shelf_wallpaper_texs: Vec::new(),
            shelf_wallpaper_ready: Vec::new(),
            shelf_wallpaper_luma: Vec::new(),
            shelf_wallpaper_personal: Vec::new(),
            shelf_wallpaper_rx: None,
            wallpaper_rx: None,
            wallpaper_name_face,
            wallpaper_edit: None,
            wallpaper_import: None,
            wallpaper_edit_face: None,
            collection_name_face: None,
            shelf_name_faces,
            slot_faces,
            slot_dark_faces,
            home_slot_faces,
            home_slot_themes,
            pending_bars,
            pending_bars_rx,
            footer_inked_dark: footer_inked_dark_at_start,
            home_closers,
            slot_light_faces,
            gb_bezel_tex,
            gbc_bezel_tex,
            fitted_bezel: None,
            picture_top: false,
            custom_shown: None,
            custom_failed: None,
            theme_problems,
            custom_overlay_faces: std::collections::HashMap::new(),
            custom_shader_faces: std::collections::HashMap::new(),
            android_home_face: None,
            android_home_seen: String::new(),
            disc_swap_face: None,
            disc_swap_seen: String::new(),
            android_home_hints,
            custom_shader_on: None,
            custom_shader_trying: false,
            custom_wallpaper_present,
            user_wallpaper_stamp,
            screenshot_requested: false,
            setting_values,
            default_cores: Platform::ALL.map(Core::default_for),
            system_video_modes: Platform::ALL.map(|platform| video_mode::default_mode(platform, panel_size())),
            palette_values,
            setting_carets,
            caret_mid: slot_ui::quick_caret_mid(),
            settings_hints,
            screen_size_hint,
            screen_key_hints,
            about_texture,
            update_status: 0,
            update_auto: true,
            update_installed_face: None,
            update_version_face: None,
            menu_seen: 0,
            menu_opened: now,
            marquee: std::cell::Cell::new(None),
            title_marquee: std::cell::Cell::new(None),
            menu_cursor_y: 0.0,
            menu_scroll_top: 0,
            menu_scroll_y: 0.0,
            menu_pill,
            pill_band: std::cell::Cell::new(None),
            menu_opens,
            update_badge,
            library_values,
            slot_copy_face,
            slot_copy_shown: -1,
            task_pill_rev: 0,
            task_pill: Vec::new(),
            task_pill_face: None,
            task_pill_key: String::new(),
            shelf_toast: None,
            shelf_toast_face: None,
            shelf_toast_key: String::new(),
            missing_mix: if ROMS_MISSING.load(Ordering::Acquire) { 1.0 } else { 0.0 },
            missing_at: Instant::now(),
            menu_paths: Default::default(),
            menu_side: None,
            menu_textures,
            short_values,
            menu_hints,
            about_logs_hint,
            first_run_hint,
            onboarding_note,
            shelf_no_games_hint,
            shelf_status: 0,
            scan_progress: (0, 0),
            scan_count: None,
            scan_count_text: String::new(),
            shelf_status_faces,
            shelf_status_start,
            game_menu_hints,
            link_role_faces,
            link_step_faces,
            link_fail_faces,
            link_connected_face,
            link_hints,
            link_switch_hints,
            link_swap_icon,
            net_switch_faces,
            net_switch_t: 0.0,
            link_connected_hints,
            link_failed_hints,
            link_inet_hints,
            board_texture: None,
            picker_three: None,
            pak_three_textures: None,
            picker_mould_chips: None,
            picker_mould_cores: None,
            picker_mould_cache: None,
            picker_pce_ready: None,
            picker_pce_rx: None,
            picker_lid: (None, false),
            picker_clear_shadows: std::collections::HashMap::new(),
            picker: None,
            picker_auto_seat: None,
            disc_picker: None,
            disc_textures: Default::default(),
            socket_textures,
            chip_textures,
            chip_blank,
            pak_chip_textures,
            pak_chip_blank,
            home_chip_blanks,
            chip_shadow,
            core_legend_faces,
            core_legend_dark,
            a_down_at: None,
            home_launch_held: false,
            fresh_launch: false,
            mode_down_at: None,
            lid_covered: false,
            lid_shelf_index: None,
            lid_t: 0.0,
            lid_shelves: None,
            lid_ticks: 0,
            lid_faces: Default::default(),
            lid_clock_faces: Default::default(),
            lid_title_started: None,
            play_time: 0.0,
            select_physical: false,
            combo_releases: 0,
            eject_sound_armed: false,
            mode_last_tap: None,
            polaroids: None,
            photo_textures: Vec::new(),
            polaroid_title_texture: None,
            hud,
            clock_text: String::new(),
            date_text: String::new(),
            last_system_status_rev: 0,
            clock_texture: None,
            clock_face: Printed::default(),
            battery_percent: None,
            battery_low_shown: false,
            low_battery_badge,
            battery_texture: None,
            battery_face: Printed::default(),
            battery: None,
            bolt_texture,
            bolt_light_texture,
            letter_texture: None,
            letter_face: Printed::default(),
            letter_shown_at: None,
            platform_faces,
            recents_platform_face,
            favorites_platform_face,
            video_platform_face,
            test_platform_face,
            focus_seen: None,
            focus_dirty_since: None,
            menu_held: None,
            menu_repeat_dispatch: false,
            platform_shown_at: has_multiple_systems.then_some(now),
            selected_title_name: String::new(),
            selected_title_face: Printed::default(),
            selected_title_texture: None,
        }.with_shelf_wallpapers(visuals_root.as_deref()))
    }

    pub(super) fn with_shelf_wallpapers(mut self, root: Option<&Path>) -> Self {
        if self.settings.wallpaper.is_mosaic() {
            self.reload_wallpaper(root);
        } else {
            self.reload_shelf_wallpapers(root);
        }
        self
    }

    pub(super) fn has_pending_bars(&self) -> bool {
        !self.pending_bars.is_empty() || self.pending_bars_rx.is_some()
    }

    /// Up to `limit` of the other bar themes' console bars to the GPU.
    /// `usize::MAX` waits for any background decode to finish so an immediate
    /// theme switch never shows placeholder bars.
    pub(super) fn upload_pending_bars(&mut self, limit: usize) {
        if let Some(rx) = self.pending_bars_rx.as_ref() {
            if limit == usize::MAX {
                while let Ok(item) = rx.recv() {
                    self.pending_bars.push(item);
                }
                self.pending_bars_rx = None;
            } else {
                loop {
                    match rx.try_recv() {
                        Ok(item) => self.pending_bars.push(item),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            self.pending_bars_rx = None;
                            break;
                        }
                    }
                }
            }
        }
        for (tex, picture) in self.pending_bars.drain(..limit.min(self.pending_bars.len())) {
            match picture {
                StartPicture::Texture(rgba, w, h) => self.gpu.update_texture(tex, w, h, &rgba),
                StartPicture::Face(face) => self.gpu.update_face(tex, &face),
            }
            self.gpu.pack_static_recovery(tex);
        }
    }
}

/// A picture the cold renderer needs from its first frame, made off the GL
/// thread (beta41): the slot bars in both themes, every console's bars in
/// the three bar themes, the GB and GBC bezels, the carts' shadows. In
/// upload order.
pub(super) enum StartJob { Band(&'static [u8]), ConsoleBand(&'static [u8],usize,bool), Bezel(bool), Shadow(Option<GbShell>), HomeShadow(slot_ui::HomeMould) }

/// A StartJob's result, ready for the GPU.
pub(super) enum StartPicture { Texture(Vec<u8>, u32, u32), Face(slot_ui::CartFace) }

impl StartJob {
    fn console_theme_jobs(theme: usize) -> Vec<StartJob> {
        use slot_ui::bitmaps::home_slot_png;
        let mut jobs = Vec::with_capacity(slot_ui::bitmaps::CONSOLE_SLOTS * 2);
        for family in 0..slot_ui::bitmaps::CONSOLE_SLOTS {
            let (back, front) = home_slot_png(family, theme);
            jobs.extend([
                StartJob::ConsoleBand(back, family, false),
                StartJob::ConsoleBand(front, family, true),
            ]);
        }
        jobs
    }

    /// The jobs needed synchronously before frame 1: both slot bars, ONLY the
    /// active `bar_theme`'s console bars, the GB/GBC bezels, and all cart shadows.
    fn initial(bar_theme: usize) -> Vec<StartJob> {
        use slot_ui::bitmaps::slot_bar_png;
        let mut jobs = Vec::new();
        for light in [false, true] {
            let (back, front) = slot_bar_png(light);
            jobs.extend([StartJob::Band(back), StartJob::Band(front)]);
        }
        jobs.extend(Self::console_theme_jobs(bar_theme));
        jobs.extend([StartJob::Bezel(false), StartJob::Bezel(true)]);
        jobs.extend([StartJob::Shadow(None), StartJob::Shadow(Some(GbShell::Notched)),
            StartJob::Shadow(Some(GbShell::Rounded))]);
        jobs.extend(slot_ui::HomeMould::ALL.map(StartJob::HomeShadow));
        jobs
    }

    #[cfg(test)]
    fn all() -> Vec<StartJob> {
        use slot_ui::bitmaps::slot_bar_png;
        let mut jobs = Vec::new();
        for light in [false, true] {
            let (back, front) = slot_bar_png(light);
            jobs.extend([StartJob::Band(back), StartJob::Band(front)]);
        }
        for theme in 0..slot_ui::bitmaps::BAR_THEMES {
            jobs.extend(Self::console_theme_jobs(theme));
        }
        jobs.extend([StartJob::Bezel(false), StartJob::Bezel(true)]);
        jobs.extend([StartJob::Shadow(None), StartJob::Shadow(Some(GbShell::Notched)),
            StartJob::Shadow(Some(GbShell::Rounded))]);
        jobs.extend(slot_ui::HomeMould::ALL.map(StartJob::HomeShadow));
        jobs
    }

    fn make(&self) -> StartPicture {
        match *self {
            StartJob::Band(png) | StartJob::ConsoleBand(png,_,_) => {
                let (rgba, w, h) = slot_ui::native_png(
                    png, slot_ui::bitmaps::SLOT_W, slot_ui::bitmaps::SLOT_H);
                let rgba=match *self {
                    StartJob::ConsoleBand(_,16,_) => slot_ui::refit_console_mouth(&rgba,w,h,16),
                    _=>rgba,
                };
                let rgba=match *self {
                    StartJob::ConsoleBand(_,family,true) if matches!(family,15|16) =>
                        slot_ui::seal_slot_front(&rgba,w,h,family),
                    _=>rgba,
                };
                let wide = (w as f32 * out_w() as f32 / slot_ui::bitmaps::SLOT_W as f32)
                    .round() as u32;
                StartPicture::Texture(slot_ui::refit_band(&rgba, w, h, wide), wide, h)
            }
            StartJob::Bezel(gbc) => {
                let (rgba, w, h) = slot_ui::native_png(slot_ui::bitmaps::bezel_master(gbc), 720, 480);
                StartPicture::Texture(rgba, w, h)
            }
            StartJob::Shadow(None) => StartPicture::Face(cart_shadow()),
            StartJob::Shadow(Some(shell)) => StartPicture::Face(gb_cart_shadow(shell)),
            StartJob::HomeShadow(mould) => StartPicture::Face(slot_ui::home_cart_shadow(mould)),
        }
    }
}

impl StartJob {
    /// Its cache name: what it is drawn from and at what size. Only the
    /// pictures decoded from a PNG are kept (the shadows are quick).
    fn cache_key(&self, scale: f32) -> Option<String> { self.cache_key_for(scale, START_BUILD) }

    fn cache_key_for(&self, scale: f32, build: Option<&str>) -> Option<String> {
        // The shadows are drawn by code, not from a PNG: kept per build, so
        // a changed shadow is never read from an old cache.
        let build = build.unwrap_or("dev");
        let shadow = match *self {
            StartJob::Shadow(shell) => format!("shadow {shell:?} {build}"),
            StartJob::HomeShadow(mould) => format!("home shadow {mould:?} {build}"),
            _ => String::new(),
        };
        let (png, what): (&[u8], &str) = match *self {
            StartJob::ConsoleBand(png,16,true) => (png, "band-pce-clearance-r1-seam-r1"),
            StartJob::ConsoleBand(png,16,false) => (png, "band-pce-clearance-r1"),
            StartJob::ConsoleBand(png,15,true) => (png, "band-neogeo-seam-r1"),
            StartJob::Band(png) | StartJob::ConsoleBand(png,_,_) => (png, "band"),
            StartJob::Bezel(gbc) => (slot_ui::bitmaps::bezel_master(gbc), "bezel"),
            StartJob::Shadow(_) | StartJob::HomeShadow(_) => (&[], shadow.as_str()),
        };
        if build == "dev" && png.is_empty() { return None; }
        let mut input = format!("slot-start-v1:{what}:{}:{}:", scale.to_bits(), out_w()).into_bytes();
        input.extend_from_slice(png);
        let hash = ring::digest::digest(&ring::digest::SHA256, &input);
        Some(hash.as_ref().iter().map(|b| format!("{b:02x}")).collect())
    }

    /// From the cache when drawn there before at this size (beta42: the
    /// KONKR spent 2.2 s on these on every start), else made and kept.
    fn make_cached(&self, cache: Option<&crate::cart_disk_cache::DiskCache>, scale: f32,
                   cached: &std::sync::atomic::AtomicUsize) -> StartPicture {
        let key = cache.and(self.cache_key(scale));
        let face_kind = matches!(self, StartJob::Shadow(_) | StartJob::HomeShadow(_));
        if let (Some(cache), Some(key)) = (cache, key.as_deref()) {
            if let Some(face) = cache.read(key) {
                cached.fetch_add(1, Ordering::Relaxed);
                return if face_kind { StartPicture::Face(face) }
                    else { StartPicture::Texture(face.rgba, face.w, face.h) };
            }
        }
        let picture = self.make();
        if let (Some(cache), Some(key)) = (cache, key.as_deref()) {
            let _ = match &picture {
                StartPicture::Texture(rgba, w, h) =>
                    cache.write(key, &slot_ui::CartFace { rgba: rgba.clone(), w: *w, h: *h }),
                StartPicture::Face(face) => cache.write(key, face),
            };
        }
        picture
    }
}

/// The build the shadows in the cache were drawn by: the CI's commit, else
/// the app's version (3.4.0-beta3: the APK's build never saw the commit,
/// and the 29 shadows were drawn again on every start, about 2 s on the
/// KPA). A build with neither keeps no shadow.
const START_BUILD: Option<&str> = match option_env!("GITHUB_SHA") {
    Some(sha) => Some(sha),
    None => option_env!("SLOT_VERSION"),
};

/// How the start pictures came: from the cache or made, and when they were
/// all ready (ms after start_pixels).
#[derive(Default)]
pub(super) struct StartMade { cached: usize, made: usize, ready_ms: u128 }

pub(super) fn upload_start_picture(gpu: &mut Compositor, picture: StartPicture) -> slot_gfx::TexId {
    match picture {
        StartPicture::Texture(rgba, w, h) => gpu.create_texture(w, h, &rgba),
        StartPicture::Face(face) => gpu.create_face(&face),
    }
}

/// Makes `StartJob::initial(bar_theme)` on up to four threads; joined once GL is up.
pub(super) fn start_pixels(bar_theme: usize) -> std::thread::JoinHandle<(Vec<StartPicture>, StartMade)> {
    let scale = slot_ui::density::scale();
    let cache = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .map(|(root, _)| crate::cart_disk_cache::DiskCache::at(root.join("Cache").join("start-pictures")));
    let started = Instant::now();
    std::thread::spawn(move || {
        let cache = cache.as_ref();
        let jobs = StartJob::initial(bar_theme);
        let cached = std::sync::atomic::AtomicUsize::new(0);
        let n = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
        let mut out: Vec<Option<StartPicture>> = (0..jobs.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..n).map(|k| {
                let (jobs, cached) = (&jobs, &cached);
                scope.spawn(move || slot_ui::density::with_scale(scale, || {
                    jobs.iter().enumerate().skip(k).step_by(n)
                        .map(|(i, job)| (i, job.make_cached(cache, scale, cached))).collect::<Vec<_>>()
                }))
            }).collect();
            for worker in workers {
                for (i, picture) in worker.join().expect("a start picture worker") { out[i] = Some(picture); }
            }
        });
        let cached = cached.into_inner();
        let made = StartMade { cached, made: jobs.len() - cached, ready_ms: started.elapsed().as_millis() };
        (out.into_iter().map(|p| p.expect("every start picture made")).collect(), made)
    })
}

/// Decodes the inactive bar themes' console bars on a background thread without
/// blocking `Engine::new()`, streaming ready textures into `pending_bars`.
fn deferred_bar_pixels(
    jobs: Vec<(slot_gfx::TexId, StartJob)>,
) -> (
    Vec<(slot_gfx::TexId, StartPicture)>,
    Option<std::sync::mpsc::Receiver<(slot_gfx::TexId, StartPicture)>>,
) {
    if jobs.is_empty() {
        return (Vec::new(), None);
    }
    let scale = slot_ui::density::scale();
    let cache_dir = PATHS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .map(|(root, _)| root.join("Cache").join("start-pictures"));
    let (tx, rx) = std::sync::mpsc::channel();
    let shared = std::sync::Arc::new(std::sync::Mutex::new(Some(jobs)));
    let worker_jobs = shared.clone();
    let worker_dir = cache_dir.clone();
    let worker = std::thread::Builder::new().name("slot-start-bars".into()).spawn(move || {
        let Some(jobs) = worker_jobs.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let cache = worker_dir.map(crate::cart_disk_cache::DiskCache::at);
        let cache = cache.as_ref();
        let cached = std::sync::atomic::AtomicUsize::new(0);
        slot_ui::density::with_scale(scale, || {
            for (tex, job) in jobs {
                let picture = job.make_cached(cache, scale, &cached);
                if tx.send((tex, picture)).is_err() {
                    break;
                }
            }
        });
    });
    match worker {
        Ok(_) => (Vec::new(), Some(rx)),
        Err(_) => {
            // Thread spawn failed: decode synchronously so theme switches still work.
            let jobs = shared.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
            let cache = cache_dir.map(crate::cart_disk_cache::DiskCache::at);
            let cache = cache.as_ref();
            let cached = std::sync::atomic::AtomicUsize::new(0);
            let ready = slot_ui::density::with_scale(scale, || {
                jobs.into_iter().map(|(tex, job)| (tex, job.make_cached(cache, scale, &cached))).collect()
            });
            (ready, None)
        }
    }
}

#[cfg(test)]
mod start_picture_tests {
    use super::*;

    /// Every start picture, the shadows too, comes back from the cache on
    /// the next start, as it was made.
    #[test]
    fn every_start_picture_comes_back_from_the_cache() {
        let dir = std::env::temp_dir().join(format!("slot-start-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = crate::cart_disk_cache::DiskCache::at(dir.clone());
        let scale = 640.0 / 480.0;
        slot_ui::density::with_scale(scale, || {
            for (i, job) in StartJob::all().into_iter().enumerate() {
                let key = job.cache_key_for(scale, Some("test")).expect("every start picture has a key");
                let made = job.make();
                let (rgba, w, h) = match &made {
                    StartPicture::Texture(rgba, w, h) => (rgba.clone(), *w, *h),
                    StartPicture::Face(face) => (face.rgba.clone(), face.w, face.h),
                };
                cache.write(&key, &slot_ui::CartFace { rgba: rgba.clone(), w, h })
                    .unwrap_or_else(|e| panic!("picture {i} ({w}x{h}, {} bytes) not kept: {e}", rgba.len()));
                let back = cache.read(&key).unwrap_or_else(|| panic!("picture {i} not read back"));
                assert_eq!((back.w, back.h), (w, h));
                assert!(back.rgba == rgba);
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shadows_are_kept_once_the_build_is_known() {
        let shadow = StartJob::Shadow(None);
        assert!(shadow.cache_key_for(1.0, None).is_none());
        assert_ne!(shadow.cache_key_for(1.0, Some("3.4.0-beta3")), shadow.cache_key_for(1.0, Some("3.4.0-beta4")));
    }

    #[test]
    fn cold_start_only_decodes_active_bar_theme_and_defers_inactive_themes() {
        let scale = 640.0 / 480.0;
        let all_keys: Vec<_> = StartJob::all()
            .into_iter()
            .map(|job| job.cache_key_for(scale, Some("test")).expect("key"))
            .collect();
        let per_theme = slot_ui::bitmaps::CONSOLE_SLOTS * 2;
        for active in 0..slot_ui::bitmaps::BAR_THEMES {
            let initial = StartJob::initial(active);
            let deferred: Vec<_> = (0..slot_ui::bitmaps::BAR_THEMES)
                .filter(|&theme| theme != active)
                .flat_map(StartJob::console_theme_jobs)
                .collect();
            assert_eq!(deferred.len(), per_theme * (slot_ui::bitmaps::BAR_THEMES - 1));
            assert_eq!(initial.len() + deferred.len(), all_keys.len());
            let mut combined: Vec<_> = initial
                .into_iter()
                .chain(deferred)
                .map(|job| job.cache_key_for(scale, Some("test")).expect("key"))
                .collect();
            let mut expected = all_keys.clone();
            combined.sort();
            expected.sort();
            assert_eq!(combined, expected, "theme {active} must partition all start pictures");
        }
    }
}
