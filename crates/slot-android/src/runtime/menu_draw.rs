//! Drawing the menus: rows, values, hints, footers, the update status
//! and the overlay pages.
use super::*;

impl Engine {
    /// A row label at `scale` (fit_scales), centred on the row.
    pub(super) fn text_scaled(&self, index: usize, x: f32, y: f32, scale: f32,
                   alpha: f32, out: &mut Vec<Draw>) {
        let (tex, raw_w, raw_h) = self.menu_textures[index];
        if raw_w == 0 || raw_h == 0 { return; }
        let scale = scale.min((out_w() as f32 - 70.0) / raw_w as f32);
        out.push(Draw::Tex {
            x, y: y + raw_h as f32 * (0.79 - scale) / 2.0,
            w: raw_w as f32 * scale, h: raw_h as f32 * scale,
            tex, alpha,
        });
    }

    pub(super) fn text_fit(&self, index: usize, x: f32, y: f32, max_w: f32,
                alpha: f32, out: &mut Vec<Draw>) {
        let (tex, raw_w, raw_h) = self.menu_textures[index];
        // Keep original Slot typography, but fit long settings labels without
        // horizontally stretching them or overflowing a 3:2 display.
        if raw_w == 0 || raw_h == 0 { return; }
        let scale = 0.79f32.min(max_w / raw_w as f32);
        out.push(Draw::Tex {
            x, y, w: raw_w as f32 * scale, h: raw_h as f32 * scale,
            tex, alpha,
        });
    }

    pub(super) fn prepare_about(&mut self) {
        if self.about_texture.is_none() {
            let sticker = about_sticker(&StickerFields {
                battery: self.battery_percent, serial: "0000130", dirty_digit: '0',
            });
            self.about_texture = Some(self.gpu.create_face(&sticker));
        }
    }

    // Prepare before borrowing the shelf for drawing. Rasterize only when
    // text, width or palette changes; retain one texture between messages.
    pub(super) fn footer_feedback_menu(&self) -> bool {
        matches!(self.overlay,
            ShelfOverlay::Menu{..} | ShelfOverlay::Library{..} | ShelfOverlay::SavesStates{..}
            | ShelfOverlay::Organizer{..}
            | ShelfOverlay::Settings{..} | ShelfOverlay::ScreenSettings{..}
            | ShelfOverlay::ScreenSystemSettings{..} | ShelfOverlay::GameplaySettings{..}
            | ShelfOverlay::EmulationSettings{..} | ShelfOverlay::InterfaceSettings{..}
            | ShelfOverlay::RotateSettings{..} | ShelfOverlay::GeneralSettings{..}
            | ShelfOverlay::WallpaperSettings{..} | ShelfOverlay::About{..}
            | ShelfOverlay::ControlsSettings{..} | ShelfOverlay::ControlsPort{..}
            | ShelfOverlay::LayoutPorts{..} | ShelfOverlay::LayoutPort{..}
            | ShelfOverlay::Hotkeys{..} | ShelfOverlay::CartStudio
            | ShelfOverlay::CartLibrary | ShelfOverlay::Romm | ShelfOverlay::Apps
            // Shelves has its buttons now (beta17).
            | ShelfOverlay::Shelves{..})
    }

    pub(super) fn menu_feedback_alpha(&self) -> f32 {
        if !self.footer_feedback_menu() || self.game.is_some() {return 1.0;}
        self.shelf_toast.as_ref().map_or(1.0, |(_,long,at)|
            slot_ui::shelf_feedback_mix(at.elapsed().as_millis() as u64,
                if *long {3500}else{2000}).0)
    }

    pub(super) fn prepare_shelf_toast(&mut self) -> (f32, Option<Draw>) {
        let menu = self.footer_feedback_menu();
        let eligible = self.game.is_none() && !self.inserted && self.progress == 0.0
            // Shelves (no title of its own: over its tiles, where the
            // carousel's title is) and a collection's edit modes (in place
            // of their buttons) show theirs too (beta16.1).
            && (matches!(self.overlay, ShelfOverlay::None | ShelfOverlay::Core | ShelfOverlay::Shelves { .. }) || menu)
            && self.collection_picker.is_none()
            && !self.external_pending && !self.lid_covered && self.lid_t == 0.0
            && !self.shelves_grid.animating() && self.triggers.hold.is_none()
            && self.triggers.ejecting.is_none()
            && (menu || self.shelves.iter().any(|s| !s.carts.is_empty()))
            && !self.studio_flight_hides_cart();
        SHELF_TOAST_ALLOWED.store(eligible, Ordering::Release);
        if !eligible {
            self.shelf_toast = None;
            // A request accepted just before opening a menu may wait briefly
            // for the carousel. Never replay it long after its action.
            if let Ok(mut pending) = SHELF_TOAST_REQUEST.try_lock() {
                if pending.as_ref().is_some_and(|(_, _, at)| at.elapsed() >= Duration::from_secs(8)) {
                    *pending = None;
                }
            }
            return (1.0, None);
        }
        let pending = SHELF_TOAST_REQUEST.try_lock().ok().and_then(|mut request| request.take());
        if let Some((words, long, at)) = pending {
            if at.elapsed() < Duration::from_secs(8)
                && !self.shelf_toast.as_ref().is_some_and(|(old, _, _)| *old == words) {
                self.shelf_toast = Some((words, long, Instant::now()));
            }
        }
        let Some((words, long, at)) = self.shelf_toast.as_ref() else { return (1.0, None); };
        let hold_ms = if *long { 3500 } else { 2000 };
        let elapsed = at.elapsed().as_millis() as u64;
        if elapsed >= hold_ms + 610 {
            self.shelf_toast = None;
            return (1.0, None);
        }
        let (title, opacity) = slot_ui::shelf_feedback_mix(elapsed, hold_ms);
        let light = if menu {self.menu_ink().is_some()} else {self.shelf_ink().is_some()};
        let tone = if light { slot_ui::FeedbackTone::ShelfLight } else { slot_ui::FeedbackTone::ShelfDark };
        let max_w = out_w().saturating_sub(24).min(620);
        let key = format!("{words}|{long}|{light}|{max_w}");
        if key != self.shelf_toast_key || self.shelf_toast_face.is_none() {
            let glyph = shelf_feedback_glyph(words, *long);
            let face = slot_ui::feedback_pill_face(words, max_w, slot_ui::FEEDBACK_PILL_H, tone, glyph);
            let tex = match self.shelf_toast_face {
                Some((tex, _, _)) => { self.gpu.update_face(tex, &face); tex }
                None => self.gpu.create_face(&face),
            };
            self.shelf_toast_face = Some((tex, face.w, face.h));
            self.shelf_toast_key = key;
        }
        // A message stays where it appeared until it has gone: closing the
        // core picker under it no longer moves it from the legend's line to
        // the slot's name.
        let started = self.shelf_toast.as_ref().map(|(_, _, at)| *at);
        let y_for = |me: &Self, h: u32| if menu {me.legend_y()+(HINT_H as f32-h as f32)/2.0}
            else if me.any_picker_open() || me.collection_edit.is_some() {386.0+(HINT_H as f32-h as f32)/2.0}
            else {slot_ui::shelf_feedback_y(h as f32)};
        let y = match (self.shelf_toast_face, started) {
            (Some((_, _, h)), Some(at)) => match self.shelf_toast_y {
                Some((when, y)) if when == at => y,
                _ => { let y = y_for(self, h); self.shelf_toast_y = Some((at, y)); y }
            },
            _ => 0.0,
        };
        let draw = self.shelf_toast_face.filter(|_| opacity > 0.0).map(|(tex,w,h)| Draw::Tex {
            x:(out_w() as f32-w as f32)/2.0,
            y,
            w:w as f32,h:h as f32,tex,alpha:opacity,
        });
        (if menu {1.0}else{title}, draw)
    }

