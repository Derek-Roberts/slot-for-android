#!/usr/bin/env python3
"""slot.'s PlayStation 1 (PSX) circular CD mould, console slot bar, and shelf
wallpaper mask, generated deterministically with the Python standard library.

    python3 tools/psx-mould/make.py

Writes:
  - assets/home/psx_neutral.png         (936x936 RGBA, 3x of 312x312)
  - assets/home/psx_silhouette.png      (936x936 RGBA, circular ring w/ spindle hole)
  - assets/home/psx_opacity.png         (936x936 RGBA, red-channel clear opacity map)
  - assets/home/psx_board.png           (936x936 RGBA, black PS1 optical underside)
  - assets/home/psx_board_battery.png   (936x936 RGBA, same optical underside)
  - assets/home/psx_shell.svg           (312x312 SVG annular back shell)
  - assets/home/psx_chip.svg            (312x312 empty SVG, single_core in Phase 1)
  - assets/home/slot_front_psx{,_dark,_light}.png  (2160x174 RGBA)
  - assets/home/slot_back_psx{,_dark,_light}.png   (2160x174 RGBA)
  - assets/wallpapers/PSX.png           (2048x2048 8-bit grayscale mosaic mask)

The disc geometry matches HomeMould::Psx in crates/slot-ui/src/home_art.rs
and label_frame(HomeMould::Psx, ...) in crates/slot-ui/src/cart.rs.
"""
import math
import random
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HOME_OUT = ROOT / "assets" / "home"
WALL_OUT = ROOT / "assets" / "wallpapers"

# Logical disc geometry (312x312, 3x masters = 936x936).
W = 312
H = 312
K = 3
CX = W / 2.0        # 156.0
CY = H / 2.0        # 156.0
R_OUTER = 154.0     # outer polycarbonate rim (leaves 2 logical px AA margin)
R_PRINT_OUT = 151.0 # outer printable label boundary (slim 3 px edge bevel, label well 2..310)
R_PRINT_IN = 32.0   # inner printable label boundary (matches real PS1 CD hub proportion)
R_CLAMP = 29.0      # outer edge of translucent polycarbonate clamping ring
R_STACK = 26.0      # subtle stacking ring ridge inside clamping area
R_HOLE = 22.0       # hollow center spindle hole radius

# Slot bar logical geometry (720x58, 3x masters = 2160x174).
# Top-down open PlayStation 1 console view (mirrored/upside-down from front):
#   - Flanking shoulders reach y=0; center lid panel notches down to y=NOTCH_Y.
#   - OPEN button (upside-down) left of center seam, POWER + LED + RESET right.
#   - Circular open CD bay curves up to y=14 and opens off the bottom edge.
#   - Partially-obscured laser pickup lens sits just left of center at bottom edge.
# All seams, buttons, and bay stay strictly inside x in [200..520] (refit_band).
BAR_W = 720
BAR_H = 58
BAR_NOTCH_Y = 6.0
BAR_SEAM_L = 246.0
BAR_SEAM_R = 474.0
BAR_BAY_CX = 360.0
BAR_BAY_CY = 152.0
BAR_BAY_R = 138.0
BAR_LENS_X = 340.0
BAR_LENS_Y = 60.0


def clamp(v, lo, hi):
    if v < lo:
        return lo
    if v > hi:
        return hi
    return v


def clamp_u8(v):
    iv = int(round(v))
    if iv < 0:
        return 0
    if iv > 255:
        return 255
    return iv


def smoothstep(edge0, edge1, x):
    if edge1 == edge0:
        return 0.0 if x < edge0 else 1.0
    t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def write_png(path, width, height, data, color_type):
    """Write an 8-bit PNG (color_type=6 RGBA or color_type=0 Grayscale)."""
    bpp = 4 if color_type == 6 else 1
    stride = width * bpp
    assert len(data) == stride * height

    def chunk(ctype, payload):
        crc = zlib.crc32(ctype + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)

    # Use Sub filter (type 1) for RGBA, None (type 0) for Grayscale — fast and compact.
    raw = bytearray((stride + 1) * height)
    mv = memoryview(data)
    out_pos = 0
    for y in range(height):
        raw[out_pos] = 0
        raw[out_pos + 1:out_pos + 1 + stride] = mv[y * stride:(y + 1) * stride]
        out_pos += 1 + stride

    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=6)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(png)


def hash2(x, y):
    """Deterministic pixel noise in [-1.0, 1.0]."""
    h = (x * 374761393 + y * 668265263) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    h = (h ^ (h >> 16)) & 0xFFFFFFFF
    return (h / 2147483647.5) - 1.0


