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
R_PRINT_OUT = 141.0 # outer printable label boundary (inside label well 14..298)
R_PRINT_IN = 55.0   # inner printable label boundary (outside mirror hub ring)
R_CLAMP = 44.0      # outer edge of translucent polycarbonate clamping ring
R_STACK = 38.5      # embossed stacking ring ridge inside clamping area
R_HOLE = 22.0       # hollow center spindle hole radius

# Slot bar logical geometry (720x58, 3x masters = 2160x174).
BAR_W = 720
BAR_H = 58
BAR_HOLE = (232.0, 488.0)   # seated 240 + 16
BAR_DEPTH = 44.0
BAR_ROUND = 28.0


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
                # Translucent polycarbonate clamping ring (r = 22..44)
                # Subtle glassy highlight + crisp inner spindle hole bevel + stacking ring ridge
                luma = 148.0 + base_grad + 16.0 * aniso + 10.0 * lit + grain * 0.6
                alpha_f = 0.62 + 0.07 * abs(aniso)

                # Inner spindle hole bevel (r = 22..25): catches light on bottom-right inner wall
                if r < R_HOLE + 3.4:
                    t_hole = 1.0 - smoothstep(R_HOLE + 0.3, R_HOLE + 3.4, r)
                    luma += t_hole * (-42.0 * lit + 14.0)
                    alpha_f = max(alpha_f, 0.62 + 0.30 * t_hole)

                # Iconic concentric stacking ring ridge around r = 38.5
                d_stack = abs(r - R_STACK)
                if d_stack < 2.2:
                    t_st = 1.0 - smoothstep(0.4, 2.2, d_stack)
                    ridge_sign = 1.0 if r < R_STACK else -1.0
                    luma += t_st * (34.0 * lit * ridge_sign + 12.0)
                    alpha_f = max(alpha_f, 0.62 + 0.24 * t_st)

                # Subtle step at r = 43..44 where polycarbonate meets silver mirror ring
                if r > R_CLAMP - 1.6:
                    t_step = smoothstep(R_CLAMP - 1.6, R_CLAMP, r)
                    luma -= 16.0 * t_step
                    alpha_f = alpha_f * (1.0 - t_step) + 0.94 * t_step

                nl = clamp_u8(luma)
                na = clamp_u8(disc_cov * alpha_f * 255.0)
                op_val = clamp_u8(138.0 + 34.0 * (alpha_f - 0.62) / 0.32 + abs(luma - 148.0) * 0.35)
            elif r < R_PRINT_IN:
                # Metallic silver mirror hub band (r = 44..55)
                # Bright reflective metal with sharp radial chrome flares & fine concentric lines
                ring_wave = math.sin(r * 2.8) * 3.5
                mirror_flare = 28.0 * (aniso ** 3 if aniso > 0 else -((-aniso) ** 3))
                luma = 176.0 + 24.0 * aniso + mirror_flare + 12.0 * lit + ring_wave + grain * 0.4
                # Crisp dark/light machined grooves at inner (44.5) and outer (54.4) mirror boundaries
                if r < R_CLAMP + 1.5:
                    t = 1.0 - smoothstep(R_CLAMP, R_CLAMP + 1.5, r)
                    luma -= 34.0 * t
                if r > R_PRINT_IN - 1.6:
                    t = smoothstep(R_PRINT_IN - 1.6, R_PRINT_IN, r)
                    luma -= 26.0 * t
                nl = clamp_u8(luma)
                na = sa
                op_val = clamp_u8(216.0 + abs(luma - 176.0) * 0.3)
            elif r < R_PRINT_OUT:
                # Smooth printable CD face (r = 55..141), centered cleanly at 128!
                # Gentle anisotropic silkscreen/lacquer sheen + ultra-subtle concentric micro-grooves
                micro = math.sin(r * 4.5) * 1.1
                luma = 128.0 + base_grad + 11.5 * aniso + 4.0 * lit + micro + grain
                # Tiny inner transition lip right outside mirror ring (r = 55..56.5)
                if r < R_PRINT_IN + 1.5:
                    t = 1.0 - smoothstep(R_PRINT_IN, R_PRINT_IN + 1.5, r)
                    luma += 14.0 * t * (0.5 + 0.5 * lit)
                nl = clamp_u8(luma)
                na = sa
                op_val = clamp_u8(176.0 + abs(luma - 128.0) * 0.45)
            else:
                # Outer unprinted disc rim & polycarbonate bevel (r = 141..154)
                luma = 136.0 + base_grad + 18.0 * aniso + 10.0 * lit + grain * 0.7
                # Fine decorative groove at label boundary (r = 141..143)
                if r < R_PRINT_OUT + 2.0:
                    t = 1.0 - smoothstep(R_PRINT_OUT, R_PRINT_OUT + 2.0, r)
                    luma -= 16.0 * t
                # Outer translucent polycarbonate chamfer bevel (r = 150.5..154)
                if r > R_OUTER - 3.6:
                    t_edge = smoothstep(R_OUTER - 3.6, R_OUTER - 0.5, r)
                    luma += t_edge * (58.0 * lit + 8.0)
                nl = clamp_u8(luma)
                # Slight translucency on the very outermost 1.8 px clear rim edge
                rim_a = 1.0 - 0.14 * smoothstep(R_OUTER - 2.2, R_OUTER - 0.4, r)
                na = clamp_u8(disc_cov * rim_a * 255.0)
                op_val = clamp_u8(168.0 + abs(luma - 136.0) * 0.45)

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