    pub(super) fn draw_page_values(&self, heading: usize, items: &[usize], row: usize,
                        values: &[(usize, (slot_gfx::TexId, u32, u32), bool)],
                        scales: &[(f32, f32)], out: &mut Vec<Draw>) {
        for &(at, face, toggle) in values {
            let scale = scales.get(at).map_or(0.79, |s| s.1);
            let label_w = items.get(at).and_then(|&l| self.menu_textures.get(l)).map_or(0, |t| t.1) as f32;
            self.draw_row_value((heading, at), items.len(), row, face, toggle, scale, label_w * 0.79, out);
        }
    }

    /// A label beside its value gives way to it (beta39: on the RG Rotate's
    /// square screen, SD CARD and ON / OFF lay over their labels): the room
    /// the value and its carets leave, the same selected or not. Rows
    /// without a value fit as before (0.0).
    pub(super) fn value_row_scales(&self, items: &[usize],
                        values: &[(usize, (slot_gfx::TexId, u32, u32), bool)]) -> Vec<(f32, f32)> {
        // Every label at one size, as on every value page (Siham
        // 2026-11-19): a value too long for its room scrolls instead.
        (0..items.len()).map(|i| if values.iter().any(|v| v.0 == i) { (0.79, 0.79) } else { (0.0, 0.79) })
            .collect()
    }