def generate_disc_assets():
    """Generate psx_neutral, psx_silhouette, psx_opacity, psx_board(_battery), and SVGs."""
    pw, ph = W * K, H * K
    neutral = bytearray(pw * ph * 4)
    sil = bytearray(pw * ph * 4)
    opac = bytearray(pw * ph * 4)
    board = bytearray(pw * ph * 4)

    cx_p = CX * K
    cy_p = CY * K
    inv_k = 1.0 / K
    aa = 0.55  # smooth anti-alias half-width in logical pixels (~1.65 px at 3x)

    # Precompute light direction (from top-left at ~-135 deg)
    lx_dir = -0.70710678
    ly_dir = -0.70710678

    for py in range(ph):
        dy_l = (py + 0.5 - cy_p) * inv_k
        dy2 = dy_l * dy_l
        row_off = py * pw * 4
        for px in range(pw):
            dx_l = (px + 0.5 - cx_p) * inv_k
            r = math.sqrt(dx_l * dx_l + dy2)
            idx = row_off + px * 4

            # Outer and inner spindle-hole smooth coverage
            cov_out = clamp((R_OUTER - r) / (2.0 * aa) + 0.5, 0.0, 1.0)
            cov_in = clamp((r - R_HOLE) / (2.0 * aa) + 0.5, 0.0, 1.0)
            disc_cov = cov_out * cov_in

            if disc_cov <= 0.0:
                # Fully transparent outside the disc and inside the center spindle hole.
                # opacity PNG has alpha=255, red=0 (matches android_opacity.png convention).
                opac[idx + 3] = 255
                continue

            # Normalized radial vector & lighting dot product (top-left light source)
            inv_r = 1.0 / max(r, 1e-5)
            nx = dx_l * inv_r
            ny = dy_l * inv_r
            lit = nx * lx_dir + ny * ly_dir  # +1 top-left, -1 bottom-right
            angle = math.atan2(dy_l, dx_l)

            # Anisotropic optical CD sheen (two bright opposing radial wedges)
            sheen1 = math.cos(2.0 * (angle + 0.62))
            sheen2 = math.cos(4.0 * (angle - 0.35))
            aniso = 0.72 * sheen1 + 0.28 * sheen2

            # ---- 1. Silhouette ----
            sa = clamp_u8(disc_cov * 255.0)
            sil[idx] = 255
            sil[idx + 1] = 255
            sil[idx + 2] = 255
            sil[idx + 3] = sa

            # ---- 2. Neutral Front Shell (around 128 neutral grey for Overlay blend) ----
            # Soft directional fall across the disc face
            base_grad = -dy_l * 0.032 - dx_l * 0.014
            grain = hash2(px, py) * 1.6

            if r < R_CLAMP:
                # Slim translucent polycarbonate clamping ring (r = 22..29)
                luma = 132.0 + base_grad + 10.0 * aniso + 6.0 * lit + grain * 0.5
                alpha_f = 0.72 + 0.06 * abs(aniso)

                # Inner spindle hole bevel (r = 22..24.2)
                if r < R_HOLE + 2.2:
                    t_hole = 1.0 - smoothstep(R_HOLE + 0.2, R_HOLE + 2.2, r)
                    luma += t_hole * (-18.0 * lit + 8.0)
                    alpha_f = max(alpha_f, 0.72 + 0.20 * t_hole)

                # Subtle concentric stacking ring ridge around r = 26.0
                d_stack = abs(r - R_STACK)
                if d_stack < 1.3:
                    t_st = 1.0 - smoothstep(0.3, 1.3, d_stack)
                    ridge_sign = 1.0 if r < R_STACK else -1.0
                    luma += t_st * (14.0 * lit * ridge_sign + 6.0)
                    alpha_f = max(alpha_f, 0.72 + 0.16 * t_st)

                # Subtle step at r = 28..29 where polycarbonate meets mirror ring
                if r > R_CLAMP - 1.0:
                    t_step = smoothstep(R_CLAMP - 1.0, R_CLAMP, r)
                    luma -= 10.0 * t_step
                    alpha_f = alpha_f * (1.0 - t_step) + 0.94 * t_step

                nl = clamp_u8(luma)
                na = clamp_u8(disc_cov * alpha_f * 255.0)
                op_val = clamp_u8(150.0 + 30.0 * (alpha_f - 0.72) / 0.22 + abs(luma - 132.0) * 0.3)
            elif r < R_PRINT_IN:
                # Slim metallic mirror hub band (r = 29..32)
                ring_wave = math.sin(r * 3.0) * 2.0
                mirror_flare = 16.0 * (aniso ** 3 if aniso > 0 else -((-aniso) ** 3))
                luma = 152.0 + 14.0 * aniso + mirror_flare + 6.0 * lit + ring_wave + grain * 0.3
                if r < R_CLAMP + 0.8:
                    t = 1.0 - smoothstep(R_CLAMP, R_CLAMP + 0.8, r)
                    luma -= 18.0 * t
                if r > R_PRINT_IN - 0.9:
                    t = smoothstep(R_PRINT_IN - 0.9, R_PRINT_IN, r)
                    luma -= 14.0 * t
                nl = clamp_u8(luma)
                na = sa
                op_val = clamp_u8(206.0 + abs(luma - 152.0) * 0.3)
            elif r < R_PRINT_OUT:
                # Smooth printable CD face (r = 32..151), centered cleanly at 128!
                # Gentle anisotropic silkscreen/lacquer sheen + ultra-subtle concentric micro-grooves
                micro = math.sin(r * 4.5) * 1.1
                luma = 128.0 + base_grad + 11.5 * aniso + 4.0 * lit + micro + grain
                if r < R_PRINT_IN + 1.0:
                    t = 1.0 - smoothstep(R_PRINT_IN, R_PRINT_IN + 1.0, r)
                    luma += 8.0 * t * (0.5 + 0.5 * lit)
                nl = clamp_u8(luma)
                na = sa
                op_val = clamp_u8(176.0 + abs(luma - 128.0) * 0.45)
            else:
                # Slim outer polycarbonate rim & bevel (r = 151..154)
                luma = 128.0 + base_grad + 8.0 * aniso + 4.0 * lit + grain * 0.5
                if r > R_OUTER - 2.6:
                    t_edge = smoothstep(R_OUTER - 2.6, R_OUTER - 0.4, r)
                    luma += t_edge * (20.0 * lit + 6.0)
                nl = clamp_u8(luma)
                # Slight translucency on the outermost 1.5 px clear rim edge
                rim_a = 1.0 - 0.16 * smoothstep(R_OUTER - 1.5, R_OUTER - 0.3, r)
                na = clamp_u8(disc_cov * rim_a * 255.0)
                op_val = clamp_u8(168.0 + abs(luma - 128.0) * 0.4)

            neutral[idx] = nl
            neutral[idx + 1] = nl
            neutral[idx + 2] = nl
            neutral[idx + 3] = na

            opac[idx] = op_val
            opac[idx + 1] = op_val
            opac[idx + 2] = op_val
            opac[idx + 3] = 255

            # ---- 3. Optical PlayStation Black Underside (psx_board.png) ----
            # Iconic obsidian-black PS1 data layer with subtle purple/indigo/cyan optical diffraction
            if r < R_CLAMP:
                # Dark smoked polycarbonate clamping ring
                bl = 42.0 + 14.0 * aniso + 10.0 * lit
                ba = clamp_u8(disc_cov * 0.70 * 255.0)
                if abs(r - R_STACK) < 2.0:
                    t_st = 1.0 - smoothstep(0.4, 2.0, abs(r - R_STACK))
                    bl += t_st * 26.0 * (1.0 if r < R_STACK else -1.0) * lit
                br = clamp_u8(bl)
                bg = clamp_u8(bl + 1.0)
                bb = clamp_u8(bl + 4.0)
            elif r < R_PRINT_IN:
                # Dark reflective inner hub mirror band
                bl = 58.0 + 26.0 * aniso + 14.0 * lit
                br = clamp_u8(bl * 0.94)
                bg = clamp_u8(bl * 0.96)
                bb = clamp_u8(bl * 1.06)
                ba = sa
            else:
                # Deep PlayStation black optical data surface with iridescent radial flare
                flare = max(0.0, aniso) ** 2.2
                # Subtle track lead-in/lead-out rings
                tracks = math.sin(r * 3.1) * 1.4
                # Spectral shift along the diffraction wedge
                spec_phase = (angle * 3.0 + r * 0.045)
                irid_r = flare * (24.0 + 18.0 * math.sin(spec_phase))
                irid_g = flare * (20.0 + 16.0 * math.sin(spec_phase + 2.1))
                irid_b = flare * (42.0 + 26.0 * math.sin(spec_phase + 4.2))
                base_b = 18.0 + 5.0 * lit + tracks
                if r > R_OUTER - 3.2:
                    t_e = smoothstep(R_OUTER - 3.2, R_OUTER - 0.5, r)
                    base_b += t_e * (26.0 * lit + 8.0)
                br = clamp_u8(base_b + irid_r)
                bg = clamp_u8(base_b + 1.0 + irid_g)
                bb = clamp_u8(base_b + 4.0 + irid_b)
                ba = sa

            board[idx] = br
            board[idx + 1] = bg
            board[idx + 2] = bb
            board[idx + 3] = ba

    write_png(HOME_OUT / "psx_neutral.png", pw, ph, neutral, 6)
    write_png(HOME_OUT / "psx_silhouette.png", pw, ph, sil, 6)
    write_png(HOME_OUT / "psx_opacity.png", pw, ph, opac, 6)
    write_png(HOME_OUT / "psx_board.png", pw, ph, board, 6)
    write_png(HOME_OUT / "psx_board_battery.png", pw, ph, board, 6)

    # Annular back shell SVG (even-odd hole for hollow center spindle!)
    # Uses #ff00ff (plastic), #800080 (floor), #400040 (deep) for board.rs shading.
    def ring_path(r_out, r_in):
        return (
            f"M{CX + r_out:.1f},{CY:.1f} "
            f"A{r_out:.1f},{r_out:.1f} 0 1,0 {CX - r_out:.1f},{CY:.1f} "
            f"A{r_out:.1f},{r_out:.1f} 0 1,0 {CX + r_out:.1f},{CY:.1f} Z "
            f"M{CX + r_in:.1f},{CY:.1f} "
            f"A{r_in:.1f},{r_in:.1f} 0 1,1 {CX - r_in:.1f},{CY:.1f} "
            f"A{r_in:.1f},{r_in:.1f} 0 1,1 {CX + r_in:.1f},{CY:.1f} Z"
        )

    shell_svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">\n'
        f'  <path d="{ring_path(R_OUTER, R_HOLE)}" fill="#ff00ff" fill-rule="evenodd"/>\n'
        f'  <path d="{ring_path(R_PRINT_OUT, R_PRINT_IN)}" fill="#800080" fill-rule="evenodd"/>\n'
        f'  <circle cx="{CX:.1f}" cy="{CY:.1f}" r="{R_STACK:.1f}" fill="none" stroke="#400040" stroke-width="2"/>\n'
        f'  <circle cx="{CX:.1f}" cy="{CY:.1f}" r="{R_CLAMP:.1f}" fill="none" stroke="#400040" stroke-width="1.2"/>\n'
        f'  <circle cx="{CX:.1f}" cy="{CY:.1f}" r="{R_PRINT_IN:.1f}" fill="none" stroke="#400040" stroke-width="1.2"/>\n'
        f'</svg>\n'
    )
    (HOME_OUT / "psx_shell.svg").write_text(shell_svg, encoding="utf-8")

    # Empty chip SVG (single_core = true in Phase 1).
    chip_svg = f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"></svg>\n'
    (HOME_OUT / "psx_chip.svg").write_text(chip_svg, encoding="utf-8")


