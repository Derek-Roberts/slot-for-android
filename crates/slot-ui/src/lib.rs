mod art;
mod drop_shadow;
mod wallpaper_scale;
pub mod bitmaps;
pub mod fit_overlay;
pub mod watomsk;
pub mod own_overlay;
mod native_assets;
pub use native_assets::{native_png, native_rgba, native_w, native_h, refit_band, refit_console_mouth, seal_slot_front, slot_mouth_width, NATIVE_W, NATIVE_H};
pub use art::cover;
pub use art::decode_png_bytes as decode_png;
mod backdrop;
pub mod mosaic;
pub use mosaic::{blur_wallpaper, mosaic_ground, mosaic_native, MosaicLook};
mod barcode;
mod battery;
mod board;
mod cart;
pub mod cartridge_shadow;
pub mod hand;
pub mod sticker_curl;
pub mod label_scenes;
mod clock;
mod lid_clock;
pub use lid_clock::{analog_clock_face, clock_hours_minutes};
pub mod density;
pub mod disc_burn;
mod draw;
mod footer;
mod home;
mod home_art;
mod home_material;
pub mod logo_label;
mod hud;
mod icon;
mod link_art;
mod net_switch;
pub mod link_hardware;
mod plate;
mod polaroids;
mod power_menu;
mod quick_menu;
mod rebuild;
mod refusal;
mod shelf;
mod shell;
mod silhouette;
mod slot_chrome;
mod sticker;
pub mod text;
pub mod menu_style;
pub mod themes;
mod button_art;
mod hold_ring;
mod task_pill;
mod ra_card;
mod toast;