    /// A value at the right of a menu row; a toggle shows its carets when
    /// selected.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_row_value(&self, (heading, at): (usize, usize), rows: usize, row: usize,
                      (tex, width, height): (slot_gfx::TexId, u32, u32), toggle: bool,
                      scale: f32, label_w: f32, out: &mut Vec<Draw>) {
        // Its row among the six shown while the page scrolls.
        let Some((dy, shows)) = self.menu_row_place(at, rows) else { return };
        let right = out_w() as f32 - 34.0;
        let idle = heading == 151 && Self::saves_row_idle(at);
        let selected = row == at && !idle;
        let carets = toggle && selected;
        let caret = if toggle { self.setting_carets[0].1 as f32 + 8.0 } else { 0.0 };
        // Past its label, a gap and the left caret: a little too long, up
        // to 10 % smaller (Siham 2026-11-19); longer, it scrolls (as
        // draw_values).
        // Faces carry clear margins (MENU_PAD): the label's right one needs
        // no room of its own.
        let from = 37.0 + label_w + 18.0 + caret - slot_ui::MENU_PAD as f32 * 0.79;
        let end = right - if toggle { 22.0 } else { 0.0 };
        let (tex, width, height) = self.value_within((tex, width, height), scale, end - from);
        let scale = match width as f32 * scale {
            w if w > end - from && w * 0.9 <= end - from => scale * (end - from) / w,
            _ => scale,
        };
        let y = self.menu_rows_top(rows.min(self.visible_rows())) + dy + 8.0
            + height as f32 * (0.79 - scale) / 2.0;
        let w = width as f32 * scale;
        let end = right - if carets { 22.0 } else { 0.0 };
        let alpha = shows * if selected { 1.0 } else if idle { 0.3 } else { menu_look::ROW_REST };
        let x = if end - w >= from {
            out.push(Draw::Tex { x: end - w, y, w, h: height as f32 * scale, tex, alpha });
            end - w
        } else {
            let travel = w - (end - from);
            let shift = if selected { self.marquee_offset((heading, at), travel) } else { 0.0 };
            out.push(Draw::Span(Some(slot_gfx::Span {
                left: from, right: end,
                feather_left: shift.min(18.0), feather_right: (travel - shift).min(18.0),
            })));
            out.push(Draw::Tex { x: from - shift, y, w, h: height as f32 * scale, tex, alpha });
            out.push(Draw::Span(None));
            from
        };
        if carets {
            let (left, lw, lh) = self.setting_carets[0];
            let (right_tex, rw, rh) = self.setting_carets[1];
            let y = self.caret_y(y, scale);
            out.push(Draw::Tex { x: x - lw as f32 - 8.0, y,
                w: lw as f32, h: lh as f32, tex: left, alpha: shows });
            out.push(Draw::Tex { x: right - rw as f32, y,
                w: rw as f32, h: rh as f32, tex: right_tex, alpha: shows });
        }
    }

    /// The face of a setting's current value; None for an action row.
    pub(super) fn value_face(&self, key: usize) -> Option<(slot_gfx::TexId, u32, u32)> {
        // Only action rows (usize::MAX) have no value: setting_face
        // answers every other key, so a new key can't go blank.
        Some(if key == MOTION_KEY {
                    self.setting_values[54 + usize::from(self.current_emulation().motion())]
                } else if key == SUN_KEY {
                    let sun = self.current_emulation().sun(light_sensor(), self.sun_top());
                    self.setting_values[match sun {
                        crate::emulation::SUN_SENSOR => 53,
                        crate::emulation::SUN_AUTO => 66,
                        sun => 54 + sun as usize,
                    }]
                } else if key == SHELF_PICK_KEY {
                    match self.wallpaper_edit {
                        Some(shelf) if shelf >= COLLECTION_BASE => self.collection_name_face?,
                        Some(shelf) => *self.shelf_name_faces.get(shelf)?,
                        None => self.setting_values[GENERAL_VALUE],
                    }
                } else if key == WALLPAPER_PICK_KEY {
                    use crate::settings::WallpaperPick;
                    if self.wallpaper_edit.is_none() { return self.value_face(16) }
                    match self.edited_own_wallpaper() {
                        None => self.setting_values[GENERAL_VALUE],
                        Some(WallpaperPick::File(_)) =>
                            self.wallpaper_edit_face.unwrap_or(self.setting_values[26]),
                        Some(WallpaperPick::None) => self.setting_values[17],
                        Some(WallpaperPick::Random) => self.setting_values[18],
                        Some(WallpaperPick::Blur) => self.setting_values[20],
                        Some(WallpaperPick::Halo) => self.setting_values[HALO_WALLPAPER_VALUE],
                        Some(WallpaperPick::Slot) => self.setting_values[SLOT_WALLPAPER_VALUE],
                        Some(WallpaperPick::SlotBlur) => self.setting_values[SLOT_BLUR_WALLPAPER_VALUE],
                        Some(_) => self.setting_values[19],
                    }
                } else if matches!(key, BLUR_KEY | HALO_KEY | DARKEN_KEY) {
                    let look = self.edited_look();
                    self.setting_values[percent_value(match key {
                        BLUR_KEY => look.blur, HALO_KEY => look.halo, _ => look.darken,
                    })]
                } else if key == 16 && matches!(self.settings.wallpaper,
                    crate::settings::WallpaperPick::File(_)) {
                    self.wallpaper_name_face.unwrap_or(self.setting_values[26])
                } else if let Some(face) = (key == 3).then(|| self.palette_value()).flatten() {
                    face
                } else if key == crate::settings::ANDROID_HOME_KEY
                    && ANDROID_STATUS.load(Ordering::Acquire) & 2 == 0 {
                    // The Home app by its name when Android says it.
                    self.android_home_face.unwrap_or(self.setting_values[ANDROID_VALUES + 2])
                } else if let Some(face) = self.custom_overlay_face(key) {
                    face
                } else if let Some(face) = self.custom_shader_face(key) {
                    face
                } else if let Some(face) = self.setting_value(key)
                    .and_then(|value| self.setting_values.get(value)) {
                    *face
                } else { return None })
    }

    /// Every label and value at one size (Siham 2026-11-19: rows of
    /// different sizes looked wrong); a value too long scrolls
    /// (draw_values).
    pub(super) fn fit_scales(&self, items: &[usize], _keys: &[usize]) -> Vec<(f32, f32)> {
        vec![(0.79, 0.79); items.len()]
    }

    /// A settings page: its rows, then their values, fitted together.
    pub(super) fn draw_settings_menu(&self, heading: usize, items: &[usize], row: usize,
                          keys: &[usize], out: &mut Vec<Draw>) {
        // One value per row, never more: a value left over from a row
        // taken away pushed every value off its row (3.2.0-beta9).
        if keys.len() != items.len() {
            static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !TOLD.swap(true, Ordering::Relaxed) {
                crate::log_warn(&format!("settings page {heading}: {} rows, {} values", items.len(), keys.len()));
            }
        }
        let keys = &keys[..keys.len().min(items.len())];
        let scales = self.fit_scales(items, keys);
        self.draw_menu_rows(heading, items, row, &scales, out);
        self.draw_values(heading, items, row, keys, &scales, out);
        self.draw_menu_chrome(heading, items.len(), row, true, out);
    }

    /// How far a long text has scrolled in its window, `travel` px in all:
    /// still a moment, along at an even pace, still a moment at its end,
    /// then back to its start. 0 for text that fits.
    pub(super) fn marquee_offset(&self, what: (usize, usize), travel: f32) -> f32 {
        marquee_shift(&self.marquee, what, travel)
    }

    /// The selected game's title too long for its window (#119): from the
    /// moment it shows, three passes as the menus' long values (a moment
    /// still, along, a moment at its end), then at rest at its start, so
    /// the settled shelf still dozes. With whether it is moving.
    pub(super) fn title_scroll(&self) -> (f32, bool) {
        let travel = slot_ui::slot_title_travel(self.selected_title_face);
        if !self.settings.show_titles || travel <= 0.5 { return (0.0, false); }
        let now = Instant::now();
        let key = (self.active, self.shelves[self.active].index, travel.to_bits());
        let since = match self.title_marquee.get() {
            Some((seen, at, _)) if seen == key => at,
            _ => now,
        };
        self.title_marquee.set(Some((key, since, now)));
        finite_title_scroll(travel, now.duration_since(since).as_secs_f32())
    }

    pub(super) fn draw_values(&self, heading: usize, items: &[usize], row: usize, keys: &[usize],
                   scales: &[(f32, f32)], out: &mut Vec<Draw>) {
        // Six rows at most on screen; a longer page scrolls (as Controls).
        // Placed by the rows: a value always sits on its own row.
        let top = self.menu_rows_top(items.len().min(self.visible_rows()));
        let caret = self.setting_carets[0].1 as f32 + 8.0;
        for (index, key) in keys.iter().copied().enumerate() {
            let Some((dy, shows)) = self.menu_row_place(index, items.len()) else { continue };
            let Some((tex, width, height)) = self.value_face(key) else { continue };
            let (label_scale, scale) = scales.get(index).copied().unwrap_or((0.79, 0.79));
            let right = out_w() as f32 - 34.0;
            // Where the value may start: past its label, a gap and the
            // left caret.
            let label_w = items.get(index).and_then(|&l| self.menu_textures.get(l))
                .map_or(0, |t| t.1) as f32 * label_scale;
            // Faces carry clear margins (MENU_PAD): the label's right one
            // needs no room of its own.
            let from = 37.0 + label_w + 18.0 + caret - slot_ui::MENU_PAD as f32 * 0.79;
            // A little too long beside the carets: up to 10 % smaller, the
            // same chosen or not, rather than a scroll (Last Played, Siham
            // 2026-11-15; 10 %, 2026-11-19).
            let room = right - 22.0 - from;
            // Too long even so: its short form, if it has one (ORIG. RATIO).
            let (tex, width, height) = self.value_within((tex, width, height), scale, room);
            let scale = match width as f32 * scale {
                w if w > room && w * 0.9 <= room => scale * room / w,
                _ => scale,
            };
            let y = top + dy + 8.0 + height as f32 * (0.79 - scale) / 2.0;
            let w = width as f32 * scale;
            // Interface > Wallpaper's looks, idle over None or General's.
            let idle = matches!(self.overlay, ShelfOverlay::WallpaperSettings { .. })
                && match key {
                    BLUR_KEY => self.wallpaper_look_idle(BLUR_ROW),
                    HALO_KEY => self.wallpaper_look_idle(HALO_ROW),
                    DARKEN_KEY => self.wallpaper_look_idle(DARKEN_ROW),
                    _ => false,
                };
            // Home Screen isn't slot.'s to change: no carets (A opens it).
            let chosen = row == index && !idle && key != crate::settings::ANDROID_HOME_KEY;
            let end = right - if chosen { 22.0 } else { 0.0 };
            let alpha = shows * if chosen { 1.0 } else if idle { 0.3 } else { menu_look::ROW_REST };
            let x = if end - w >= from {
                out.push(Draw::Tex { x: end - w, y, w, h: height as f32 * scale, tex, alpha });
                end - w
            } else {
                // Too long: its start at rest, cut with a fade; scrolling
                // through while chosen (Siham 2026-11-15).
                let travel = w - (end - from);
                let shift = if chosen { self.marquee_offset((heading, index), travel) } else { 0.0 };
                const FEATHER: f32 = 18.0;
                out.push(Draw::Span(Some(slot_gfx::Span {
                    left: from, right: end,
                    feather_left: shift.min(FEATHER), feather_right: (travel - shift).min(FEATHER),
                })));
                out.push(Draw::Tex { x: from - shift, y, w, h: height as f32 * scale, tex, alpha });
                out.push(Draw::Span(None));
                from
            };
            if chosen {
                // A smaller value stays centred on the 0.79 label's middle.
                let y = self.caret_y(top + dy + 8.0, 0.79);
                let (left, lw, lh) = self.setting_carets[0];
                let (right_tex, rw, rh) = self.setting_carets[1];
                out.push(Draw::Tex {
                    x: x - lw as f32 - 8.0, y, w: lw as f32,
                    h: lh as f32, tex: left, alpha: shows,
                });
                out.push(Draw::Tex {
                    x: right - rw as f32, y, w: rw as f32,
                    h: rh as f32, tex: right_tex, alpha: shows,
                });
            }
        }
    }

    /// slot. original's legends with the slot up: the first at the left
    /// edge, the second at the right, clear of the bay.
    /// The legends either side of the seated cart's slot, each with its
    /// word or, beside a slot too wide for it, its key alone (the Super
    /// Nintendo's and Mega Drive's on the RG Rotate, Siham 2026-11-15).
    pub(super) fn draw_flanking_hints(&self, hints: [((slot_gfx::TexId, u32), (slot_gfx::TexId, u32)); 2],
                           out: &mut Vec<Draw>) {
        let seen = |w: u32| w.saturating_sub(slot_ui::HINT_EDGE) as f32;
        let width = out_w() as f32;
        // Closer to the edges on the narrowest screens (1:1), so the right
        // legend still clears the bay.
        let margin = if width < 520.0 { 8.0 } else { 16.0 };
        // A console's own slot (NES, Super Nintendo, Mega Drive, Famicom)
        // keeps its 320 px middle at every width; the GBA bar its mouth.
        let home = self.shelves.get(self.active).and_then(|s| s.carts.get(s.index))
            .and_then(slot_ui::bitmaps::home_slot_family).is_some();
        let bay = if home && self.slot_faces.is_some() { HOME_SLOT_BAY_W } else { slot_ui::MOUTH_W };
        let (bay_left, bay_right) = ((width - bay) / 2.0, (width + bay) / 2.0);
        let y = self.legend_y();
        let (full, short) = hints[0];
        let (tex, w) = if margin + seen(full.1) <= bay_left - 4.0 { full } else { short };
        out.push(Draw::Tex { x: margin, y, w: w as f32, h: HINT_H as f32, tex, alpha: 1.0 });
        let (full, short) = hints[1];
        let (tex, w) = if width - margin - seen(full.1) >= bay_right + 4.0 { full } else { short };
        let x = (width - margin - seen(w)).max(bay_right + 4.0).round();
        out.push(Draw::Tex { x, y, w: w as f32, h: HINT_H as f32, tex, alpha: 1.0 });
    }

    /// The in-game Screen page: rows above the slot, the game in view above,
    /// as slot. original's in-game menu. Every other in-game page is opaque
    /// (Siham 2026-11-06).
    /// The game's system has a Screen Size (the screen hasn't the system's
    /// own shape, as Systems > Screen Size), so L1 / R1 size the picture
    /// on the in-game Screen page, row or not.
    /// A 3.0 system's option the paused game shows at once, redrawn.
    pub(super) fn previewed_extra(key: usize) -> bool {
        use crate::settings::*;
        Settings::lcd_effect_platform(key).is_some()
            || matches!(key, SPRITE_LIMIT_SMS_KEY | SPRITE_LIMIT_GG_KEY | LEFT_BAR_SMS_KEY | LEFT_BAR_NES_KEY
            | WS_PALETTE_KEY
            | POKEMINI_PALETTE_KEY | POKEMINI_FILTER_KEY | POKEMINI_LCD_MODE_KEY)
            || (SHADER_SMS_KEY..=SHADER_GG_KEY).contains(&key)
            || matches!(key, SHADER_NGP_KEY | SHADER_WS_KEY | SHADER_LYNX_KEY | SHADER_POKEMINI_KEY | SHADER_PICO8_KEY
                | SHADER_NEOGEO_KEY | SHADER_PCE_KEY | SHADER_PSX_KEY)
    }

    pub(super) fn screen_page_sizes(&self) -> bool {
        self.pokedaisy_running() || self.game_screen_modes().offered()
    }

    /// Where a menu's first row goes.
    pub(super) fn menu_rows_top(&self, count: usize) -> f32 {
        if self.screen_panel() {
            (OUT_H as f32 - MOUTH_H - 6.0 - QUICK_PITCH * count as f32).round()
        } else { settings_row_top(count) }
    }

    /// How far the slot still is below its place (0 when up).
    pub(super) fn footer_dy(&self) -> f32 { (1.0 - slot_ui::ease(self.footer)) * MOUTH_H }

    /// The legend's line: in the slot on the in-game Screen page, at the
    /// bottom otherwise.
    pub(super) fn legend_y(&self) -> f32 {
        if self.screen_panel() {
            OUT_H as f32 - MOUTH_H + ((MOUTH_H - HINT_H as f32) / 2.0).round() + self.footer_dy()
        } else if matches!(self.overlay, ShelfOverlay::Shelves { .. }) {
            // Shelves' buttons sit a little lower (beta17.1), its messages too.
            shelves_grid::LEGEND_Y
        } else { 427.0 }
    }

    /// slot. original's seated slot: the slot with the playing cart in it,
    /// rising from below with the in-game menu.
    pub(super) fn draw_game_footer(&self, out: &mut Vec<Draw>) {
        if self.footer <= 0.0 || self.game.is_none() { return; }
        let Some(shelf) = self.shelves.get(self.active) else { return };
        let Some(cart) = shelf.carts.get(shelf.index) else { return };
        let (rest, scale) = shelf.selected_at();
        let start = out.len();
        SlotChrome {
            cart, face: shelf.face(shelf.index), rest, scale,
            seat: 1.0, alert: None, dim: 0.0, screen: 0.0, game: false, over: true,
            slot_faces: pick_slot_faces(self.slot_faces, self.home_slot_faces, Some(cart)),
        }.draw_with_cast_shadow(out, [None, None], None,
            pick_closer(self.slot_faces, self.home_closers, Some(cart)), false, shelf.cast_shadow(shelf.index));
        shift_down(&mut out[start..], self.footer_dy());
    }

    /// A menu's ground: opaque, except on the in-game Screen page: there the
    /// paused game, a scrim behind the rows, then the slot.
    pub(super) fn draw_menu_ground(&self, rows_top: f32, out: &mut Vec<Draw>) {
        if !self.screen_panel() {
            out.push(Draw::Rect {
                x: 0.0, y: 0.0, w: out_w() as f32, h: OUT_H as f32,
                colour: menu_ground(),
            });
            return;
        }
        let y = rows_top - 8.0;
        let bottom = OUT_H as f32 - MOUTH_H + self.footer_dy();
        out.push(Draw::Rect {
            x: 0.0, y, w: out_w() as f32, h: (bottom - y).max(0.0),
            // The same in OLED: the Screen page tunes the picture behind it.
            colour: [0.0, 0.0, 0.0, GAME_MENU_SCRIM],
        });
        self.draw_game_footer(out);
    }

    pub(super) fn draw_original_style_menu(&self, heading: usize, items: &[usize],
                                selected: usize, out: &mut Vec<Draw>) {
        self.draw_menu_rows(heading, items, selected, &[], out);
        self.draw_menu_chrome(heading, items.len(), selected, false, out);
    }

    /// The fade a menu page opens with.
    /// The carets' top beside a value drawn from `text_y` at `scale`: their
    /// ink centred on its capitals, not hanging from the same top.
    pub(super) fn caret_y(&self, text_y: f32, scale: f32) -> f32 {
        text_y - (1.0 - scale) * self.caret_mid
    }

    pub(super) fn menu_fade(&self, heading: usize) -> f32 {
        // The game menu fades in over 100 ms, after its 120 ms wait for a
        // second tap; every other menu over the original 160 ms.
        let fade_s = if heading == 19 { 0.10 } else { 0.16 };
        slot_ui::ease((self.menu_opened.elapsed().as_secs_f32() / fade_s).clamp(0.0, 1.0))
    }

    /// A menu page's ground, the bar under its selected row and its rows.
    /// `scales`: each row's label scale (fit_scales), or none for 0.79.
    pub(super) fn draw_menu_rows(&self, heading: usize, items: &[usize], selected: usize,
                      scales: &[(f32, f32)], out: &mut Vec<Draw>) {
        // The original Slot quick menu's 52px pitch and type. Six rows at
        // most on screen; a longer page slides its list (as Controls).
        let shown = items.len().min(self.visible_rows());
        let top = self.menu_rows_top(shown);
        self.draw_menu_ground(top, out);
        let fade = self.menu_fade(heading);
        // The main and game menus leave the right of a wide screen to the
        // selected cart.
        let side = self.menu_side_room(heading, items);
        let x1 = out_w() as f32 - side.unwrap_or(PILL_RIGHT);
        self.draw_menu_cursor(top, selected, items.len(), x1, fade, out);
        for (i, index) in items.iter().copied().enumerate() {
            let Some((dy, shows)) = self.menu_row_place(i, items.len()) else { continue };
            let x = 37.0;
            let y = top + dy + 8.0 + (1.0 - fade) * 8.0;
            let chosen = i == selected;
            let idle = (heading == 148 && self.general_row_dimmed(index))
                || (heading == 151 && Self::saves_row_idle(i));
            let alpha = fade * shows * if idle { 0.4 } else if chosen { 1.0 } else { menu_look::ROW_REST };
            let opens = self.menu_row_opens(heading, index);
            match scales.get(i) {
                Some(&(scale, _)) if scale > 0.0 => self.text_scaled(index, x, y, scale, alpha, out),
                _ => self.text_fit(index, x, y, x1 - x - if opens { 36.0 } else { 14.0 }, alpha, out),
            }
            if opens {
                let (tex, w, h) = self.menu_opens;
                let w = w as f32 * 0.79;
                out.push(Draw::Tex {
                    x: (x1 - 14.0 - w).round(), y, w, h: h as f32 * 0.79, tex,
                    alpha: fade * shows * if chosen { 1.0 } else { 0.4 },
                });
            }
        }
        if let Some(room) = side {
            self.draw_menu_side(room, top, shown, fade, out);
        }
    }

    /// Settings > Systems > Android's Home Screen row is the one chosen.
    fn android_home_row(&self, selected: usize) -> bool {
        matches!(self.overlay, ShelfOverlay::ScreenSystemSettings { platform: Platform::Android, .. })
            && self.page_keys(Platform::Android).get(selected) == Some(&crate::settings::ANDROID_HOME_KEY)
    }

    /// Home Screen's value: the Home app's name as Android says it, made
    /// into a face when it changes (while Android's page shows).
    pub(super) fn refresh_android_home_face(&mut self) {
        if !matches!(self.overlay, ShelfOverlay::ScreenSystemSettings { platform: Platform::Android, .. }) { return; }
        let name = ANDROID_HOME_NAME.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if name == self.android_home_seen { return; }
        self.android_home_seen = name.clone();
        let label: String = name.to_uppercase().chars().take(24).collect();
        self.android_home_face = (!label.trim().is_empty()).then(|| {
            let face = quick_value_face(&label, true);
            (self.gpu.create_face(&face), face.w, face.h)
        });
    }

    /// GameMenu > Disc Swap's inline disc indicator ("DISC 1 / 3"), updated
    /// only when the current disc index or count changes while paused.
    pub(super) fn refresh_disc_swap_face(&mut self) {
        if !matches!(self.overlay, ShelfOverlay::GameMenu { .. }) { return; }
        let label = self.game.as_ref()
            .and_then(|game| crate::disc_swap::disc_swap_value_text(game.disc_index(), game.disc_count()))
            .unwrap_or_default();
        if label == self.disc_swap_seen { return; }
        self.disc_swap_seen = label.clone();
        if label.is_empty() { return; }
        let face = quick_value_face(&label, true);
        let tex = match self.disc_swap_face {
            Some((tex, _, _)) => { self.gpu.update_face(tex, &face); tex }
            None => self.gpu.create_face(&face),
        };
        self.disc_swap_face = Some((tex, face.w, face.h));
    }

    /// Draws an inline right-aligned toggle value on a GameMenu row (such as
    /// Disc Swap's "DISC 1 / 3"), staying inside the menu pill so it never
    /// overlaps the side cart on wide screens.
    fn draw_game_menu_row_value(&self, items: &[usize], at: usize, selected: usize,
                                (tex, width, height): (slot_gfx::TexId, u32, u32),
                                out: &mut Vec<Draw>) {
        let Some((dy, shows)) = self.menu_row_place(at, items.len()) else { return };
        let top = self.menu_rows_top(items.len().min(self.visible_rows()));
        let fade = self.menu_fade(19);
        let x1 = out_w() as f32 - self.menu_side_room(19, items).unwrap_or(PILL_RIGHT);
        let label_w = items.get(at).and_then(|&l| self.menu_textures.get(l)).map_or(0, |t| t.1) as f32 * 0.79;
        let is_selected = at == selected;
        let right = x1 - 14.0;
        let caret = self.setting_carets[0].1 as f32 + 8.0;
        let from = 37.0 + label_w + 18.0 + caret - slot_ui::MENU_PAD as f32 * 0.79;
        let end = right - if is_selected { 22.0 } else { 0.0 };
        let avail = (end - from).max(1.0);
        let mut scale = 0.79f32;
        if width as f32 * scale > avail {
            scale = (avail / width.max(1) as f32).min(scale);
        }
        let w = width as f32 * scale;
        let h = height as f32 * scale;
        let y = top + dy + 8.0 + (1.0 - fade) * 8.0 + height as f32 * (0.79 - scale) / 2.0;
        let x = (end - w).max(from);
        let alpha = fade * shows * if is_selected { 1.0 } else { menu_look::ROW_REST };
        out.push(Draw::Tex { x, y, w, h, tex, alpha });
        if is_selected {
            let (left_tex, lw, lh) = self.setting_carets[0];
            let (right_tex, rw, rh) = self.setting_carets[1];
            let cy = self.caret_y(y, scale);
            out.push(Draw::Tex { x: x - lw as f32 - 8.0, y: cy,
                w: lw as f32, h: lh as f32, tex: left_tex, alpha: fade * shows });
            out.push(Draw::Tex { x: right - rw as f32, y: cy,
                w: rw as f32, h: rh as f32, tex: right_tex, alpha: fade * shows });
        }
    }

    /// What frames a menu page's rows: its scroll bar, its path line and
    /// title, and its keycap legend. Drawn after the rows and their values,
    /// so a long page's sliding rows pass under it.
    pub(super) fn draw_menu_chrome(&self, heading: usize, count: usize, selected: usize,
                        values: bool, out: &mut Vec<Draw>) {
        let top = self.menu_rows_top(count.min(self.visible_rows()));
        let fade = self.menu_fade(heading);
        // The in-game Screen page leaves the game in view above its rows,
        // and its legend goes either side of the seated cart.
        if self.screen_panel() {
            self.draw_menu_scrollbar(top, count, fade, out);
            if values {
                // B Back | L1 R1 Size; where the screen already has the
                // system's shape there is no size: arrows Change.
                let right = if self.screen_page_sizes() { (self.screen_size_hint, self.screen_key_hints[1]) }
                    else { (self.settings_hints[1], self.screen_key_hints[2]) };
                self.draw_flanking_hints([(self.settings_hints[0], self.screen_key_hints[0]), right], out);
            }
            return;
        }
        self.draw_menu_bands(top, count, out);
        self.draw_menu_scrollbar(top, count, fade, out);
        self.draw_menu_header(self.menu_path(heading), self.menu_textures.get(heading).copied(), fade, out);
        // All menus use the original Slot keycap generator. The paused game
        // screen additionally advertises its active SAVE / LOAD shortcuts.
        let home_hints;
        let hints: &[(slot_gfx::TexId, u32)] = if values && self.android_home_row(selected) {
            // Home Screen: A opens Android's choice of Home app.
            let slot_home = ANDROID_STATUS.load(Ordering::Acquire) & 2 != 0;
            home_hints = [self.settings_hints[0], self.android_home_hints[usize::from(slot_home)]];
            &home_hints
        } else if values {
            // The original Back / Change physical keycap legend.
            &self.settings_hints
        } else if heading == 19 {
            let linked = self.game.as_ref().is_some_and(|session|
                session.linked() || session.requires_relaunch());
            // A paused Link never offers save/load, even in its keycap hints.
            if linked { &self.game_menu_hints[..1] } // B Back only
            else { &self.game_menu_hints }
        } else if heading == 151 && selected >= SAVES_SHARE_ROW {
            // Share Core Saves and Sync Saves with RomM are toggles.
            &self.settings_hints
        } else { &self.menu_hints };
        let gap = if !values && heading == 19 { 15.0 } else { LEGEND_GAP };
        for (tex, w, x) in centred_hints(hints, gap) {
            out.push(Draw::Tex {
                x, y: self.legend_y(), w: w as f32, h: HINT_H as f32,
                tex, alpha: if values { 1.0 } else { fade },
            });
        }
    }

    /// Draw an optional version label on a common vertical centerline and
    /// return the true right edge for the following AVAILABLE glyph.
    pub(super) fn draw_update_value(&self, face: Option<(slot_gfx::TexId,u32,u32)>,
                         x: f32, center_y: f32, alpha: f32, out: &mut Vec<Draw>) -> f32 {
        if let Some((tex,w,h)) = face {
            let scale = (185.0 / w.max(1) as f32).min(0.79);
            let width = w as f32 * scale;
            let height = h as f32 * scale;
            out.push(Draw::Tex {
                x, y: center_y - height / 2.0,
                w: width, h: height, tex, alpha,
            });
            return x + width;
        }
        x
    }

    /// About's DOWNLOADING line, with its percentage once known.
    pub(super) fn set_download_text(&mut self, text: &str) {
        let Some(&(tex, _, _)) = self.menu_textures.get(114) else { return };
        let face = quick_value_face(text, true);
        self.gpu.update_face(tex, &face);
        self.menu_textures[114] = (tex, face.w, face.h);
    }

    pub(super) fn draw_update_status_centered(&self, index: usize, x: f32, center_y: f32,
                                   max_w: f32, alpha: f32, out: &mut Vec<Draw>) {
        let (tex,w,h) = self.menu_textures[index];
        if w == 0 || h == 0 { return; }
        let scale = (max_w / w as f32).min(0.79);
        let height = h as f32 * scale;
        out.push(Draw::Tex {
            x, y: center_y - height / 2.0,
            w: w as f32 * scale, h: height, tex, alpha,
        });
    }

    pub(super) fn draw_overlay(&self, out: &mut Vec<Draw>) {
        self.draw_overlay_with_row(out,None);
    }

    pub(super) fn draw_overlay_with_row(&self, out: &mut Vec<Draw>,shelf_row:Option<std::ops::Range<usize>>) {
        if self.draw_shelves_overlay(out,shelf_row) { return; }
        // Light and Original: the pages' text turns dark on their light grounds.
        let ink = self.menu_ink();
        if ink.is_some() { out.push(Draw::Ink(ink)); }
        let start = out.len();
        self.pill_band.set(None);
        self.draw_overlay_page(out);
        // All ordinary full-screen menu legends share this line, including
        // Cart Studio and RomM. Fade only the hint sprites, not menu rows
        // or the footer background. No input state is changed.
        let hints_alpha=self.menu_feedback_alpha();
        if hints_alpha<1.0 {
            let legend=self.legend_y();
            for draw in &mut out[start..] {
                if let Draw::Tex {y,h,alpha,..}=draw {
                    if (*y-legend).abs()<0.5 && (*h-HINT_H as f32).abs()<0.5 {
                        *alpha*=hints_alpha;
                    }
                }
            }
        }
        if ink.is_some() {
            self.theme_hints(start, out);
            out.push(Draw::Ink(None));
        }
        // The in-game Screen page stays white over the game; on Light's or
        // Original's bar its chosen row takes the theme's ink (Siham
        // 2026-11-16: white on the light bar couldn't be read).
        if self.screen_panel() {
            if let (Some(theme), Some([x0, x1, y, h])) = (menu_style::ink_map(), self.pill_band.get()) {
                let pill: Vec<slot_gfx::TexId> = self.menu_pill.iter().map(|p| p.0).collect();
                let tail = out.split_off(start);
                for draw in tail {
                    match draw {
                        Draw::Tex { x, y: ty, w, h: th, tex, .. }
                            if !pill.contains(&tex)
                                && (ty + th / 2.0) > y && (ty + th / 2.0) < y + h
                                && x + w / 2.0 > x0 && x + w / 2.0 < x1 => {
                            out.push(Draw::Ink(Some(theme)));
                            out.push(draw);
                            out.push(Draw::Ink(None));
                        }
                        _ => out.push(draw),
                    }
                }
            }
        }
    }

    pub(super) fn draw_overlay_page(&self, out: &mut Vec<Draw>) {
        match self.overlay {
            ShelfOverlay::None | ShelfOverlay::Shelves { .. } => {}
            ShelfOverlay::Menu { row } => {
                let items = [1, 2, 3, 48, 25, 31];
                self.draw_original_style_menu(0, &items, row, out);
                if self.update_status == 1 {
                    // A butter-yellow capsule at the right of About's row,
                    // a little before its › so they never touch, in its own
                    // colours on every theme and wallpaper (Siham 2026-11-17).
                    let x1 = out_w() as f32 - self.menu_side_room(0, &items).unwrap_or(PILL_RIGHT);
                    let chevron = (x1 - 14.0 - self.menu_opens.1 as f32 * 0.79).round();
                    let label_end = (37.0 + self.menu_textures[31].1 as f32 * 0.79).round() + 16.0;
                    let (tex, w, h) = self.update_badge;
                    let right = chevron - 12.0;
                    let scale = ((right - label_end) / w.max(1) as f32).min(1.0);
                    if w > 0 && scale >= 0.6 {
                        let (w, h) = (w as f32 * scale, h as f32 * scale);
                        let centre = settings_row_top(6) + 5.5 * QUICK_PITCH;
                        let ink = self.menu_ink();
                        if ink.is_some() { out.push(Draw::Ink(None)); }
                        out.push(Draw::Tex {
                            x: (right - w).round(), y: (centre - h / 2.0).round(), w, h, tex,
                            alpha: self.menu_fade(0),
                        });
                        if ink.is_some() { out.push(Draw::Ink(ink)); }
                    }
                }
            }
            ShelfOverlay::Library { row } => {
                let values = self.library_value_faces();
                let scales = self.value_row_scales(&LIBRARY_ROWS, &values);
                self.draw_menu_rows(5, &LIBRARY_ROWS, row, &scales, out);
                self.draw_page_values(5, &LIBRARY_ROWS, row, &values, &scales, out);
                self.draw_menu_chrome(5, LIBRARY_ROWS.len(), row, false, out);
            }
            ShelfOverlay::SavesStates { row } => {
                let values = self.saves_value_faces();
                let scales = self.value_row_scales(&SAVES_ROWS, &values);
                self.draw_menu_rows(151, &SAVES_ROWS, row, &scales, out);
                self.draw_page_values(151, &SAVES_ROWS, row, &values, &scales, out);
                self.draw_menu_chrome(151, SAVES_ROWS.len(), row, false, out);
            }
            ShelfOverlay::Settings { row } => {
                self.draw_original_style_menu(26, settings_rows(), row, out);
            }
            ShelfOverlay::GeneralSettings { row } => {
                self.draw_settings_menu(82, &INTERFACE_PAGE_ROWS, row, &INTERFACE_PAGE_KEYS, out);
            }
            ShelfOverlay::WallpaperSettings { row } => {
                let (rows, keys) = self.wallpaper_rows();
                self.draw_settings_menu(148, &rows, row.min(rows.len() - 1), &keys, out);
            }
            ShelfOverlay::InterfaceSettings { row } => {
                let (rows, keys) = interface_rows();
                self.draw_settings_menu(59, rows, row, keys, out);
            }
            ShelfOverlay::RotateSettings { row } => {
                self.draw_settings_menu(147, &ROTATE_ROWS, row, &ROTATE_KEYS, out);
            }
            ShelfOverlay::EmulationSettings { row } => {
                self.draw_settings_menu(50, &[51, 52, 55], row, &[10, 11, 12], out);
            }
            ShelfOverlay::PauseEmulationSettings { row } => {
                // One value per visible row, from the same list as the rows.
                let (rows, keys) = self.pause_emulation();
                self.draw_settings_menu(50, &rows, row, &keys, out);
                // Identify the selected core without changing Slot's menu
                // layout or existing keycap typography.
                let (tex, w, h) = self.emulation_core_labels[self.selected_emulation_core().index()];
                // Match text_fit's 0.79x header scale and exactly the heading
                // baseline at y=33; right align to the same 32px inset.
                // Core names are short enough to never overlap the left title.
                let scale = 0.79f32;
                let fade = slot_ui::ease(
                    (self.menu_opened.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0));
                out.push(Draw::Tex {
                    x: out_w() as f32 - 32.0 - w as f32 * scale, y: menu_look::TITLE_Y,
                    w: w as f32 * scale, h: h as f32 * scale,
                    tex, alpha: menu_look::ROW_REST * fade,
                });
            }
            ShelfOverlay::ScreenSettings { row } => {
                let rows:Vec<usize>=self.shelf_systems().into_iter().map(Self::screen_title).collect();
                self.draw_original_style_menu(117,&rows,row.min(rows.len().saturating_sub(1)),out);
            }
            ShelfOverlay::ScreenSystemSettings {platform,row} => {
                let rows=self.page_rows(platform);
                let keys=self.page_keys(platform);
                self.draw_settings_menu(Self::screen_title(platform),&rows,row,&keys,out);
            }
            ShelfOverlay::GameplaySettings { row } => {
                self.draw_settings_menu(33, &GAMEPLAY_ROWS, row, &GAMEPLAY_KEYS, out);
            }
            ShelfOverlay::About { row } => {
                // The native KONKR sticker stays intact, shifted up to make room
                // for two transparent menu rows and a non-focusable status line.
                out.push(Draw::Rect {
                    x: 0.0, y: 0.0, w: out_w() as f32, h: OUT_H as f32,
                    colour: menu_ground(),
                });
                // Narrower than the 720 of the KONKR's 3:2 (4:3 640, Retroid
                // Pocket Classic 552, 1:1 480): the sticker shrinks to the
                // width and the rows keep their right margin. It once went
                // off-screen there: (out_w - STICKER_W) wrapped as a u32.
                let width = out_w() as f32;
                let narrower = (width - 720.0).min(0.0);
                if let Some(tex) = self.about_texture {
                    let (x, y, w, h) = about_sticker_box();
                    // A soft shadow under it and a light edge round it: the
                    // dark sticker stands out on every theme's ground
                    // (Siham 2026-11-15).
                    // Both follow its shape, socket notch included: the
                    // sticker itself, inked flat black, then flat white.
                    let flat = |c: f32| Draw::Ink(Some(slot_gfx::InkMap { paper: [c; 3], ink: [c; 3] }));
                    let grown = |g: f32, dy: f32, alpha: f32| Draw::Tex {
                        x: x - g, y: y - g + dy, w: w + 2.0 * g, h: h + 2.0 * g, tex, alpha };
                    out.push(flat(0.0));
                    for (grow, alpha) in [(6.0f32, 0.07f32), (4.0, 0.10), (2.0, 0.16)] {
                        out.push(grown(grow, 4.0, alpha));
                    }
                    out.push(flat(1.0));
                    out.push(grown(1.5, 0.0, 0.26));
                    out.push(Draw::Ink(None));
                    // The device's sticker, as printed, in every theme.
                    out.push(Draw::Tex { x, y, w, h, tex, alpha: 1.0 });
                    out.push(Draw::Ink(self.menu_ink()));
                }
                let fade = slot_ui::ease(
                    (self.menu_opened.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0));
                let top = about_row_top();
                self.draw_menu_cursor(top, row, 2, out_w() as f32 - PILL_RIGHT, fade, out);
                let lit = |chosen: bool| if chosen { fade } else { menu_look::ROW_REST * fade };
                self.text_fit(if about_primary_action(self.update_status) == 21 {110} else {95},
                    37.0, top + 8.0, 590.0 + narrower, lit(row == 0), out);
                // Automatic Checks has all the room up to its On / Off: a
                // fixed room shrank it on narrow screens (Siham 2026-11-15).
                let auto_x = 592.0 + narrower;
                self.text_fit(98, 37.0, top + QUICK_PITCH + 8.0, auto_x - 12.0 - 37.0, lit(row == 1), out);
                self.text_fit(if self.update_auto {105}else{104},
                    auto_x, top + QUICK_PITCH + 8.0, 95.0, lit(row == 1), out);
                // Equal first-pixel baselines: the third status line begins
                // exactly one QUICK_PITCH after the second line, rather than
                // being vertically centered using a different offset.
                // Its optional version is still centered against AVAILABLE.
                let status_top = top + 2.0 * QUICK_PITCH + 8.0;
                if matches!(self.update_status, 1 | 5) {
                    let (label_w, label_h) = {
                        let (_, w, h) = self.menu_textures[115];
                        (w.max(1) as f32, h as f32)
                    };
                    let status_center = status_top +
                        label_h * (0.79f32.min((420.0 + narrower) / label_w)) / 2.0;
                    let right = self.draw_update_value(self.update_version_face,
                        37.0, status_center, 0.90 * fade, out);
                    self.draw_update_status_centered(115, right + 17.0,
                        status_center, 600.0 + narrower - right, 0.78 * fade, out);
                } else {
                    let status = match self.update_status {
                        2 => 112, 3 => 114, 4 => 113, _ => 111,
                    };
                    let (_, w, h) = self.menu_textures[status];
                    let status_center = status_top +
                        h as f32 * (0.79f32.min((610.0 + narrower) / w.max(1) as f32)) / 2.0;
                    self.draw_update_status_centered(status, 37.0,
                        status_center, 610.0 + narrower, 0.78 * fade, out);
                }
                let hints = [self.menu_hints[0], self.menu_hints[1], self.about_logs_hint];
                for (tex,w,x) in centred_hints(&hints, LEGEND_GAP) {
                    out.push(Draw::Tex {
                        x, y: 427.0, w: w as f32, h: HINT_H as f32,
                        tex, alpha: fade,
                    });
                }
            }
            // Waiting out a second slot. tap: the paused game, no menu yet.
            ShelfOverlay::GameMenu { .. } if self.menu_reveal_at.is_some_and(|at| Instant::now() < at) => {}
            ShelfOverlay::GameMenu { row } => {
                let relaunch = self.game.as_ref().is_some_and(GameSession::requires_relaunch);
                let pause_rows = self.game_menu_rows();
                let indices: Vec<usize> = pause_rows.iter()
                    .map(|item| pause_row_text(*item, relaunch)).collect();
                let disc_row = pause_rows.iter().position(|&item| item == PauseRow::DiscSwap);
                self.draw_menu_rows(19, &indices, row, &[], out);
                if let (Some(at), Some(face)) = (disc_row, self.disc_swap_face.filter(|_| !self.disc_swap_seen.is_empty())) {
                    self.draw_game_menu_row_value(&indices, at, row, face, out);
                }
                self.draw_menu_chrome(19, indices.len(), row, false, out);
            }
            ShelfOverlay::PauseSettings { row } => {
                self.draw_original_style_menu(26, self.pause_settings_rows(), row, out);
            }
            ShelfOverlay::PauseScreenSettings { row } => {
                let items=self.pause_screen_page_rows();
                let keys: Vec<usize>=(0..items.len())
                    .filter_map(|index|self.pause_screen_page_key(index)).collect();
                self.draw_settings_menu(32, &items, row, &keys, out);
            }
            ShelfOverlay::PauseGameplaySettings { row } => {
                let (rows, keys) = self.pause_gameplay();
                self.draw_settings_menu(33, &rows, row, &keys, out);
            }
            ShelfOverlay::Multiplayer => self.draw_multiplayer(out),
            ShelfOverlay::CartStudio => self.draw_cart_studio(out),
            ShelfOverlay::CartLibrary => self.draw_cart_library(out),
            ShelfOverlay::Apps => self.draw_apps(out),
            ShelfOverlay::Romm => self.draw_romm(out),
            ShelfOverlay::ControlsSettings { .. } | ShelfOverlay::ControlsPort { .. }
            | ShelfOverlay::LayoutPorts { .. } | ShelfOverlay::LayoutPort { .. }
            | ShelfOverlay::Hotkeys { .. } | ShelfOverlay::Cheats { .. }
            | ShelfOverlay::Organizer { .. } =>
                self.draw_controls(out),
            ShelfOverlay::Core => {
                if self.disc_picker.is_some() {
                    self.draw_disc_picker(out);
                } else {
                    self.draw_original_core_picker(out);
                }
            }
            ShelfOverlay::States => {
                // Rendered separately as full-screen original Slot Polaroids.
            }
        }
    }

    // 400ms hold then the original accelerated 110/85/65/50ms repeat
    // in Slot-owned menus. Android key repeats are filtered at MainActivity.
    pub(super) fn tick_menu_repeat(&mut self) {
        let Some((key,due,count))=self.menu_held else {return};
        if matches!(self.overlay,ShelfOverlay::None) {
            self.menu_held=None;
            return;
        }
        let now=self.born.elapsed().as_millis() as u64;
        if now<due {return;}
        const GAPS:[u64;4]=[110,85,65,50];
        self.menu_held=Some((key,now+GAPS[count.min(3)],count+1));
        self.menu_repeat_dispatch=true;
        self.handle(Input::Key(key,true));
        self.menu_repeat_dispatch=false;
    }
}