def bay_sdf(x, y):
    """Signed distance to the circular open PS1 CD bay (negative = inside bay)."""
    return math.hypot(x - BAR_BAY_CX, y - BAR_BAY_CY) - BAR_BAY_R


# Single-stroke vector glyph polylines (unit box 0..1) for crisp anti-aliased
# upside-down OPEN / POWER labels on the circular PS1 console buttons.
_BTN_GLYPHS = {
    "O": [((0.50, 0.08), (0.20, 0.14), (0.08, 0.36), (0.08, 0.64),
           (0.20, 0.86), (0.50, 0.92), (0.80, 0.86), (0.92, 0.64),
           (0.92, 0.36), (0.80, 0.14), (0.50, 0.08))],
    "P": [((0.14, 0.92), (0.14, 0.08), (0.62, 0.08), (0.84, 0.18),
           (0.86, 0.36), (0.64, 0.50), (0.14, 0.50))],
    "E": [((0.84, 0.08), (0.14, 0.08), (0.14, 0.92), (0.86, 0.92)),
          ((0.14, 0.50), (0.72, 0.50))],
    "N": [((0.14, 0.92), (0.14, 0.08), (0.86, 0.92), (0.86, 0.08))],
    "W": [((0.06, 0.08), (0.25, 0.92), (0.50, 0.34), (0.75, 0.92), (0.94, 0.08))],
    "R": [((0.14, 0.92), (0.14, 0.08), (0.62, 0.08), (0.84, 0.18),
           (0.86, 0.35), (0.64, 0.49), (0.14, 0.49)),
          ((0.52, 0.49), (0.86, 0.92))],
}


