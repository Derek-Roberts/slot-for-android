#!/usr/bin/env python3
"""slot.'s PlayStation 1 (PSX) circular CD mould, console slot bar, and shelf
wallpaper mask, generated deterministically with the Python standard library.

    python3 tools/psx-mould/make.py

Writes:
  - assets/home/psx_neutral.png         (936x936 Gray+Alpha, 3x of 312x312)
  - assets/home/psx_silhouette.png      (936x936 RGBA, circular ring w/ spindle hole)
  - assets/home/psx_opacity.png         (936x936 Grayscale, clear opacity map)
  - assets/home/psx_board.png           (936x936 RGBA, black PS1 optical underside)
  - assets/home/psx_shell.svg           (312x312 SVG annular back shell)
  - assets/home/psx_chip.svg            (312x312 empty SVG)
  - assets/home/slot_back_psx{,_dark,_light}.png  (2160x174 RGBA)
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
    """Write an 8-bit PNG (color_type=6 RGBA, 4 Gray+Alpha, or 0 Grayscale)."""
    bpp = {0: 1, 4: 2, 6: 4}[color_type]
    stride = width * bpp
    assert len(data) == stride * height

    def chunk(ctype, payload):
        crc = zlib.crc32(ctype + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)

    # Pick the lowest-sum filter per row across None/Sub/Up/Paeth for compact lossless PNGs.
    raw = bytearray((stride + 1) * height)
    mv = memoryview(data)
    prev = bytes(stride)
    out_pos = 0
    for y in range(height):
        row = mv[y * stride:(y + 1) * stride]
        best_f = 0
        best_buf = row
        best_score = sum(b if b < 128 else 256 - b for b in row)

        if bpp <= stride:
            sub = bytearray(stride)
            for i in range(bpp):
                sub[i] = row[i]
            for i in range(bpp, stride):
                sub[i] = (row[i] - row[i - bpp]) & 255
            score = sum(b if b < 128 else 256 - b for b in sub)
            if score < best_score:
                best_f, best_buf, best_score = 1, sub, score

        if y > 0:
            up = bytearray(stride)
            for i in range(stride):
                up[i] = (row[i] - prev[i]) & 255
            score = sum(b if b < 128 else 256 - b for b in up)
            if score < best_score:
                best_f, best_buf, best_score = 2, up, score

            paeth = bytearray(stride)
            for i in range(bpp):
                paeth[i] = (row[i] - prev[i]) & 255
            for i in range(bpp, stride):
                a = row[i - bpp]
                b = prev[i]
                c = prev[i - bpp]
                p = a + b - c
                pa = abs(p - a)
                pb = abs(p - b)
                pc = abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                paeth[i] = (row[i] - pr) & 255
            score = sum(b if b < 128 else 256 - b for b in paeth)
            if score < best_score:
                best_f, best_buf, best_score = 4, paeth, score

        raw[out_pos] = best_f
        raw[out_pos + 1:out_pos + 1 + stride] = best_buf
        out_pos += 1 + stride
        prev = row

    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=9)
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

    # Encode neutral as Gray+Alpha (R=G=B) and opacity as Grayscale (R=G=B, A=255).
    neutral_ga = bytearray(pw * ph * 2)
    neutral_ga[0::2] = neutral[0::4]
    neutral_ga[1::2] = neutral[3::4]
    opacity_g = opac[0::4]
    write_png(HOME_OUT / "psx_neutral.png", pw, ph, neutral_ga, 4)
    write_png(HOME_OUT / "psx_silhouette.png", pw, ph, sil, 6)
    write_png(HOME_OUT / "psx_opacity.png", pw, ph, opacity_g, 0)
    write_png(HOME_OUT / "psx_board.png", pw, ph, board, 6)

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

    # Empty chip SVG (PSX uses its flip-side optical underside instead of board chips).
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


def _tile_hash(ix, iy, period):
    """Deterministic hash wrapped horizontally by `period` so refit_band tiles seamlessly."""
    wx = ix % period
    n = (wx * 374761393 + iy * 668265263) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((n ^ (n >> 16)) / 0xFFFFFFFF) - 0.5


def _value_noise_x_tile(x, y, cell, period_px):
    """Smooth bilinear value noise wrapped horizontally at `period_px`."""
    period_cells = max(1, int(round(period_px / cell)))
    fx = x / cell
    fy = y / cell
    ix = int(math.floor(fx))
    iy = int(math.floor(fy))
    tx = fx - ix
    ty = fy - iy
    tx = tx * tx * (3.0 - 2.0 * tx)
    ty = ty * ty * (3.0 - 2.0 * ty)
    v00 = _tile_hash(ix, iy, period_cells)
    v10 = _tile_hash(ix + 1, iy, period_cells)
    v01 = _tile_hash(ix, iy + 1, period_cells)
    v11 = _tile_hash(ix + 1, iy + 1, period_cells)
    top = v00 + (v10 - v00) * tx
    bot = v01 + (v11 - v01) * tx
    return top + (bot - top) * ty


def _build_abs_plastic_maps(pw, ph, scale):
    """Precompute a fine, isotropic bead-blasted matte ABS stipple texture.

    Matches injection-molded replacement shell grain (uniform tight micro-stipple
    and subtle sparkle, without coarse orange-peel bumps or stucco directional slope).
    Wrapped horizontally at the `refit_band` wing repeat period (160 logical px).
    """
    period_px = 160 * scale
    tex = [0.0] * (pw * ph)
    for py in range(ph):
        row = py * pw
        for px in range(pw):
            # Primary crisp 1px bead-blast stipple
            n1 = _tile_hash(px, py, period_px)
            # Subtle sub-grain micro-cluster (1.35 texel scale) so it survives downscaling cleanly
            n2 = _value_noise_x_tile(px + 0.5, py + 0.5, 1.35, period_px)
            # Tiny sparse matte sparkle flecks (like glass-filled/EDM-textured ABS)
            sp_h = _tile_hash(px + 37, py + 91, period_px)
            sparkle = 0.65 if sp_h > 0.455 else (-0.25 if sp_h < -0.455 else 0.0)
            # Almost-imperceptible broad tonal variation to keep wide wings natural
            mottle = _value_noise_x_tile(px + 0.5, py + 0.5, 48.0, period_px)
            tex[row + px] = n1 * 0.72 + n2 * 0.34 + sparkle * 0.40 + mottle * 0.14
    return tex


def _round_rect_sdf(x, y, cx, cy, hw, hh, r):
    """Signed distance to an axis-aligned rounded rectangle (negative inside)."""
    dx = abs(x - cx) - (hw - r)
    dy = abs(y - cy) - (hh - r)
    return math.hypot(max(dx, 0.0), max(dy, 0.0)) + min(max(dx, dy), 0.0) - r


def _poly_sdf(x, y, pts):
    """Signed distance to a simple closed polygon (negative inside, positive outside)."""
    n = len(pts)
    best_d2 = 1e18
    inside = False
    px, py = pts[n - 1]
    for qx, qy in pts:
        # Ray-casting even-odd rule for inside test
        if (qy > y) != (py > y):
            x_int = (px - qx) * (y - qy) / (py - qy) + qx
            if x < x_int:
                inside = not inside
        # Squared distance to edge (px, py) -> (qx, qy)
        ex = qx - px
        ey = qy - py
        l2 = ex * ex + ey * ey
        if l2 > 1e-10:
            t = clamp(((x - px) * ex + (y - py) * ey) / l2, 0.0, 1.0)
            dx = x - (px + t * ex)
            dy = y - (py + t * ey)
        else:
            dx = x - px
            dy = y - py
        d2 = dx * dx + dy * dy
        if d2 < best_d2:
            best_d2 = d2
        px, py = qx, qy
    d = math.sqrt(best_d2)
    return -d if inside else d


def generate_slot_bars():
    """Generate slot_front_psx*.png and slot_back_psx*.png (2160x174 RGBA) in 3 themes.

    Mirrored top-down open PlayStation 1 console view with notched center panel,
    upside-down OPEN (left) / POWER + LED + RESET (right) buttons, circular open
    CD bay opening off the bottom edge with molded same-colour inner tray walls,
    embossed warning plate, OPEN clamp-release notch, stepped matte-black
    KSM-440 laser-deck cover plate, copper flex ribbon, and optical pickup lens
    peeking up at (BAR_LENS_X, BAR_LENS_Y) just left of center.
    """
    pw, ph = BAR_W * K, BAR_H * K
    inv_k = 1.0 / K

    themes = {
        # Classic PlayStation 1 grey plastic (light enough for dark ink, distinct from NES/SNES)
        "": dict(
            plastic=(188, 190, 194),
            tray=(165, 167, 171),
            deck=(21, 22, 26),
            deck_hi=34.0,
            deck_lo=12.0,
            copper_hi=(198, 124, 56),
            copper_mid=(160, 92, 38),
            copper_lo=(76, 38, 14),
            moat_rgb=(28, 30, 34),
            led=(82, 206, 114),
            ink=(94, 168, 178),
            light_boost=30,
            dark_drop=46,
            grain_amp=13.5,
            tray_hi=26.0,
            tray_lo=34.0,
            tray_ao=0.58,
            latch_rgb=(176, 179, 184),
        ),
        "_dark": dict(
            plastic=(42, 44, 48),
            tray=(39, 41, 46),
            deck=(8, 9, 11),
            deck_hi=28.0,
            deck_lo=6.0,
            copper_hi=(162, 98, 44),
            copper_mid=(118, 68, 28),
            copper_lo=(50, 26, 10),
            moat_rgb=(8, 9, 11),
            led=(74, 152, 92),
            ink=(92, 148, 158),
            light_boost=24,
            dark_drop=32,
            grain_amp=11.0,
            tray_hi=20.0,
            tray_lo=24.0,
            tray_ao=0.68,
            latch_rgb=(74, 78, 84),
        ),
        "_light": dict(
            plastic=(226, 225, 220),
            tray=(202, 201, 196),
            deck=(23, 24, 28),
            deck_hi=36.0,
            deck_lo=13.0,
            copper_hi=(206, 130, 60),
            copper_mid=(168, 98, 42),
            copper_lo=(84, 44, 16),
            moat_rgb=(44, 46, 52),
            led=(120, 184, 134),
            ink=(108, 158, 166),
            light_boost=20,
            dark_drop=40,
            grain_amp=11.0,
            tray_hi=22.0,
            tray_lo=30.0,
            tray_ao=0.50,
            latch_rgb=(210, 209, 204),
        ),
    }

    # Precompute tileable bead-blasted ABS plastic bump map once for all themes.
    plastic_map = _build_abs_plastic_maps(pw, ph, K)

    # All buttons and seams strictly inside x in [200..520] for refit_band!
    opn_x, opn_y, opn_r = 223.0, 28.5, 16.5
    pwr_x, pwr_y, pwr_r = 497.0, 28.5, 16.5
    rst_x, rst_y, rst_r = 497.0, 58.0, 9.5

    # Overhead light unit vector matching outer shell bevels (slightly top-left).
    lx_u, ly_u = -0.32, -0.947

    # Stepped/chamfered matte-black KSM-440 laser-deck cover plate polygon,
    # mirrored 180 deg from front-facing photos (OPEN left, POWER right, front top).
    # Extends below y=58 so the bottom edge crops cleanly without a fake seam.
    ksm_poly = [
        (289.0, 66.0),
        (289.0, 57.5),
        (304.5, 43.2),
        (344.5, 43.2),
        (348.0, 41.8),
        (351.2, 38.0),
        (355.0, 36.8),
        (408.5, 36.8),
        (413.0, 39.2),
        (430.5, 56.5),
        (432.5, 66.0),
    ]

    # Slightly expanded tray-cavity surround hugging the KSM-440 plate.
    ksm_well_poly = [
        (284.0, 66.0),
        (284.0, 56.2),
        (302.5, 40.0),
        (341.8, 40.0),
        (347.2, 34.4),
        (410.5, 34.4),
        (434.2, 56.2),
        (436.2, 66.0),
    ]

    # Right-side (POWER) recessed flat tray pocket curving along the right arc.
    pwr_pocket_poly = [
        (416.0, 34.5),
        (456.0, 34.5),
        (458.0, 66.0),
        (435.5, 66.0),
        (432.5, 53.5),
        (415.0, 37.8),
    ]

    # Exposed rectangular pickup slot cutout inside the black KSM-440 plate,
    # centered around the pickup sled and extending LEFT toward OPEN.
    slot_x0, slot_x1 = 297.5, 360.5
    slot_y0, slot_y1 = 49.6, 66.0

    # Embossed warning-plate rectangle centered above the KSM-440 front tab.
    warn_cx, warn_cy, warn_hw, warn_hh = 360.0, 28.6, 24.5, 3.4

    # Ejector-pin dimples (primary cleanly on the flat OPEN-side molded shelf, secondary right).
    dimples = ((322.0, 36.2, 1.5), (424.5, 42.6, 1.35))

    for suffix, t in themes.items():
        pr, pg, pb = t["plastic"]
        tr, tg, tb_base = t["tray"]
        dr, dg, db = t["deck"]
        deck_hi = t["deck_hi"]
        deck_lo = t["deck_lo"]
        c_hi = t["copper_hi"]
        c_mid = t["copper_mid"]
        c_lo = t["copper_lo"]
        mr, mg, mb = t["moat_rgb"]
        led_r, led_g, led_b = t["led"]
        ink_rgb = t["ink"]
        lboost = t["light_boost"]
        ddrop = t["dark_drop"]
        grain_amp = t["grain_amp"]
        tray_hi = t["tray_hi"]
        tray_lo = t["tray_lo"]
        tray_ao = t["tray_ao"]
        latch_rgb = t["latch_rgb"]

        back = bytearray(pw * ph * 4)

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

                # Notched top silhouette with chamfered outer shoulder corners
                # matching the real PS1 replacement shell geometry (r=2.8).
                notch_alpha = 1.0
                if BAR_SEAM_L - 3.0 < x < BAR_SEAM_R + 3.0 and y < BAR_NOTCH_Y + 0.5:
                    if BAR_SEAM_L < x < BAR_SEAM_R:
                        if y < BAR_NOTCH_Y - 0.5:
                            continue
                        notch_alpha = clamp(y - (BAR_NOTCH_Y - 0.5), 0.0, 1.0)
                    else:
                        # Rounded top-inner corner on flanking shoulders (r=2.8)
                        cr = 2.8
                        cx_c = (BAR_SEAM_L - cr) if x <= BAR_SEAM_L else (BAR_SEAM_R + cr)
                        if y < cr:
                            if (x <= BAR_SEAM_L and x > cx_c) or (x >= BAR_SEAM_R and x < cx_c):
                                d_c = math.hypot(x - cx_c, y - cr) - cr
                                if d_c > 0.5:
                                    continue
                                notch_alpha = clamp(0.5 - d_c, 0.0, 1.0)

                # Fine uniform bead-blasted matte ABS stipple across shell & buttons
                p_tex = plastic_map[py * pw + px]
                g_noise = p_tex * grain_amp

                # Recessed center panel sits subtly lower/cooler than raised flanking blocks
                panel_drop = -6.0 if (BAR_SEAM_L < x < BAR_SEAM_R) else 0.0

                r_c = pr + v_fall + edge_delta + panel_drop + g_noise
                g_c = pg + v_fall + edge_delta + panel_drop + g_noise
                b_c = pb + v_fall + edge_delta + panel_drop + g_noise

                # Deep subtle AO tucked along the base of the notch step
                in_center_x = BAR_SEAM_L < x < BAR_SEAM_R
                if in_center_x and BAR_NOTCH_Y <= y <= BAR_NOTCH_Y + 3.6:
                    if y < BAR_NOTCH_Y + 0.85:
                        r_c -= ddrop * 0.92
                        g_c -= ddrop * 0.92
                        b_c -= ddrop * 0.92
                    elif y < BAR_NOTCH_Y + 2.1:
                        t_hi = 1.0 - (y - (BAR_NOTCH_Y + 0.85)) / 1.25
                        r_c += lboost * 0.95 * t_hi
                        g_c += lboost * 0.95 * t_hi
                        b_c += lboost * 0.95 * t_hi

                # Crisp top chamfer on raised flanking shoulders near the notch
                for sx, side in ((BAR_SEAM_L, -1.0), (BAR_SEAM_R, 1.0)):
                    d_wall = (x - sx) * side
                    if y < BAR_NOTCH_Y + 1.5 and 0.0 <= d_wall <= 2.6:
                        if d_wall < 1.0:
                            t_w = 1.0 - d_wall / 1.0
                            r_c -= ddrop * 1.15 * t_w
                            g_c -= ddrop * 1.15 * t_w
                            b_c -= ddrop * 1.15 * t_w
                        else:
                            t_w = 1.0 - (d_wall - 1.0) / 1.6
                            r_c += lboost * 0.72 * t_w
                            g_c += lboost * 0.72 * t_w
                            b_c += lboost * 0.72 * t_w

                # Deep, crisp vertical PS1 seam trenches flanking the center bay
                if y >= BAR_NOTCH_Y - 0.5:
                    for sx in (BAR_SEAM_L, BAR_SEAM_R):
                        d_s = x - sx
                        if abs(d_s) < 3.4:
                            if abs(d_s) <= 1.05:
                                # Deep near-black seam crevice
                                t_s = 1.0 - smoothstep(0.45, 1.05, abs(d_s))
                                r_c = r_c * (1.0 - 0.88 * t_s) + 4.0 * t_s
                                g_c = g_c * (1.0 - 0.88 * t_s) + 4.0 * t_s
                                b_c = b_c * (1.0 - 0.88 * t_s) + 5.0 * t_s
                            elif 1.05 < abs(d_s) < 2.2:
                                # Crisp bevel lip catching light on both sides of the trench
                                t_b = 1.0 - abs(abs(d_s) - 1.55) / 0.65
                                t_b = clamp(t_b, 0.0, 1.0)
                                side_mul = 0.92 if d_s > 0.0 else 0.70
                                r_c += lboost * side_mul * t_b
                                g_c += lboost * side_mul * t_b
                                b_c += lboost * side_mul * t_b
                            # Soft contact AO creeping just onto the lower center panel
                            if (sx == BAR_SEAM_L and 1.2 < d_s < 6.0) or (sx == BAR_SEAM_R and -6.0 < d_s < -1.2):
                                ao_t = 1.0 - (abs(d_s) - 1.2) / 4.8
                                r_c -= ddrop * 0.16 * ao_t
                                g_c -= ddrop * 0.16 * ao_t
                                b_c -= ddrop * 0.16 * ao_t

                # Circular open CD bay SDF (computed before seam so diagonal rib stops cleanly at rim)
                sd = bay_sdf(x, y) if (BAR_SEAM_L - 2.0 <= x <= BAR_SEAM_R + 2.0) else 20.0

                # Subtle raised molded diagonal rib connecting OPEN button (left) cleanly
                # to the circular bay rim beside the squared-off clamp-release notch.
                if sd > 0.05 and 234.0 <= x <= 265.0 and 37.5 <= y <= 55.5:
                    d_latch = _seg_dist(x, y, 236.2, 39.0, 263.5, 52.8)
                    if d_latch < 2.6:
                        side = (x - 236.2) * 13.8 - (y - 39.0) * 27.3
                        if d_latch <= 0.68:
                            tl = 1.0 - smoothstep(0.22, 0.68, d_latch)
                            r_c = r_c * (1.0 - 0.68 * tl) + 12.0 * tl
                            g_c = g_c * (1.0 - 0.68 * tl) + 12.0 * tl
                            b_c = b_c * (1.0 - 0.68 * tl) + 14.0 * tl
                        else:
                            tb = 1.0 - (d_latch - 0.68) / 1.92
                            mul = 0.85 if side > 0.0 else -0.26
                            r_c += lboost * mul * tb
                            g_c += lboost * mul * tb
                            b_c += lboost * mul * tb

                # Crisp recessed vertical Power LED slot from top edge (y=0) into POWER button
                if abs(x - pwr_x) < 2.6 and 0.0 <= y <= 13.5:
                    dx_l = abs(x - pwr_x)
                    if dx_l < 1.7:
                        slot_t = 1.0 - smoothstep(1.15, 1.7, dx_l)
                        r_c = r_c * (1.0 - 0.84 * slot_t) + 6.0 * slot_t
                        g_c = g_c * (1.0 - 0.84 * slot_t) + 6.0 * slot_t
                        b_c = b_c * (1.0 - 0.84 * slot_t) + 8.0 * slot_t
                    else:
                        tb = 1.0 - (dx_l - 1.7) / 0.9
                        r_c += lboost * 0.55 * tb
                        g_c += lboost * 0.55 * tb
                        b_c += lboost * 0.55 * tb
                    if dx_l < 1.05 and 2.5 <= y <= 9.2:
                        r_c = led_r
                        g_c = led_g
                        b_c = led_b

                # Mirrored PS1 buttons: OPEN (left), POWER (right), peeking RESET (bottom-right)
                # Deep crisp dark moat around each flat-to-gently-domed matte ABS button cap.
                for bx, by, br in ((opn_x, opn_y, opn_r), (pwr_x, pwr_y, pwr_r), (rst_x, rst_y, rst_r)):
                    bd = math.hypot(x - bx, y - by)
                    if bd < br + 3.8:
                        ny = (y - by) / max(bd, 1e-4)
                        nx = (x - bx) / max(bd, 1e-4)
                        if br - 0.7 <= bd <= br + 1.55:
                            # Deep near-black recessed moat crevice around the button
                            mid = br + 0.42
                            t_gap = 1.0 - smoothstep(0.45, 1.15, abs(bd - mid))
                            depth_mul = 0.90 if ny < 0.0 else 0.78
                            r_c = r_c * (1.0 - depth_mul * t_gap) + 4.0 * t_gap
                            g_c = g_c * (1.0 - depth_mul * t_gap) + 4.0 * t_gap
                            b_c = b_c * (1.0 - depth_mul * t_gap) + 5.0 * t_gap
                        elif br + 1.55 < bd < br + 3.4:
                            # Crisp outer bevel highlight wrapping the button socket
                            t_lip = 1.0 - abs(bd - (br + 2.15)) / 1.25
                            t_lip = clamp(t_lip, 0.0, 1.0)
                            lit = 0.35 + 0.65 * clamp(ny * 0.65 + 0.35, 0.0, 1.0)
                            r_c += lboost * 0.78 * lit * t_lip
                            g_c += lboost * 0.78 * lit * t_lip
                            b_c += lboost * 0.78 * lit * t_lip
                        elif bd < br - 0.7:
                            # Flat-to-gently-domed matte ABS button cap with crisp top rim bevel
                            nb = bd / br
                            cap_lit = (-ny * 0.42 - nx * 0.14) * 10.0 + 2.0
                            edge_ao = smoothstep(0.84, 1.0, nb) * 10.0
                            rim_spec = max(0.0, (nb - 0.78) / 0.22) * clamp(-ny * 0.7 - nx * 0.3, 0.0, 1.0) * 14.0
                            r_c += cap_lit + rim_spec - edge_ao
                            g_c += cap_lit + rim_spec - edge_ao
                            b_c += cap_lit + rim_spec - edge_ao

                # Crisp outer circular rim bevel framing the open CD bay
                if -0.5 < sd < 5.8:
                    if 0.0 <= sd < 2.0:
                        t_lip = 1.0 - smoothstep(0.5, 2.0, abs(sd - 0.75))
                        r_c = r_c * (1.0 - 0.76 * t_lip) + mr * t_lip
                        g_c = g_c * (1.0 - 0.76 * t_lip) + mg * t_lip
                        b_c = b_c * (1.0 - 0.76 * t_lip) + mb * t_lip
                    elif 2.0 <= sd < 5.4:
                        t_lip = clamp(1.0 - abs(sd - 3.15) / 2.1, 0.0, 1.0)
                        r_c += lboost * 0.88 * t_lip
                        g_c += lboost * 0.88 * t_lip
                        b_c += lboost * 0.88 * t_lip

                bay_m = clamp(-sd / 0.7 + 0.5, 0.0, 1.0)

                fr_r = clamp_u8(r_c)
                fr_g = clamp_u8(g_c)
                fr_b = clamp_u8(b_c)

                if bay_m <= 0.0:
                    back[idx] = fr_r
                    back[idx + 1] = fr_g
                    back[idx + 2] = fr_b
                    back[idx + 3] = clamp_u8(notch_alpha * 255.0)
                    continue

                # ================================================================
                # Inside the circular open PlayStation 1 CD tray (same-colour ABS)
                # ================================================================
                wall_d = -sd
                # Base molded plastic floor matches shell hue, gently cooler/recessed
                # with subtle vertical depth gradient (top overhang slightly darker).
                inner_grain = g_noise * 0.72
                depth_grad = 6.0 * smoothstep(16.0, 56.0, y) - 5.0
                ir = tr + depth_grad + inner_grain
                ig = tg + depth_grad + inner_grain
                ib = tb_base + depth_grad + inner_grain

                # Subtle concentric circular shadow along the overhanging rim wall
                # and crisp lid-close moat/groove running around the bay perimeter.
                if wall_d < 13.0:
                    # Smooth contact AO from the overhanging outer shell rim
                    rim_ao = 1.0 - (0.36 * (1.0 - smoothstep(0.0, 11.0, wall_d)))
                    ir *= rim_ao
                    ig *= rim_ao
                    ib *= rim_ao

                    # Outer vertical tray lip (wall_d 0.0..2.7) catches light subtly on bottom/sides
                    if wall_d < 2.2:
                        lip_t = 1.0 - smoothstep(0.0, 2.2, wall_d)
                        ir = ir * (1.0 - 0.62 * lip_t) + mr * 0.62 * lip_t
                        ig = ig * (1.0 - 0.62 * lip_t) + mg * 0.62 * lip_t
                        ib = ib * (1.0 - 0.62 * lip_t) + mb * 0.62 * lip_t
                    elif 2.2 <= wall_d < 3.4:
                        # Narrow top lip of the lid-close moat catching crisp overhead light
                        bt = 1.0 - abs(wall_d - 2.8) / 0.6
                        ir += tray_hi * 0.70 * bt
                        ig += tray_hi * 0.70 * bt
                        ib += tray_hi * 0.70 * bt

                    # Deep dark circular lid-close moat/groove (wall_d 3.4..6.0)
                    if 3.0 <= wall_d <= 6.4:
                        m_d = abs(wall_d - 4.7)
                        if m_d < 1.65:
                            mt = 1.0 - smoothstep(0.55, 1.65, m_d)
                            ir = ir * (1.0 - (0.86 * mt)) + mr * (0.86 * mt)
                            ig = ig * (1.0 - (0.86 * mt)) + mg * (0.86 * mt)
                            ib = ib * (1.0 - (0.86 * mt)) + mb * (0.86 * mt)

                    # Raised molded inner circular rim wall (wall_d 6.0..8.6)
                    if 5.8 <= wall_d <= 8.8:
                        rt = 1.0 - abs(wall_d - 7.1) / 1.5
                        rt = clamp(rt, 0.0, 1.0)
                        ir += tray_hi * 0.92 * rt
                        ig += tray_hi * 0.92 * rt
                        ib += tray_hi * 0.92 * rt
                    elif 8.8 < wall_d < 11.2:
                        # Gentle soft step down onto the flat molded circular tray floor
                        st = 1.0 - (wall_d - 8.8) / 2.4
                        ir -= tray_lo * 0.24 * st
                        ig -= tray_lo * 0.24 * st
                        ib -= tray_lo * 0.24 * st

                # Right-side (POWER) recessed flat D-shaped tray pocket curving along right arc
                if x >= 414.0 and y >= 32.0 and wall_d > 6.6:
                    pp_sd = _poly_sdf(x, y, pwr_pocket_poly)
                    if pp_sd < 2.2:
                        if pp_sd < 0.0:
                            # Gently recessed flat pocket floor
                            ir -= 7.5
                            ig -= 7.5
                            ib -= 7.0
                        # Crisp beveled step edge along inner pocket boundary
                        if abs(pp_sd) < 1.5:
                            e = 1.0 - abs(pp_sd) / 1.5
                            # Sample normal toward pocket exterior
                            dx_p = _poly_sdf(x + 0.3, y, pwr_pocket_poly) - pp_sd
                            dy_p = _poly_sdf(x, y + 0.3, pwr_pocket_poly) - pp_sd
                            gl = math.hypot(dx_p, dy_p)
                            if gl > 1e-5:
                                dot = (dx_p * lx_u + dy_p * ly_u) / gl
                                delta = (tray_hi * 0.62 if dot < 0.0 else -tray_lo * 0.68) * abs(dot) * e
                                ir += delta
                                ig += delta
                                ib += delta

                # Stepped tray-cavity surround hugging the matte-black KSM-440 deck
                if 280.0 <= x <= 442.0 and y >= 31.0 and wall_d > 6.8:
                    well_sd = _poly_sdf(x, y, ksm_well_poly)
                    if well_sd < 2.4:
                        if well_sd < 0.0:
                            # Subtle lower molded inner deck tray shelf
                            ir -= 9.0
                            ig -= 9.0
                            ib -= 8.5
                        if abs(well_sd) < 1.65:
                            et = 1.0 - abs(well_sd) / 1.65
                            dx_w = _poly_sdf(x + 0.3, y, ksm_well_poly) - well_sd
                            dy_w = _poly_sdf(x, y + 0.3, ksm_well_poly) - well_sd
                            gl = math.hypot(dx_w, dy_w)
                            if gl > 1e-5:
                                dot = (dx_w * lx_u + dy_w * ly_u) / gl
                                d_bevel = (-tray_lo * 0.72 if dot > 0.0 else tray_hi * 0.74) * abs(dot) * et
                                ir += d_bevel
                                ig += d_bevel
                                ib += d_bevel

                # Embossed rectangular warning plate centered on the molded tray floor
                # ("NEVER TOUCH THE LENS" region — faint recessed frame + 3 clean stippled lines)
                if 332.0 <= x <= 388.0 and 23.0 <= y <= 34.0 and wall_d > 6.4:
                    box_sd = _round_rect_sdf(x, y, warn_cx, warn_cy, warn_hw, warn_hh, 0.85)
                    if abs(box_sd) < 0.9:
                        bt = 1.0 - abs(box_sd) / 0.9
                        # Recessed top/left inner edges darker, bottom/right lighter
                        bx_rel = (x - warn_cx) / warn_hw
                        by_rel = (y - warn_cy) / warn_hh
                        top_left = (by_rel < -0.55) or (bx_rel < -0.82 and by_rel < 0.5)
                        delta = -tray_lo * 0.66 if top_left else tray_hi * 0.64
                        ir += delta * bt
                        ig += delta * bt
                        ib += delta * bt
                    elif box_sd < 0.0:
                        ir -= 3.8
                        ig -= 3.8
                        ib -= 3.8
                        # Three ultra-subtle embossed micro-line hints (clean stipple, no gibberish)
                        for ty_l, half_w in ((26.9, 17.5), (28.6, 13.5), (30.3, 19.5)):
                            if abs(y - ty_l) < 0.38 and abs(x - warn_cx) < half_w:
                                # Clean intermittent molded character-block rhythm
                                block = 0.5 + 0.5 * math.sin(x * 2.9 + ty_l * 1.7)
                                fine = 0.5 + 0.5 * math.cos(x * 6.7 - ty_l)
                                stip = clamp(block * 0.72 + fine * 0.28, 0.0, 1.0)
                                ir -= tray_lo * 0.30 * stip
                                ig -= tray_lo * 0.30 * stip
                                ib -= tray_lo * 0.30 * stip

                # Tiny circular molded ejector-pin dimples (matching real PS1 photos)
                for dx_c, dy_c, dr_c in dimples:
                    dd = math.hypot(x - dx_c, y - dy_c)
                    if dd < dr_c + 1.1:
                        if dd < dr_c * 0.62:
                            # Crisp recessed pin center pit
                            pt = 1.0 - smoothstep(dr_c * 0.34, dr_c * 0.62, dd)
                            ir -= tray_lo * 0.92 * pt
                            ig -= tray_lo * 0.92 * pt
                            ib -= tray_lo * 0.92 * pt
                        elif dd < dr_c + 0.75:
                            # Tiny circular raised lip catching overhead light
                            ny_d = (y - dy_c) / max(dd, 1e-4)
                            nx_d = (x - dx_c) / max(dd, 1e-4)
                            dot = nx_d * lx_u + ny_d * ly_u
                            lt = 1.0 - abs(dd - dr_c * 0.92) / 0.78
                            lt = clamp(lt, 0.0, 1.0)
                            delta = (tray_hi * 0.85 if dot < 0.0 else -tray_lo * 0.58) * lt
                            ir += delta
                            ig += delta
                            ib += delta

                # Authentic OPEN button lid-clamp release notch carved straight out
                # of the grey circular tray wall (beside diagonal OPEN rib, left side).
                if 259.5 <= x <= 281.5 and 46.5 <= y <= 58.5:
                    # Raised molded boss wall framing the inner (right) side of the cutout
                    if 273.5 <= x <= 280.0 and 47.0 <= y <= 58.5:
                        boss_t = (1.0 - smoothstep(275.5, 280.0, x)) * smoothstep(47.0, 49.0, y)
                        ir += tray_hi * 0.62 * boss_t
                        ig += tray_hi * 0.62 * boss_t
                        ib += tray_hi * 0.62 * boss_t

                    # Squared-off rectangular notch carved straight out of the bay wall
                    pkt_sd = _round_rect_sdf(x, y, 269.0, 54.0, 6.4, 5.5, 0.55)
                    if pkt_sd < 1.2:
                        pt = 1.0 - smoothstep(-0.25, 0.55, pkt_sd)
                        # Deep dark latch housing cavity
                        ir = ir * (1.0 - 0.92 * pt) + (mr * 0.48) * pt
                        ig = ig * (1.0 - 0.92 * pt) + (mg * 0.48) * pt
                        ib = ib * (1.0 - 0.92 * pt) + (mb * 0.48) * pt
                        # Crisp squared edge wall bevel right around the cutout
                        if 0.0 <= pkt_sd < 1.1:
                            et = 1.0 - pkt_sd / 1.1
                            if x > 273.2:
                                ir += tray_hi * 0.80 * et
                                ig += tray_hi * 0.80 * et
                                ib += tray_hi * 0.80 * et
                            elif y < 49.8:
                                ir -= tray_lo * 0.65 * et
                                ig -= tray_lo * 0.65 * et
                                ib -= tray_lo * 0.65 * et

                    # Light-grey spring-loaded square latch block/clip seated inside the notch
                    # with a dark gap behind it (matches Photo 1 & Photo 2!).
                    blk_sd = _round_rect_sdf(x, y, 270.4, 54.3, 3.1, 3.1, 0.42)
                    if blk_sd < 0.7:
                        bt = 1.0 - smoothstep(-0.25, 0.42, blk_sd)
                        lr_b, lg_b, lb_b = latch_rgb
                        # Slight top bevel face catching overhead light
                        face_lit = 15.0 * clamp(1.0 - (y - 51.2) / 6.0, 0.0, 1.0)
                        step_shadow = -26.0 if (y > 55.2 or x < 268.2) else 0.0
                        # Dark recessed spring slot notch slicing across left face of the block
                        slot_cut = 1.0 if (267.3 <= x <= 269.5 and 53.0 <= y <= 55.8) else 0.0
                        cr = lr_b + face_lit + step_shadow - 78.0 * slot_cut + inner_grain * 0.3
                        cg = lg_b + face_lit + step_shadow - 78.0 * slot_cut + inner_grain * 0.3
                        cb = lb_b + face_lit + step_shadow - 78.0 * slot_cut + inner_grain * 0.3
                        ir = ir * (1.0 - bt) + cr * bt
                        ig = ig * (1.0 - bt) + cg * bt
                        ib = ib * (1.0 - bt) + cb * bt

                # ================================================================
                # Iconic matte jet-black angled/hexagonal KSM-440 laser deck plate
                # ================================================================
                if 285.0 <= x <= 436.0 and y >= 34.0:
                    ksm_sd = _poly_sdf(x, y, ksm_poly)
                    if ksm_sd < 2.2:
                        # Soft dark contact shadow tucked around the recessed black plate edge
                        if ksm_sd >= 0.0:
                            sh_t = (1.0 - smoothstep(0.0, 2.2, ksm_sd)) * tray_ao
                            ir = ir * (1.0 - sh_t) + 6.0 * sh_t
                            ig = ig * (1.0 - sh_t) + 6.0 * sh_t
                            ib = ib * (1.0 - sh_t) + 8.0 * sh_t

                        if ksm_sd < 0.65:
                            kt = 1.0 - smoothstep(-0.35, 0.55, ksm_sd)
                            # Fine matte black ABS micro-stipple (tighter than shell plastic)
                            deck_tex = p_tex * 5.2
                            # Subtle gentle light gradient across the flat black deck cover
                            deck_grad = 5.5 * clamp(1.0 - (y - 36.8) / 24.0, 0.0, 1.0)
                            kr = dr + deck_grad + deck_tex
                            kg = dg + deck_grad + deck_tex
                            kb = db + deck_grad + deck_tex

                            # Crisp bevel highlight/shadow hugging the chamfered KSM-440 perimeter
                            if ksm_sd > -1.75:
                                bt_k = 1.0 - clamp(abs(ksm_sd + 0.55) / 1.2, 0.0, 1.0)
                                dx_k = _poly_sdf(x + 0.3, y, ksm_poly) - ksm_sd
                                dy_k = _poly_sdf(x, y + 0.3, ksm_poly) - ksm_sd
                                gl_k = math.hypot(dx_k, dy_k)
                                if gl_k > 1e-5:
                                    dot_k = (dx_k * lx_u + dy_k * ly_u) / gl_k
                                    # Outward normal pointing toward light -> crisp bevel catch
                                    b_delta = (deck_hi * dot_k) if dot_k > 0.0 else (deck_lo * dot_k)
                                    kr += b_delta * bt_k
                                    kg += b_delta * bt_k
                                    kb += b_delta * bt_k

                            # Subtle molded panel crease line on the right solid cover section
                            if 38.0 <= y <= 58.0 and abs(x - 389.0) < 1.0:
                                ct_k = 1.0 - abs(x - 389.0) / 1.0
                                if x < 389.0:
                                    kr -= 8.0 * ct_k
                                    kg -= 8.0 * ct_k
                                    kb -= 8.0 * ct_k
                                else:
                                    kr += 6.5 * ct_k
                                    kg += 6.5 * ct_k
                                    kb += 6.5 * ct_k

                            # Tiny recessed rectangular latch notch on the right front edge
                            # (visible on the real KSM-440 cover facing the warning plate)
                            if 394.0 <= x <= 403.0 and 38.2 <= y <= 41.2:
                                r_sd = _round_rect_sdf(x, y, 398.5, 39.7, 3.6, 1.15, 0.35)
                                if r_sd < 0.4:
                                    rt_n = 1.0 - smoothstep(-0.2, 0.4, r_sd)
                                    kr -= 10.0 * rt_n
                                    kg -= 10.0 * rt_n
                                    kb -= 10.0 * rt_n
                                    if 0.0 <= r_sd < 0.4 and y > 40.2:
                                        kr += 10.0 * rt_n
                                        kg += 10.0 * rt_n
                                        kb += 10.0 * rt_n

                            # Exposed rectangular pickup slot cutout + copper flex ribbon
                            if slot_x0 - 1.5 <= x <= slot_x1 + 1.5 and slot_y0 - 1.5 <= y <= slot_y1:
                                scx = (slot_x0 + slot_x1) * 0.5
                                scy = (slot_y0 + slot_y1) * 0.5
                                shw = (slot_x1 - slot_x0) * 0.5
                                shh = (slot_y1 - slot_y0) * 0.5
                                sl_sd = _round_rect_sdf(x, y, scx, scy, shw, shh, 1.2)

                                # Crisp cutout rim bevel right along the black plate opening
                                if 0.0 <= sl_sd < 1.3:
                                    et_s = 1.0 - sl_sd / 1.3
                                    if y < slot_y0:
                                        kr += deck_hi * 0.48 * et_s
                                        kg += deck_hi * 0.48 * et_s
                                        kb += deck_hi * 0.48 * et_s
                                    else:
                                        kr -= 8.0 * et_s
                                        kg -= 8.0 * et_s
                                        kb -= 8.0 * et_s

                                if sl_sd < 0.45:
                                    op_t = 1.0 - smoothstep(-0.25, 0.45, sl_sd)
                                    # Recessed same-colour inner tray floor glimpsed through the slot
                                    cav_sh = 0.58 + 0.14 * smoothstep(slot_y0, 58.0, y)
                                    sr = tr * cav_sh + inner_grain * 0.45
                                    sg = tg * cav_sh + inner_grain * 0.45
                                    sb = tb_base * cav_sh + inner_grain * 0.45

                                    # Warm muted copper-amber flex ribbon cable curving beneath/beside lens sled
                                    if 311.0 <= x <= 333.5 and 49.6 <= y <= 58.5:
                                        rib_cx, rib_cy = 327.0, 59.0
                                        rib_r = math.hypot((x - rib_cx) * 0.85, (y - rib_cy) * 1.15)
                                        if 4.0 <= rib_r <= 10.6:
                                            edge_r = min(
                                                smoothstep(4.0, 4.9, rib_r),
                                                1.0 - smoothstep(9.7, 10.6, rib_r),
                                            )
                                            bend = clamp(1.0 - abs(rib_r - 7.3) / 3.3, 0.0, 1.0)
                                            trace = 0.5 + 0.5 * math.sin(rib_r * 5.2)
                                            fade_x = smoothstep(311.5, 317.5, x)
                                            fold_hi = bend * (0.55 + 0.45 * smoothstep(57.5, 51.0, y))
                                            rc_r = c_lo[0] + (c_mid[0] - c_lo[0]) * fade_x + (c_hi[0] - c_mid[0]) * fold_hi * 0.82
                                            rc_g = c_lo[1] + (c_mid[1] - c_lo[1]) * fade_x + (c_hi[1] - c_mid[1]) * fold_hi * 0.82
                                            rc_b = c_lo[2] + (c_mid[2] - c_lo[2]) * fade_x + (c_hi[2] - c_mid[2]) * fold_hi * 0.82
                                            rc_r += trace * 7.0 * bend
                                            rc_g += trace * 4.5 * bend
                                            rc_b += trace * 2.0 * bend
                                            sr = sr * (1.0 - edge_r) + rc_r * edge_r
                                            sg = sg * (1.0 - edge_r) + rc_g * edge_r
                                            sb = sb * (1.0 - edge_r) + rc_b * edge_r

                                    # Cast shadow inside slot from overhanging top/left cutout walls
                                    # (applied AFTER ribbon so ribbon tucks physically under the black cover!)
                                    wall_sh = 1.0
                                    wall_sh *= 0.48 + 0.52 * smoothstep(slot_y0, slot_y0 + 4.4, y)
                                    wall_sh *= 0.66 + 0.34 * smoothstep(slot_x0, slot_x0 + 4.2, x)
                                    sr *= wall_sh
                                    sg *= wall_sh
                                    sb *= wall_sh

                                    # Dark cavity shadow tucked right beside the pickup sled housing
                                    sled_sh = _round_rect_sdf(x, y, BAR_LENS_X, BAR_LENS_Y, 12.6, 8.8, 2.0)
                                    if 0.0 <= sled_sh < 3.0:
                                        sh_f = 1.0 - 0.60 * (1.0 - smoothstep(0.0, 3.0, sled_sh))
                                        sr *= sh_f
                                        sg *= sh_f
                                        sb *= sh_f

                                    kr = kr * (1.0 - op_t) + sr * op_t
                                    kg = kg * (1.0 - op_t) + sg * op_t
                                    kb = kb * (1.0 - op_t) + sb * op_t

                            ir = ir * (1.0 - kt) + kr * kt
                            ig = ig * (1.0 - kt) + kg * kt
                            ib = ib * (1.0 - kt) + kb * kt

                # ================================================================
                # Partially-visible optical pickup sled & cyan-blue glass lens
                # centered at EXACTLY (BAR_LENS_X, BAR_LENS_Y) = (340.0, 60.0)
                # ================================================================
                hx_d = abs(x - BAR_LENS_X) - 9.0
                hy_d = abs(y - BAR_LENS_Y) - 6.6
                head_sd = math.hypot(max(hx_d, 0.0), max(hy_d, 0.0)) + min(max(hx_d, hy_d), 0.0) - 1.8
                if head_sd < 1.0:
                    ht = 1.0 - smoothstep(-0.25, 0.65, head_sd)
                    top_lit = 11.0 * clamp(1.0 - (y - (BAR_LENS_Y - 8.4)) / 9.5, 0.0, 1.0)
                    hr, hg, hb = 18.0 + top_lit, 20.0 + top_lit, 24.0 + top_lit
                    if abs(head_sd + 0.4) < 0.65:
                        # Slim crisp bevel catch along top outer rim of pickup carriage
                        hr += 18.0
                        hg += 20.0
                        hb += 24.0
                    # Small brushed-metal retention bracket tabs flanking the lens barrel
                    if abs(x - BAR_LENS_X) > 7.4 and y < BAR_LENS_Y - 2.6:
                        hr += 24.0
                        hg += 26.0
                        hb += 30.0
                    ir = ir * (1.0 - ht) + hr * ht
                    ig = ig * (1.0 - ht) + hg * ht
                    ib = ib * (1.0 - ht) + hb * ht

                ld = math.hypot((x - BAR_LENS_X) / 5.7, (y - BAR_LENS_Y) / 5.7)
                if ld < 1.38:
                    ct = 1.0 - smoothstep(1.04, 1.32, ld)
                    ir = ir * (1.0 - ct) + 14.0 * ct
                    ig = ig * (1.0 - ct) + 17.0 * ct
                    ib = ib * (1.0 - ct) + 22.0 * ct
                    if 0.85 <= ld <= 1.15:
                        rt = 1.0 - abs(ld - 1.0) / 0.16
                        ir += 44.0 * rt
                        ig += 58.0 * rt
                        ib += 70.0 * rt
                    if ld < 0.84:
                        gt = 1.0 - smoothstep(0.68, 0.84, ld)
                        glint = math.exp(-((x - (BAR_LENS_X - 1.6)) ** 2 + (y - (BAR_LENS_Y - 1.6)) ** 2) / 2.6)
                        # Inner optical iris glow so the cyan lens aligns cleanly with the laser beam
                        core = math.exp(-ld * ld * 2.2)
                        lr = 16.0 + 26.0 * core + 175.0 * glint
                        lg = 74.0 + 82.0 * core + 168.0 * glint
                        lb = 118.0 + 105.0 * core + 138.0 * glint
                        ir = ir * (1.0 - gt) + lr * gt
                        ig = ig * (1.0 - gt) + lg * gt
                        ib = ib * (1.0 - gt) + lb * gt

                back[idx] = clamp_u8(ir * bay_m + r_c * (1.0 - bay_m))
                back[idx + 1] = clamp_u8(ig * bay_m + g_c * (1.0 - bay_m))
                back[idx + 2] = clamp_u8(ib * bay_m + b_c * (1.0 - bay_m))
                back[idx + 3] = clamp_u8(notch_alpha * 255.0)

        # Stamp crisp upside-down OPEN (left) and POWER (right) button labels
        _stamp_button_label_upside_down(back, pw, ph, K, opn_x, opn_y, "OPEN", ink_rgb)
        _stamp_button_label_upside_down(back, pw, ph, K, pwr_x, pwr_y, "POWER", ink_rgb)

        write_png(HOME_OUT / f"slot_back_psx{suffix}.png", pw, ph, back, 6)


# ---- Wallpaper Mosaic Generator (2048x2048 8-bit grayscale, tiling) ----

WALL_SIZE = 2048


class MosaicCanvas:
    """Fast pure-Python anti-aliased SDF stroke rasterizer with periodic wrap."""

    def __init__(self, size):
        self.size = size
        self.buf = bytearray(size * size)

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
    print("wrote PSX disc assets, 3 slot bars, and PSX.png wallpaper")