pub use backdrop::{bezel_face, blur_background, blur_background_native, default_background, default_background_native, draw_backdrop, draw_ground_tinted, top_line_luma, wallpaper_face, wallpaper_face_native, LIGHT_WALLPAPER};
pub use barcode::{code39, CODE39_NARROW, CODE39_WIDE};
pub use battery::{battery_low, draw_gauge, draw_status_gauge, low_battery_badge, status_gauge_width, BADGE_H, BADGE_W, BOLT_PX, GAUGE_H, GAUGE_W, LOW_PERCENT, LOW_RED, VERY_LOW_PERCENT, WALL};
pub use board::{
    board_at, board_face, board_face_three, three_chips, three_pak_chip_face, ThreeChips, pak_chip_face, home_chip_face, home_mould_chip_face, board_layout_body, lid_rest_body, picker_span_body, shelf_cart_body, board_layout, board_toward, BoardLayout, board_from, board_zoom, chip_face, chip_shadow_face, grown, lid_at,
    lid_from, lid_rest, lid_toward, lift_of, on_board, padded, pak_marking_face, picker_span, rom_marking, rom_marking_face, shelf_cart, shelf_cart_at, shelf_cart_for,
    slide_of, socket_face, Placed, BOARD_H, BOARD_W, board_x, BOARD_Y, CHIP_H, CHIP_TIP, CHIP_U,
    CHIP_V, CHIP_W, HOP_LIFT, LID_TURN, ROM_H, ROM_W, ROM_X, ROM_Y, SHADOW_H, SHADOW_W,
    SLIDE_SHARE, SLIDE_UP, SOCKET_H, SOCKET_U, SOCKET_V, SOCKET_W, TURN_PAD,
};
pub use cart::{
    bare_face, hand_reveal, label_well, HandReveal,
    cart_box, cart_box_for, shelf_box_for, generated_label_art, handwritten_label_art, label_art_from_rgba, logo_label_art, body_box, body_of, body_seated_box, platform_body, seated_box_for, home_cart_shadow, Body, cart_face, cart_face_with, cart_face_with_material, clear_cart_faces, lid_face, cart_interior, cart_backing, is_clear, cart_shadow, clean_label, gb_cart_shadow, gb_label_panel,
    gb_shell_of, label_colour, label_panel, label_rect, label_size, label_tags, label_text, seated_box,
    CartFace, CART_H, CART_W, GB_CART_H, GB_CART_W, GB_LABEL_H, GB_LABEL_W, GB_LABEL_X, GB_LABEL_Y,
    LABEL_H, LABEL_W, LABEL_X, LABEL_Y,
};
pub use home::{board_cores, cart_opens, home_mould_of, home_shell, is_test_cart, title_key, HomeMould, TEST_CART_SCHEME, HOME_CART_W};
pub use clock::{clock_label, date_time_text, hhmm, set_clock_hint_face, ClockPicker, Field};
pub use density::Face;
pub use drop_shadow::{soft_shadow, soft_shadow_of, DropShadow, SoftShadow};
pub use shelf::{DROP_DY, EDIT_RAISE, GHOST_ALPHA, REMOVE_FADE_S};
pub use draw::{Draw, TexId, OUT_H, out_w};
pub use footer::{draw_footer, draw_footer_with_ink, draw_status_clock, draw_status_clock_grown, footer_ink, Printed};
pub use hud::{
    badge_at, ff_badge, FfState, Hud, HudKind, LinkBadge, Millis, HUD_ICON_PX, HUD_INK, HUD_MS,
    LINK_HOST_INK, LINK_JOIN_INK, PLATE_H,
};
pub use icon::{badge_face, icon_box, icon_face, star_face, Badge, Icon};
pub use link_art::{
    link_art, link_marks, LinkArt, LinkMarks, ADAPTER_BASE_X, ADAPTER_BASE_Y, ADAPTER_H, ADAPTER_W, ARCS, ARROW_H,
    ARROW_LEFT_X, ARROW_RIGHT_X, ARROW_W, ARROW_Y, CLICKS_H, CLICKS_W, CLICKS_X, CLICKS_Y, PLUG_H,
    PLUG_TIP_X, PLUG_W, PORT_H, PORT_W, PORT_Y,
};
pub use plate::{
    arrows_hint_face, arrows_hint_face_ink, hint_face_ink, hint_label_x, arrows_label_x, arrows_hint_width, cap_width, centred_hints, hint_face, hint_quad, hint_row,
    hint_width, title_face, title_line_face, title_line_face_within, title_line_window, word_face, word_ink, word_ink_scaled, word_width, platform_name_face, PLATFORM_NAME_SCALE,
    onboarding_instruction_face, onboarding_note_face, onboarding_max_w,
    Hint, UndoFace, ARROW_GAP, CAP, CAP_GAP,
    HINT_EDGE, HINT_GAP, HINT_H, LEGEND_GAP, TITLE_H, TITLE_W,
};
pub use polaroids::{
    photo_face, PhotoFace, Polaroids, CONFIRM_LEGEND, CONFIRM_TITLE, DOT, LEGEND, PHOTO_H, PHOTO_W,
};
pub use power_menu::{menu_face, PowerChoice, MENU_PAD};
pub use quick_menu::{
    quick_value_width, quick_value_width_within, quick_face_width, quick_value_face_within,
    quick_caret_face, quick_caret_mid, quick_label_face, quick_legend_faces, quick_value_face, QuickMenu,
    QuickMenuFaces, QuickRow, QuickValue, QUICK_EDGE, QUICK_PITCH, QUICK_SPLIT, QUICK_TOP,
};
pub use rebuild::{rebuild_count_face, rebuild_title_face, RebuildScreen};
pub use refusal::Refusal;
pub use shelf::{feel as shelf_feel, foot_y, rest_y, set_shelf_slack, CartFx, Shelf};
pub use shell::{
    gb_table_shells, gb_shell_from_header, gba_shell_for, lookup_order_is_exact_then_family_then_default, shell_for,
    shell_presets, system_swatches, table_keys, Finish, Shell, Swatch, DEFAULT_SHELL, FUN_SWATCHES, DMG_SHELL, DUAL_MODE_SHELL,
    GB_CLEAR_SHELL,
};
pub use silhouette::{gb_silhouette, silhouette, GbShell};
pub use net_switch::{
    net_switch_face, NetPart, NET_ICON, NET_ICON_X, NET_ICON_Y, NET_KNOB_H, NET_KNOB_W, NET_KNOB_X,
    NET_KNOB_Y, NET_SWITCH_H, NET_SWITCH_W,
};
pub use slot_chrome::{
    draw_empty_slot, draw_empty_slot_closed, draw_empty_slot_with, draw_slot_name, draw_slot_title, draw_slot_title_scrolled, slot_title_travel, shelf_feedback_y, shelf_feedback_gap, draw_platform_name, ease, edge, housing, opening, recess,
    set_theme, CloserKind, SlotChrome, SlotCloser,
    ALERT_PX, LIP_H, MOUTH_H, MOUTH_W,
};
pub use sticker::{
    draw_sticker, head_rows, sticker_face, sticker_face_handheld, sticker_face_handheld_w, sticker_face_konkr, sticker_lines, StickerFields, COPYRIGHT, CREDITS, DC,
    HOME, ORIGIN, STICKER_H, STICKER_MIN_W, STICKER_W,
};
pub use button_art::{key_art, BUTTON_H};
pub use hold_ring::{hold_ring_face, HOLD_RING};
pub use ra_card::{ra_card_face, ra_card_width, ra_card_motion, ra_line_alpha, ra_dots, ra_dot_face, ra_dot_alpha, ra_indicator_badge, ra_progress_face, RA_SPACING, RA_INDICATOR, RA_PROGRESS_MS, RaCard, RaBadge, RaSync,
    RA_BADGE, RA_BAR, RA_CARD_H, RA_PHASE_MS, RA_HOLD_MS, RA_TOTAL_MS, RA_FOLD_MS, RA_LINE_TOTAL_MS};
pub use task_pill::{task_pill_face, task_pill_success_face, feedback_pill_face, hidden_badge_face, shelf_feedback_mix, FeedbackGlyph, FeedbackTone, TASK_PILL_H, FEEDBACK_PILL_H, FEEDBACK_TEXT_PX};
pub use toast::{shader_toast_face, toast_box, toast_face, toast_rect, Toast};