def _seg_dist(px, py, ax, ay, bx, by):
    vx = bx - ax
    vy = by - ay
    l2 = vx * vx + vy * vy
    if l2 <= 1e-8:
        return math.hypot(px - ax, py - ay)
    t = clamp(((px - ax) * vx + (py - ay) * vy) / l2, 0.0, 1.0)
    return math.hypot(px - (ax + t * vx), py - (ay + t * vy))


def _stamp_button_label_upside_down(buf, pw, ph, scale, cx, cy, word, rgb):
    """Render `word` rotated 180 degrees centered at logical (cx, cy)."""
    glyph_w = 2.95
    glyph_h = 3.55
    gap = 0.72
    total_w = len(word) * glyph_w + max(0, len(word) - 1) * gap
    half_stroke = 0.34
    aa = 0.45 / scale
    r_ink, g_ink, b_ink = rgb

    # Build segments in rotated (180 deg) logical coordinates
    segs = []
    for idx, ch in enumerate(word):
        x0 = -total_w * 0.5 + idx * (glyph_w + gap)
        y0 = -glyph_h * 0.5
        for poly in _BTN_GLYPHS[ch]:
            for i in range(len(poly) - 1):
                ax = x0 + poly[i][0] * glyph_w
                ay = y0 + poly[i][1] * glyph_h
                bx = x0 + poly[i + 1][0] * glyph_w
                by = y0 + poly[i + 1][1] * glyph_h
                # Rotate 180 degrees around button center (cx, cy)
                segs.append((cx - ax, cy - ay, cx - bx, cy - by))

    min_px = max(0, int(math.floor((cx - total_w * 0.5 - 1.5) * scale)))
    max_px = min(pw - 1, int(math.ceil((cx + total_w * 0.5 + 1.5) * scale)))
    min_py = max(0, int(math.floor((cy - glyph_h * 0.5 - 1.5) * scale)))
    max_py = min(ph - 1, int(math.ceil((cy + glyph_h * 0.5 + 1.5) * scale)))
    inv_k = 1.0 / scale

    for py in range(min_py, max_py + 1):
        y = (py + 0.5) * inv_k
        row = py * pw * 4
        for px in range(min_px, max_px + 1):
            x = (px + 0.5) * inv_k
            best = 1e9
            for ax, ay, bx, by in segs:
                d = _seg_dist(x, y, ax, ay, bx, by)
                if d < best:
                    best = d
            if best < half_stroke + aa:
                cov = 1.0 - smoothstep(half_stroke - aa, half_stroke + aa, best)
                a = cov * 0.88
                i = row + px * 4
                dst_a = buf[i + 3]
                if dst_a == 0:
                    continue
                inv = 1.0 - a
                buf[i] = clamp_u8(buf[i] * inv + r_ink * a)
                buf[i + 1] = clamp_u8(buf[i + 1] * inv + g_ink * a)
                buf[i + 2] = clamp_u8(buf[i + 2] * inv + b_ink * a)