def hole_sdf(x, y):
    """Signed distance to the PlayStation disc-tray slot opening (negative = inside hole).
    Opening spans x in [232, 488], y in [-inf, 44], with smooth rounded lower corners (r=28).
    """
    x0, x1 = BAR_HOLE
    d = BAR_DEPTH
    r = BAR_ROUND
    # Top of opening extends above y=0, so clamp y only against the rounded bottom corners.
    ix = clamp(x, x0 + r, x1 - r)
    if y <= d - r:
        # Straight vertical sides
        if x < x0:
            return x0 - x
        if x > x1:
            return x - x1
        return -min(x - x0, x1 - x)
    # Lower rounded section
    dx = x - ix
    dy = y - (d - r)
    return math.hypot(dx, dy) - r


def generate_slot_bars():
    """Generate slot_front_psx*.png and slot_back_psx*.png (2160x174 RGBA) in 3 themes."""
    pw, ph = BAR_W * K, BAR_H * K
    inv_k = 1.0 / K

    themes = {
        # Classic PlayStation 1 grey plastic (light enough for dark ink, distinct from NES/SNES)
        "": dict(
            plastic=(184, 186, 191),
            floor=(52, 54, 60),
            led=(86, 192, 114),
            light_boost=30,
            dark_drop=30,
            is_dark=False,
        ),
        "_dark": dict(
            plastic=(46, 48, 53),
            floor=(24, 25, 28),
            led=(72, 128, 86),
            light_boost=36,
            dark_drop=24,
            is_dark=True,
        ),
        "_light": dict(
            plastic=(229, 228, 222),
            floor=(72, 74, 80),
            led=(140, 178, 148),
            light_boost=18,
            dark_drop=30,
            is_dark=False,
        ),
    }

    # Precompute hole SDF & side button details across the 2160x174 grid once.
    # Power button (left of opening) at cx=213, cy=29, r=9.5; LED at (213, 14.5), r=2.0
    # Open button (right of opening) at cx=507, cy=29, r=9.5
    # All strictly inside [200..520] so refit_band repeats plain sides cleanly!
    x0, x1 = BAR_HOLE

    for suffix, t in themes.items():
        pr, pg, pb = t["plastic"]
        fr, fg, fb = t["floor"]
        led_r, led_g, led_b = t["led"]
        lboost = t["light_boost"]
        ddrop = t["dark_drop"]

        back = bytearray(pw * ph * 4)
        front = bytearray(pw * ph * 4)

        for py in range(ph):
            y = (py + 0.5) * inv_k
            t_y = y / BAR_H
            # Soft vertical shading across plastic body
            v_fall = -15.0 * t_y

            # Top bevel seam & bottom edge shade
            edge_delta = 0.0
            if py < K:
                edge_delta = -ddrop * 0.9
            elif py < 2 * K:
                edge_delta = lboost * 0.95
            elif py >= ph - 2 * K:
                f = 1.0 - (ph - 1 - py) / (2.0 * K)
                edge_delta = -ddrop * 0.85 * f

            # Inside-well base gradient (back wall falls into shadow near top)
            well_shade = 1.0 - 0.52 * max(0.0, 1.0 - y / 16.0)

            row_off = py * pw * 4
            for px in range(pw):
                x = (px + 0.5) * inv_k
                idx = row_off + px * 4

                # Fine matte plastic grain (deterministic per pixel)
                g_noise = hash2(px, py) * 3.8

                # Compute plastic face color
                r_c = pr + v_fall + edge_delta + g_noise
                g_c = pg + v_fall + edge_delta + g_noise
                b_c = pb + v_fall + edge_delta + g_noise

                # Subtle horizontal moulding groove near top (PlayStation 1 console body seam)
                if 5.2 <= y <= 6.8:
                    r_c -= 10.0
                    g_c -= 10.0
                    b_c -= 10.0
                elif 6.8 < y <= 8.0:
                    r_c += 8.0
                    g_c += 8.0
                    b_c += 8.0

                # PlayStation Power (left, cx=213) and Open (right, cx=507) circular buttons
                # Strictly inside x in [200..520]!
                for bx in (213.0, 507.0):
                    bd = math.hypot(x - bx, y - 31.0)
                    if bd < 10.5:
                        # Recessed ring groove around button
                        if 8.2 <= bd <= 10.2:
                            # Top of groove darker, bottom catches light
                            ring_lit = (y - 31.0) / max(bd, 1e-4)
                            d_col = -26.0 + 18.0 * ring_lit
                            r_c += d_col
                            g_c += d_col
                            b_c += d_col
                        elif bd < 8.2:
                            # Slightly convex circular PS1 button cap
                            cap_lit = -(y - 31.0) / 8.2 * 8.0 + 4.0
                            r_c += cap_lit
                            g_c += cap_lit
                            b_c += cap_lit
                        # Subtle inner detail: power bar on left, small eject triangle on right
                        if bx < 300.0:
                            if abs(x - bx) < 0.8 and 27.5 <= y <= 31.5:
                                r_c -= 18.0; g_c -= 18.0; b_c -= 18.0
                        else:
                            # Small open-lid icon line
                            if abs(x - bx) < 2.6 and 32.2 <= y <= 33.4:
                                r_c -= 18.0; g_c -= 18.0; b_c -= 18.0

                # Tiny Power LED dot above the left Power button (cx=213, cy=15.5)
                ld = math.hypot(x - 213.0, y - 15.5)
                if ld < 2.3:
                    t_led = 1.0 - smoothstep(1.3, 2.3, ld)
                    r_c = r_c * (1.0 - t_led) + led_r * t_led
                    g_c = g_c * (1.0 - t_led) + led_g * t_led
                    b_c = b_c * (1.0 - t_led) + led_b * t_led

                # Opening SDF (only near the opening x in [224..496])
                if 224.0 <= x <= 496.0:
                    sd = hole_sdf(x, y)
                else:
                    sd = 20.0

                # Bevel rim on the plastic right outside the opening (sd in [0..2.2])
                if -0.5 < sd < 2.6:
                    rim_t = 1.0 - smoothstep(0.0, 2.6, abs(sd - 0.6))
                    # Bottom lip catches light, upper sides fall in shade
                    if y > 26.0:
                        lip_f = smoothstep(26.0, 44.0, y)
                        delta = rim_t * (lboost * 1.15 * lip_f - ddrop * 0.45 * (1.0 - lip_f))
                    else:
                        delta = -rim_t * ddrop * 0.65
                    r_c += delta
                    g_c += delta
                    b_c += delta

                # Hole mask: 1.0 inside hole, 0.0 on plastic face, smooth 1 px AA
                hole_m = clamp(-sd / (0.7) + 0.5, 0.0, 1.0)

                # Front bar: plastic with hole cut out (alpha = 1 - hole_m)
                fr_r = clamp_u8(r_c)
                fr_g = clamp_u8(g_c)
                fr_b = clamp_u8(b_c)
                fr_a = clamp_u8((1.0 - hole_m) * 255.0)
                front[idx] = fr_r
                front[idx + 1] = fr_g
                front[idx + 2] = fr_b
                front[idx + 3] = fr_a

                if hole_m <= 0.0:
                    back[idx] = fr_r
                    back[idx + 1] = fr_g
                    back[idx + 2] = fr_b
                    back[idx + 3] = 255
                else:
                    # Inside the PlayStation disc tray well!
                    ir = fr * well_shade + g_noise * 0.45
                    ig = fg * well_shade + g_noise * 0.45
                    ib = fb * well_shade + g_noise * 0.45

                    # Curved tray cradle shadow matching circular disc silhouette
                    dx_c = (x - 360.0) / 128.0
                    tray_y = 35.5 - 5.5 * (dx_c * dx_c)
                    if abs(y - tray_y) < 1.3:
                        ir += 16.0; ig += 16.0; ib += 16.0
                    elif tray_y < y < tray_y + 3.0:
                        ir *= 0.72; ig *= 0.72; ib *= 0.72

                    # Center spindle cradle boss at x=360, y=28..42
                    if abs(x - 360.0) < 22.0 and y > 26.0:
                        sp_t = 1.0 - smoothstep(14.0, 22.0, abs(x - 360.0))
                        sp_h = smoothstep(26.0, 30.0, y)
                        lift = 14.0 * sp_t * sp_h
                        if abs(x - 360.0) < 6.0 and y > 30.0:
                            lift += 10.0  # metallic spindle pin highlight
                        ir += lift; ig += lift; ib += lift

                    # Twin laser-sled guide rails on left & right inside well
                    for rx in (x0 + 18.0, x1 - 18.0):
                        if abs(x - rx) < 2.2 and 7.0 <= y <= 33.0:
                            side_lit = 18.0 if x < rx + 0.6 else -10.0
                            ir += side_lit; ig += side_lit; ib += side_lit

                    # Inner wall ambient occlusion right inside the hole edge
                    wall_ao = smoothstep(-5.5, 0.0, sd)
                    ao_mul = 1.0 - 0.48 * wall_ao
                    ir *= ao_mul; ig *= ao_mul; ib *= ao_mul

                    # Composite inner well over plastic face via hole_m
                    br = clamp_u8(ir * hole_m + r_c * (1.0 - hole_m))
                    bg = clamp_u8(ig * hole_m + g_c * (1.0 - hole_m))
                    bb = clamp_u8(ib * hole_m + b_c * (1.0 - hole_m))
                    back[idx] = br
                    back[idx + 1] = bg
                    back[idx + 2] = bb
                    back[idx + 3] = 255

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