def generate_slot_bars():
    """Generate slot_front_psx*.png and slot_back_psx*.png (2160x174 RGBA) in 3 themes.

    Mirrored top-down open PlayStation 1 console view with notched center panel,
    upside-down OPEN (left) / POWER + LED + RESET (right) buttons, circular open
    CD bay opening off the bottom edge, and mostly-obscured laser pickup lens
    peeking up just left of center right at the bottom edge.
    """
    pw, ph = BAR_W * K, BAR_H * K
    inv_k = 1.0 / K

    themes = {
        # Classic PlayStation 1 grey plastic (light enough for dark ink, distinct from NES/SNES)
        "": dict(
            plastic=(192, 193, 197),
            floor=(48, 50, 56),
            led=(82, 206, 114),
            ink=(94, 168, 178),
            light_boost=28,
            dark_drop=32,
            is_dark=False,
        ),
        "_dark": dict(
            plastic=(48, 50, 56),
            floor=(22, 23, 27),
            led=(74, 152, 92),
            ink=(92, 148, 158),
            light_boost=32,
            dark_drop=24,
            is_dark=True,
        ),
        "_light": dict(
            plastic=(230, 229, 224),
            floor=(68, 70, 76),
            led=(120, 184, 134),
            ink=(108, 158, 166),
            light_boost=20,
            dark_drop=28,
            is_dark=False,
        ),
    }

    # All buttons and seams strictly inside x in [200..520] for refit_band!
    opn_x, opn_y, opn_r = 223.0, 28.5, 16.5
    pwr_x, pwr_y, pwr_r = 497.0, 28.5, 16.5
    rst_x, rst_y, rst_r = 497.0, 58.0, 9.5

    for suffix, t in themes.items():
        pr, pg, pb = t["plastic"]
        fr, fg, fb = t["floor"]
        led_r, led_g, led_b = t["led"]
        ink_rgb = t["ink"]
        lboost = t["light_boost"]
        ddrop = t["dark_drop"]

        back = bytearray(pw * ph * 4)
        front = bytearray(pw * ph * 4)

        for py in range(ph):
            y = (py + 0.5) * inv_k
            v_fall = -12.0 * (y / BAR_H)

            edge_delta = 0.0
            if py < K:
                edge_delta = -ddrop * 0.65
            elif py < 2 * K:
                edge_delta = lboost * 0.85

            row_off = py * pw * 4
            for px in range(pw):
                x = (px + 0.5) * inv_k
                idx = row_off + px * 4

                # Notched top silhouette: center lid panel steps down to BAR_NOTCH_Y
                # between the vertical console seams (transparent above notch).
                in_center_x = BAR_SEAM_L < x < BAR_SEAM_R
                if in_center_x and y < BAR_NOTCH_Y - 0.5:
                    continue

                notch_alpha = 1.0
                if in_center_x and y < BAR_NOTCH_Y + 0.5:
                    notch_alpha = clamp(y - (BAR_NOTCH_Y - 0.5), 0.0, 1.0)

                # Fine matte plastic grain (deterministic per pixel)
                g_noise = hash2(px, py) * 3.4

                r_c = pr + v_fall + edge_delta + g_noise
                g_c = pg + v_fall + edge_delta + g_noise
                b_c = pb + v_fall + edge_delta + g_noise

                # Bevel along top of the recessed center notch (y = BAR_NOTCH_Y)
                if in_center_x and BAR_NOTCH_Y <= y <= BAR_NOTCH_Y + 2.4:
                    if y < BAR_NOTCH_Y + 1.0:
                        r_c -= ddrop * 0.65
                        g_c -= ddrop * 0.65
                        b_c -= ddrop * 0.65
                    else:
                        t_hi = 1.0 - (y - (BAR_NOTCH_Y + 1.0)) / 1.4
                        r_c += lboost * 0.85 * t_hi
                        g_c += lboost * 0.85 * t_hi
                        b_c += lboost * 0.85 * t_hi

                # Inner vertical walls on the raised flanking shoulders (notch sides)
                for sx, side in ((BAR_SEAM_L, -1.0), (BAR_SEAM_R, 1.0)):
                    d_wall = (x - sx) * side
                    if y < BAR_NOTCH_Y + 1.0 and 0.0 <= d_wall <= 2.2:
                        t_w = 1.0 - d_wall / 2.2
                        r_c -= ddrop * 0.72 * t_w
                        g_c -= ddrop * 0.72 * t_w
                        b_c -= ddrop * 0.72 * t_w

                # Iconic vertical PS1 body panel seams flanking the center bay
                if y >= BAR_NOTCH_Y - 0.5:
                    for sx in (BAR_SEAM_L, BAR_SEAM_R):
                        d_s = x - sx
                        if abs(d_s) < 2.2:
                            if -1.0 <= d_s <= 0.75:
                                t_s = 1.0 - abs(d_s + 0.125) / 0.875
                                r_c -= ddrop * 1.18 * t_s
                                g_c -= ddrop * 1.18 * t_s
                                b_c -= ddrop * 1.18 * t_s
                            elif 0.75 < d_s < 2.2:
                                t_s = 1.0 - (d_s - 0.75) / 1.45
                                r_c += lboost * 0.62 * t_s
                                g_c += lboost * 0.62 * t_s
                                b_c += lboost * 0.62 * t_s
                            elif -2.2 < d_s < -1.0:
                                t_s = 1.0 - (-1.0 - d_s) / 1.2
                                r_c += lboost * 0.44 * t_s
                                g_c += lboost * 0.44 * t_s
                                b_c += lboost * 0.44 * t_s

                # Diagonal lid-latch groove from OPEN button (left) down-right toward bay rim
                if 232.0 <= x <= 262.0 and 38.0 <= y <= 58.0:
                    d_latch = _seg_dist(x, y, 234.5, 40.5, 255.0, 56.5)
                    if d_latch < 1.9:
                        tl = 1.0 - d_latch / 1.9
                        r_c -= ddrop * 0.68 * tl
                        g_c -= ddrop * 0.68 * tl
                        b_c -= ddrop * 0.68 * tl

                # Vertical rectangular Power LED slot leading from POWER button (right) to top edge
                if abs(x - pwr_x) < 2.2 and 0.8 <= y <= 12.2:
                    r_c -= ddrop * 0.62
                    g_c -= ddrop * 0.62
                    b_c -= ddrop * 0.62
                    if abs(x - pwr_x) < 1.15 and 2.8 <= y <= 9.2:
                        r_c = led_r
                        g_c = led_g
                        b_c = led_b

                # Mirrored PS1 buttons: OPEN (left), POWER (right), peeking RESET (bottom-right)
                for bx, by, br in ((opn_x, opn_y, opn_r), (pwr_x, pwr_y, pwr_r), (rst_x, rst_y, rst_r)):
                    bd = math.hypot(x - bx, y - by)
                    if bd < br + 2.4:
                        if br - 0.8 <= bd <= br + 1.8:
                            lit = (y - by) / max(bd, 1e-4)
                            d_col = -ddrop * 1.15 + (lboost * 0.85) * lit
                            t_ring = clamp(1.0 - abs(bd - (br + 0.45)) / 1.35, 0.0, 1.0)
                            r_c += d_col * t_ring
                            g_c += d_col * t_ring
                            b_c += d_col * t_ring
                        elif bd < br - 0.8:
                            nx = (x - bx) / br
                            ny = (y - by) / br
                            cap_lit = (-ny * 0.65 - nx * 0.25) * 14.0 + 5.0
                            rim_spec = max(0.0, (bd / br - 0.72) / 0.28) * (-ny) * 12.0
                            r_c += cap_lit + rim_spec
                            g_c += cap_lit + rim_spec
                            b_c += cap_lit + rim_spec

                # Circular open CD bay SDF
                sd = bay_sdf(x, y) if (BAR_SEAM_L - 2.0 <= x <= BAR_SEAM_R + 2.0) else 20.0

                # Raised moulded bevel lip hugging the curved circular CD bay rim
                if -0.5 < sd < 5.0:
                    if 0.0 <= sd < 2.2:
                        t_lip = clamp(1.0 - abs(sd - 1.0) / 1.2, 0.0, 1.0)
                        r_c -= ddrop * 1.08 * t_lip
                        g_c -= ddrop * 1.08 * t_lip
                        b_c -= ddrop * 1.08 * t_lip
                    elif 2.2 <= sd < 4.6:
                        t_lip = clamp(1.0 - abs(sd - 3.3) / 1.3, 0.0, 1.0)
                        r_c += lboost * 0.86 * t_lip
                        g_c += lboost * 0.86 * t_lip
                        b_c += lboost * 0.86 * t_lip

                bay_m = clamp(-sd / 0.7 + 0.5, 0.0, 1.0)

                fr_r = clamp_u8(r_c)
                fr_g = clamp_u8(g_c)
                fr_b = clamp_u8(b_c)
                fr_a = clamp_u8((1.0 - bay_m) * notch_alpha * 255.0)
                front[idx] = fr_r
                front[idx + 1] = fr_g
                front[idx + 2] = fr_b
                front[idx + 3] = fr_a

                if bay_m <= 0.0:
                    back[idx] = fr_r
                    back[idx + 1] = fr_g
                    back[idx + 2] = fr_b
                    back[idx + 3] = clamp_u8(notch_alpha * 255.0)
                    continue

                # --- Inside the circular open PlayStation 1 CD bay ---
                ir = fr + g_noise * 0.35
                ig = fg + g_noise * 0.35
                ib = fb + g_noise * 0.35

                wall_d = -sd
                if wall_d < 12.0:
                    rim_shadow = 1.0 - 0.54 * (1.0 - smoothstep(0.0, 9.0, wall_d))
                    ir *= rim_shadow
                    ig *= rim_shadow
                    ib *= rim_shadow
                    if abs(wall_d - 6.5) < 1.1:
                        tl = 1.0 - abs(wall_d - 6.5) / 1.1
                        ir += 12.0 * tl
                        ig += 12.0 * tl
                        ib += 12.0 * tl
                else:
                    ir += 5.0
                    ig += 5.0
                    ib += 5.0

                # Subtle concentric tray floor moulding ring deeper inside the bay
                if abs(wall_d - 22.0) < 0.9:
                    tl = 1.0 - abs(wall_d - 22.0) / 0.9
                    ir += 6.0 * tl
                    ig += 6.0 * tl
                    ib += 6.0 * tl

                # Subtle pickup track recess & guide rail peeking up near bottom-left of lens
                if 314.0 <= x <= 354.0 and y >= 49.0:
                    if abs(y - BAR_LENS_Y) < 9.0:
                        ch_t = 1.0 - smoothstep(6.5, 9.0, abs(y - BAR_LENS_Y))
                        ir = ir * (1.0 - 0.55 * ch_t) + 10.0 * ch_t
                        ig = ig * (1.0 - 0.55 * ch_t) + 11.0 * ch_t
                        ib = ib * (1.0 - 0.55 * ch_t) + 14.0 * ch_t
                    if abs(y - (BAR_LENS_Y - 6.6)) < 1.1:
                        rt = 1.0 - abs(y - (BAR_LENS_Y - 6.6)) / 1.1
                        ir = ir * (1.0 - rt) + 112.0 * rt
                        ig = ig * (1.0 - rt) + 118.0 * rt
                        ib = ib * (1.0 - rt) + 126.0 * rt

                # Mostly-obscured optical pickup sled & cyan glass lens peeking up
                # from the bottom edge slightly left of center (BAR_LENS_X, BAR_LENS_Y).
                hx_d = abs(x - BAR_LENS_X) - 11.5
                hy_d = abs(y - BAR_LENS_Y) - 7.5
                head_sd = math.hypot(max(hx_d, 0.0), max(hy_d, 0.0)) + min(max(hx_d, hy_d), 0.0) - 3.0
                if head_sd < 1.2:
                    ht = 1.0 - smoothstep(-0.3, 0.8, head_sd)
                    top_lit = 18.0 * clamp(1.0 - (y - (BAR_LENS_Y - 10.5)) / 14.0, 0.0, 1.0)
                    hr, hg, hb = 32.0 + top_lit, 36.0 + top_lit, 42.0 + top_lit
                    if abs(head_sd + 0.5) < 0.9:
                        hr += 24.0
                        hg += 28.0
                        hb += 34.0
                    ir = ir * (1.0 - ht) + hr * ht
                    ig = ig * (1.0 - ht) + hg * ht
                    ib = ib * (1.0 - ht) + hb * ht

                ld = math.hypot((x - BAR_LENS_X) / 5.8, (y - BAR_LENS_Y) / 5.8)
                if ld < 1.38:
                    ct = 1.0 - smoothstep(1.05, 1.32, ld)
                    ir = ir * (1.0 - ct) + 14.0 * ct
                    ig = ig * (1.0 - ct) + 18.0 * ct
                    ib = ib * (1.0 - ct) + 24.0 * ct
                    if 0.86 <= ld <= 1.15:
                        rt = 1.0 - abs(ld - 1.0) / 0.16
                        ir += 42.0 * rt
                        ig += 56.0 * rt
                        ib += 68.0 * rt
                    if ld < 0.84:
                        gt = 1.0 - smoothstep(0.68, 0.84, ld)
                        glint = math.exp(-((x - (BAR_LENS_X - 1.6)) ** 2 + (y - (BAR_LENS_Y - 1.6)) ** 2) / 2.6)
                        lr = 16.0 + 175.0 * glint
                        lg = 74.0 + 170.0 * glint
                        lb = 118.0 + 140.0 * glint
                        ir = ir * (1.0 - gt) + lr * gt
                        ig = ig * (1.0 - gt) + lg * gt
                        ib = ib * (1.0 - gt) + lb * gt

                back[idx] = clamp_u8(ir * bay_m + r_c * (1.0 - bay_m))
                back[idx + 1] = clamp_u8(ig * bay_m + g_c * (1.0 - bay_m))
                back[idx + 2] = clamp_u8(ib * bay_m + b_c * (1.0 - bay_m))
                back[idx + 3] = clamp_u8(notch_alpha * 255.0)

        # Stamp crisp upside-down OPEN (left) and POWER (right) button labels
        for buf in (back, front):
            _stamp_button_label_upside_down(buf, pw, ph, K, opn_x, opn_y, "OPEN", ink_rgb)
            _stamp_button_label_upside_down(buf, pw, ph, K, pwr_x, pwr_y, "POWER", ink_rgb)

        write_png(HOME_OUT / f"slot_back_psx{suffix}.png", pw, ph, back, 6)
        write_png(HOME_OUT / f"slot_front_psx{suffix}.png", pw, ph, front, 6)


# ---- Wallpaper Mosaic Generator (2048x2048 8-bit grayscale, tiling) ----

WALL_SIZE = 2048


class MosaicCanvas:
    """Fast pure-Python anti-aliased SDF stroke rasterizer with periodic wrap."""

    def __init__(self, size):
        self.size = size
        self.buf = bytearray(size * size)

    def _stamp_pixel(self, x, y, cov):
        val = int(cov * 255.0 + 0.5)
        if val <= 0:
            return
        if val > 255:
            val = 255
        idx = (y % self.size) * self.size + (x % self.size)
        if val > self.buf[idx]:
            self.buf[idx] = val

    def line(self, x0, y0, x1, y1, half_w):
        pad = half_w + 1.5
        min_x = int(math.floor(min(x0, x1) - pad))
        max_x = int(math.ceil(max(x0, x1) + pad))
        min_y = int(math.floor(min(y0, y1) - pad))
        max_y = int(math.ceil(max(y0, y1) + pad))
        vx = x1 - x0
        vy = y1 - y0
        l2 = vx * vx + vy * vy
        inv_l2 = 1.0 / l2 if l2 > 1e-6 else 0.0
        size = self.size
        buf = self.buf
        for py in range(min_y, max_y + 1):
            dy = py + 0.5 - y0
            row = (py % size) * size
            for px in range(min_x, max_x + 1):
                dx = px + 0.5 - x0
                if l2 > 1e-6:
                    t = (dx * vx + dy * vy) * inv_l2
                    if t < 0.0:
                        t = 0.0
                    elif t > 1.0:
                        t = 1.0
                    d = math.hypot(dx - t * vx, dy - t * vy)
                else:
                    d = math.hypot(dx, dy)
                cov = half_w + 0.6 - d
                if cov > 0.0:
                    val = 255 if cov >= 1.2 else int(cov / 1.2 * 255.0 + 0.5)
                    idx = row + (px % size)
                    if val > buf[idx]:
                        buf[idx] = val

    def circle(self, cx, cy, r, half_w, fill=False):
        pad = r + half_w + 1.5
        min_x = int(math.floor(cx - pad))
        max_x = int(math.ceil(cx + pad))
        min_y = int(math.floor(cy - pad))
        max_y = int(math.ceil(cy + pad))
        size = self.size
        buf = self.buf
        for py in range(min_y, max_y + 1):
            dy = py + 0.5 - cy
            dy2 = dy * dy
            row = (py % size) * size
            for px in range(min_x, max_x + 1):
                dx = px + 0.5 - cx
                dist = math.sqrt(dx * dx + dy2)
                d = (dist - r) if fill else abs(dist - r)
                cov = (0.6 - d) if fill else (half_w + 0.6 - d)
                if cov > 0.0:
                    val = 255 if cov >= 1.2 else int(cov / 1.2 * 255.0 + 0.5)
                    idx = row + (px % size)
                    if val > buf[idx]:
                        buf[idx] = val

    def arc(self, cx, cy, r, a0, a1, half_w, segs=12):
        pts = [(cx + r * math.cos(a0 + (a1 - a0) * i / segs),
                cy + r * math.sin(a0 + (a1 - a0) * i / segs)) for i in range(segs + 1)]
        for i in range(segs):
            self.line(pts[i][0], pts[i][1], pts[i + 1][0], pts[i + 1][1], half_w)


def xform(x, y, tx, ty, c, s, sc):
    return tx + (x * c - y * s) * sc, ty + (x * s + y * c) * sc


def draw_poly(canvas, pts, tx, ty, c, s, sc, hw, closed=True):
    tpts = [xform(x, y, tx, ty, c, s, sc) for x, y in pts]
    n = len(tpts)
    for i in range(n if closed else n - 1):
        a = tpts[i]
        b = tpts[(i + 1) % n]
        canvas.line(a[0], a[1], b[0], b[1], hw)


def draw_rounded_rect(canvas, x0, y0, w, h, r, tx, ty, c, s, sc, hw):
    pts = []
    corners = [
        (x0 + w - r, y0 + r, -math.pi / 2, 0.0),
        (x0 + w - r, y0 + h - r, 0.0, math.pi / 2),
        (x0 + r, y0 + h - r, math.pi / 2, math.pi),
        (x0 + r, y0 + r, math.pi, 1.5 * math.pi),
    ]
    for cx, cy, a0, a1 in corners:
        for i in range(5):
            a = a0 + (a1 - a0) * i / 4.0
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    draw_poly(canvas, pts, tx, ty, c, s, sc, hw, closed=True)


def motif_disc(canvas, tx, ty, c, s, sc, hw):
    cx, cy = xform(0, 0, tx, ty, c, s, sc)
    canvas.circle(cx, cy, 34.0 * sc, hw)
    canvas.circle(cx, cy, 12.5 * sc, hw * 0.85)
    canvas.circle(cx, cy, 5.5 * sc, hw * 0.85)
    # Two curved optical diffraction sheen arcs
    ang = math.atan2(s, c)
    canvas.arc(cx, cy, 23.0 * sc, ang - 0.9, ang - 0.15, hw * 0.8, segs=8)
    canvas.arc(cx, cy, 23.0 * sc, ang + math.pi - 0.9, ang + math.pi - 0.15, hw * 0.8, segs=8)


def motif_controller(canvas, tx, ty, c, s, sc, hw):
    # Classic PS1 twin-grip gamepad outline
    pts = [
        (-38, -18), (-20, -21), (-12, -16), (12, -16), (20, -21), (38, -18),
        (46, -6), (50, 14), (44, 26), (34, 26), (24, 10), (14, 8),
        (-14, 8), (-24, 10), (-34, 26), (-44, 26), (-50, 14), (-46, -6),
    ]
    draw_poly(canvas, pts, tx, ty, c, s, sc, hw, closed=True)
    # D-pad (left)
    draw_poly(canvas, [(-35, -4), (-21, -4)], tx, ty, c, s, sc, hw * 0.9, closed=False)
    draw_poly(canvas, [(-28, -11), (-28, 3)], tx, ty, c, s, sc, hw * 0.9, closed=False)
    # 4 PlayStation face buttons (right)
    for bx, by in ((28, -10), (28, 2), (22, -4), (34, -4)):
        px, py = xform(bx, by, tx, ty, c, s, sc)
        canvas.circle(px, py, 2.6 * sc, hw, fill=True)
    # Select & Start in the center
    draw_poly(canvas, [(-6, -4), (-2, -4)], tx, ty, c, s, sc, hw * 0.8, closed=False)
    draw_poly(canvas, [(3, -4), (7, -4)], tx, ty, c, s, sc, hw * 0.8, closed=False)


def motif_memcard(canvas, tx, ty, c, s, sc, hw):
    # Classic PlayStation 1 Memory Card with notched bottom corner & grip ribs
    pts = [
        (-22, -30), (22, -30), (22, 24), (16, 30), (-22, 30),
    ]
    draw_poly(canvas, pts, tx, ty, c, s, sc, hw, closed=True)
    # Recessed sticker window
    draw_rounded_rect(canvas, -15, -14, 30, 32, 3, tx, ty, c, s, sc, hw * 0.85)
    # Top grip ridges
    for gx in (-12, -6, 0, 6, 12):
        draw_poly(canvas, [(gx, -25), (gx, -19)], tx, ty, c, s, sc, hw * 0.75, closed=False)


def motif_console(canvas, tx, ty, c, s, sc, hw):
    # Top-down PS1 console: wide body, centered circular disc lid, side Power/Reset/Open circles
    draw_rounded_rect(canvas, -42, -28, 84, 56, 7, tx, ty, c, s, sc, hw)
    cx, cy = xform(0, 0, tx, ty, c, s, sc)
    canvas.circle(cx, cy, 20.0 * sc, hw * 0.9)
    for bx, by, r in ((-30, 12, 5.5), (-30, -6, 3.8), (30, 12, 5.5)):
        px, py = xform(bx, by, tx, ty, c, s, sc)
        canvas.circle(px, py, r * sc, hw * 0.8)


def motif_cluster(canvas, tx, ty, c, s, sc, hw):
    # 4-button PlayStation symbol cluster (Triangle top, Circle right, Cross bottom, Square left)
    for bx, by in ((0, -20), (20, 0), (0, 20), (-20, 0)):
        px, py = xform(bx, by, tx, ty, c, s, sc)
        canvas.circle(px, py, 10.5 * sc, hw * 0.8)
    # Mini triangle (top)
    draw_poly(canvas, [(0, -25.5), (5, -16.5), (-5, -16.5)], tx, ty, c, s, sc, hw * 0.65, closed=True)
    # Mini circle (right)
    px, py = xform(20, 0, tx, ty, c, s, sc)
    canvas.circle(px, py, 4.8 * sc, hw * 0.65)
    # Mini cross (bottom)
    draw_poly(canvas, [(-4.2, 15.8), (4.2, 24.2)], tx, ty, c, s, sc, hw * 0.65, closed=False)
    draw_poly(canvas, [(4.2, 15.8), (-4.2, 24.2)], tx, ty, c, s, sc, hw * 0.65, closed=False)
    # Mini square (left)
    draw_poly(canvas, [(-24.2, -4.2), (-15.8, -4.2), (-15.8, 4.2), (-24.2, 4.2)], tx, ty, c, s, sc, hw * 0.65, closed=True)


def motif_triangle(canvas, tx, ty, c, s, sc, hw):
    draw_poly(canvas, [(0, -18), (17, 13), (-17, 13)], tx, ty, c, s, sc, hw, closed=True)


def motif_circle(canvas, tx, ty, c, s, sc, hw):
    cx, cy = xform(0, 0, tx, ty, c, s, sc)
    canvas.circle(cx, cy, 16.0 * sc, hw)


def motif_cross(canvas, tx, ty, c, s, sc, hw):
    draw_poly(canvas, [(-14, -14), (14, 14)], tx, ty, c, s, sc, hw, closed=False)
    draw_poly(canvas, [(14, -14), (-14, 14)], tx, ty, c, s, sc, hw, closed=False)


def motif_square(canvas, tx, ty, c, s, sc, hw):
    draw_rounded_rect(canvas, -14, -14, 28, 28, 2.5, tx, ty, c, s, sc, hw)


def generate_wallpaper():
    """Generate 2048x2048 8-bit grayscale tiling PSX mosaic mask."""
    canvas = MosaicCanvas(WALL_SIZE)
    cells = 10
    step = WALL_SIZE / cells
    half_w = 3.1  # ~6.2 px stroke width, matching ANDROID.png's 6.0 px line weight

    big_motifs = [motif_disc, motif_controller, motif_memcard, motif_console, motif_cluster]
    small_motifs = [motif_triangle, motif_circle, motif_cross, motif_square]

    rnd = random.Random(19941203)  # PlayStation 1 Japan launch date!
    for row in range(cells):
        for col in range(cells):
            is_big = (row + col) % 2 == 0
            if is_big:
                fn = big_motifs[(row * 3 + col // 2 * 2) % len(big_motifs)]
            else:
                fn = small_motifs[(row * 2 + col) % len(small_motifs)]
            x = (col + 0.5) * step + (step / 2.0 if row % 2 else 0.0) + rnd.uniform(-11.0, 11.0)
            y = (row + 0.5) * step + rnd.uniform(-11.0, 11.0)
            angle = rnd.uniform(-0.34, 0.34)
            scale = (1.52 if is_big else 1.22) * rnd.uniform(0.92, 1.08)
            fn(canvas, x, y, math.cos(angle), math.sin(angle), scale, half_w)

    write_png(WALL_OUT / "PSX.png", WALL_SIZE, WALL_SIZE, canvas.buf, 0)


if __name__ == "__main__":
    generate_disc_assets()
    generate_slot_bars()
    generate_wallpaper()
    print("wrote PSX disc assets, 6 slot bars, and PSX.png wallpaper")
