//! PlayStation 1 Disc-Flip & Cyan Laser-Burn core picker geometry, single-stroke
//! curved track rasterizer, incremental burn patches, perspective flip math,
//! procedural optical sprites, and 2x-speed state machine.
//!
//! Layout on the obsidian-black optical underside (312x312 logical, `R_PRINT_IN=32..R_PRINT_OUT=151`):
//! - Outer track (`r = 112..138`, mid `125`, top arc): `SwanStation`
//! - Middle track (`r = 85..111`, mid `98`, bottom arc, inverted 180 deg): game title
//! - Inner track (`r = 58..84`, mid `71`, top arc): `PCSX ReARMed`
//! - Subtle concentric divider rings at `r = 58.0, 84.5, 111.5, 138.0`
//!
//! Selected core renders in bright solid glowing PlayStation cyan; non-selected
//! core renders in non-glowing dim matte slate-grey; the optical emitter and
//! cyan laser remain completely hidden until A confirms a core switch.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use slot_store::Core;
use unicode_normalization::UnicodeNormalization;

use crate::board::Placed;
use crate::cart::CartFace;
use crate::density::px;
use crate::home::{self, HomeMould};

// ---------------------------------------------------------------- geometry ---

pub const DISC_SIZE: u32 = 312;
pub const CX: f32 = 156.0;
pub const CY: f32 = 156.0;
pub const R_OUTER: f32 = 154.0;
pub const R_PRINT_OUT: f32 = 151.0;
pub const R_PRINT_IN: f32 = 32.0;
pub const R_CLAMP: f32 = 29.0;
pub const R_STACK: f32 = 26.0;
pub const R_HOLE: f32 = 22.0;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TrackBand {
    pub r_min: f32,
    pub r_mid: f32,
    pub r_max: f32,
}

pub const TRACK_OUTER: TrackBand = TrackBand {
    r_min: 112.0,
    r_mid: 125.0,
    r_max: 138.0,
};
pub const TRACK_MID: TrackBand = TrackBand {
    r_min: 85.0,
    r_mid: 98.0,
    r_max: 111.0,
};
pub const TRACK_INNER: TrackBand = TrackBand {
    r_min: 58.0,
    r_mid: 71.0,
    r_max: 84.0,
};

pub const DIVIDER_RADII: [f32; 4] = [58.0, 84.5, 111.5, 138.0];

/// Outer track is index 0 (SwanStation), inner track is index 1 (PCSX ReARMed).
pub const CORE_LABELS: [&str; 2] = ["SwanStation", "PCSX ReARMed"];

/// Resting diameter of the opened disc on the 480-high logical canvas.
pub const STAGE_DIAMETER: f32 = 328.0;
pub const STAGE_CENTER_Y: f32 = 196.0;

/// 2x-speed animation timings (half of the v2 preview reference durations).
pub const FLIP_MS: f32 = 360.0;
pub const SPINUP_MS: f32 = 190.0;
pub const BURN_MS: f32 = 775.0;
pub const COOLDOWN_MS: f32 = 375.0;

/// Number of incremental burn frames (~62 fps over 775 ms).
pub const BURN_STEPS: usize = 48;

/// Maximum platter angular velocity (rad/s) during burn.
pub const MAX_SPIN_VEL: f32 = 16.5;

/// Logical size of the cached gunmetal emitter pod sprite.
pub const EMITTER_W: u32 = 96;
pub const EMITTER_H: u32 = 68;
/// Lens center inside the emitter pod sprite (logical pixels from top-left).
pub const EMITTER_LENS_LOCAL: [f32; 2] = [25.0, 49.0];

pub fn core_index(core: Core) -> usize {
    match core {
        Core::PcsxRearmed => 1,
        _ => 0,
    }
}

pub fn core_of(index: usize) -> Core {
    if index == 1 {
        Core::PcsxRearmed
    } else {
        Core::SwanStation
    }
}

// ---------------------------------------------------------------- easing ---

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ------------------------------------------------------------ vector font ---

struct Glyph {
    w: f32,
    strokes: &'static [&'static [[f32; 2]]],
}

fn glyph(ch: char) -> Glyph {
    const SPACE: Glyph = Glyph {
        w: 0.34,
        strokes: &[],
    };
    match ch {
        'A' => Glyph {
            w: 0.68,
            strokes: &[
                &[[0.06, 0.95], [0.34, 0.06], [0.62, 0.95]],
                &[[0.16, 0.66], [0.52, 0.66]],
            ],
        },
        'B' => Glyph {
            w: 0.64,
            strokes: &[
                &[
                    [0.10, 0.95],
                    [0.10, 0.06],
                    [0.40, 0.06],
                    [0.54, 0.14],
                    [0.55, 0.30],
                    [0.46, 0.44],
                    [0.34, 0.48],
                    [0.10, 0.48],
                ],
                &[
                    [0.34, 0.48],
                    [0.50, 0.54],
                    [0.58, 0.68],
                    [0.56, 0.84],
                    [0.42, 0.95],
                    [0.10, 0.95],
                ],
            ],
        },
        'C' => Glyph {
            w: 0.66,
            strokes: &[&[
                [0.58, 0.20],
                [0.46, 0.07],
                [0.28, 0.05],
                [0.13, 0.18],
                [0.06, 0.44],
                [0.08, 0.74],
                [0.20, 0.92],
                [0.38, 0.96],
                [0.54, 0.88],
                [0.60, 0.78],
            ]],
        },
        'D' => Glyph {
            w: 0.66,
            strokes: &[&[
                [0.10, 0.95],
                [0.10, 0.06],
                [0.34, 0.06],
                [0.50, 0.15],
                [0.59, 0.34],
                [0.60, 0.62],
                [0.51, 0.84],
                [0.35, 0.95],
                [0.10, 0.95],
            ]],
        },
        'E' => Glyph {
            w: 0.58,
            strokes: &[
                &[[0.52, 0.06], [0.10, 0.06], [0.10, 0.95], [0.54, 0.95]],
                &[[0.10, 0.49], [0.44, 0.49]],
            ],
        },
        'F' => Glyph {
            w: 0.56,
            strokes: &[
                &[[0.52, 0.06], [0.10, 0.06], [0.10, 0.95]],
                &[[0.10, 0.50], [0.43, 0.50]],
            ],
        },
        'G' => Glyph {
            w: 0.68,
            strokes: &[&[
                [0.60, 0.20],
                [0.48, 0.07],
                [0.30, 0.05],
                [0.14, 0.18],
                [0.06, 0.46],
                [0.09, 0.76],
                [0.22, 0.93],
                [0.40, 0.96],
                [0.56, 0.87],
                [0.60, 0.68],
                [0.60, 0.54],
                [0.36, 0.54],
            ]],
        },
        'H' => Glyph {
            w: 0.64,
            strokes: &[
                &[[0.10, 0.06], [0.10, 0.95]],
                &[[0.54, 0.06], [0.54, 0.95]],
                &[[0.10, 0.50], [0.54, 0.50]],
            ],
        },
        'I' => Glyph {
            w: 0.34,
            strokes: &[
                &[[0.17, 0.06], [0.17, 0.95]],
                &[[0.06, 0.06], [0.28, 0.06]],
                &[[0.06, 0.95], [0.28, 0.95]],
            ],
        },
        'J' => Glyph {
            w: 0.54,
            strokes: &[&[
                [0.44, 0.06],
                [0.44, 0.72],
                [0.38, 0.88],
                [0.25, 0.96],
                [0.12, 0.90],
                [0.07, 0.78],
            ]],
        },
        'K' => Glyph {
            w: 0.62,
            strokes: &[
                &[[0.10, 0.06], [0.10, 0.95]],
                &[[0.54, 0.06], [0.12, 0.54]],
                &[[0.24, 0.42], [0.56, 0.95]],
            ],
        },
        'L' => Glyph {
            w: 0.54,
            strokes: &[&[[0.10, 0.06], [0.10, 0.95], [0.50, 0.95]]],
        },
        'M' => Glyph {
            w: 0.80,
            strokes: &[&[
                [0.08, 0.95],
                [0.10, 0.06],
                [0.40, 0.64],
                [0.70, 0.06],
                [0.72, 0.95],
            ]],
        },
        'N' => Glyph {
            w: 0.66,
            strokes: &[&[[0.10, 0.95], [0.10, 0.06], [0.56, 0.95], [0.56, 0.06]]],
        },
        'O' => Glyph {
            w: 0.70,
            strokes: &[&[
                [0.35, 0.05],
                [0.17, 0.14],
                [0.08, 0.36],
                [0.08, 0.66],
                [0.18, 0.88],
                [0.35, 0.96],
                [0.52, 0.88],
                [0.62, 0.66],
                [0.62, 0.36],
                [0.53, 0.14],
                [0.35, 0.05],
            ]],
        },
        'P' => Glyph {
            w: 0.62,
            strokes: &[&[
                [0.10, 0.95],
                [0.10, 0.06],
                [0.38, 0.06],
                [0.52, 0.14],
                [0.56, 0.29],
                [0.50, 0.44],
                [0.36, 0.51],
                [0.10, 0.51],
            ]],
        },
        'Q' => Glyph {
            w: 0.70,
            strokes: &[
                &[
                    [0.35, 0.05],
                    [0.17, 0.14],
                    [0.08, 0.36],
                    [0.08, 0.66],
                    [0.18, 0.88],
                    [0.35, 0.96],
                    [0.52, 0.88],
                    [0.62, 0.66],
                    [0.62, 0.36],
                    [0.53, 0.14],
                    [0.35, 0.05],
                ],
                &[[0.42, 0.72], [0.62, 0.97]],
            ],
        },
        'R' => Glyph {
            w: 0.64,
            strokes: &[
                &[
                    [0.10, 0.95],
                    [0.10, 0.06],
                    [0.39, 0.06],
                    [0.53, 0.14],
                    [0.56, 0.29],
                    [0.49, 0.44],
                    [0.35, 0.50],
                    [0.10, 0.50],
                ],
                &[[0.33, 0.50], [0.57, 0.95]],
            ],
        },
        'S' => Glyph {
            w: 0.66,
            strokes: &[&[
                [0.58, 0.16],
                [0.48, 0.06],
                [0.30, 0.04],
                [0.14, 0.10],
                [0.08, 0.23],
                [0.14, 0.38],
                [0.33, 0.47],
                [0.52, 0.56],
                [0.60, 0.70],
                [0.56, 0.86],
                [0.42, 0.96],
                [0.22, 0.96],
                [0.08, 0.86],
            ]],
        },
        'T' => Glyph {
            w: 0.62,
            strokes: &[&[[0.06, 0.06], [0.56, 0.06]], &[[0.31, 0.06], [0.31, 0.95]]],
        },
        'U' => Glyph {
            w: 0.66,
            strokes: &[&[
                [0.10, 0.06],
                [0.10, 0.68],
                [0.17, 0.87],
                [0.33, 0.96],
                [0.49, 0.87],
                [0.56, 0.68],
                [0.56, 0.06],
            ]],
        },
        'V' => Glyph {
            w: 0.66,
            strokes: &[&[[0.06, 0.06], [0.33, 0.95], [0.60, 0.06]]],
        },
        'W' => Glyph {
            w: 0.84,
            strokes: &[&[
                [0.05, 0.06],
                [0.21, 0.95],
                [0.42, 0.36],
                [0.63, 0.95],
                [0.79, 0.06],
            ]],
        },
        'X' => Glyph {
            w: 0.64,
            strokes: &[&[[0.08, 0.06], [0.56, 0.95]], &[[0.56, 0.06], [0.08, 0.95]]],
        },
        'Y' => Glyph {
            w: 0.64,
            strokes: &[
                &[[0.06, 0.06], [0.32, 0.50], [0.58, 0.06]],
                &[[0.32, 0.50], [0.32, 0.95]],
            ],
        },
        'Z' => Glyph {
            w: 0.60,
            strokes: &[&[[0.08, 0.06], [0.52, 0.06], [0.08, 0.95], [0.52, 0.95]]],
        },
        // Lowercase glyphs used in "SwanStation" and "PCSX ReARMed".
        'w' => Glyph {
            w: 0.80,
            strokes: &[&[
                [0.04, 0.38],
                [0.18, 0.95],
                [0.38, 0.48],
                [0.56, 0.95],
                [0.74, 0.38],
            ]],
        },
        'a' => Glyph {
            w: 0.60,
            strokes: &[
                &[
                    [0.50, 0.48],
                    [0.40, 0.37],
                    [0.22, 0.38],
                    [0.09, 0.52],
                    [0.07, 0.72],
                    [0.16, 0.90],
                    [0.32, 0.96],
                    [0.46, 0.88],
                    [0.51, 0.72],
                ],
                &[[0.51, 0.38], [0.52, 0.95]],
            ],
        },
        'n' => Glyph {
            w: 0.58,
            strokes: &[
                &[[0.09, 0.38], [0.09, 0.95]],
                &[
                    [0.09, 0.54],
                    [0.20, 0.39],
                    [0.36, 0.38],
                    [0.48, 0.48],
                    [0.50, 0.66],
                    [0.50, 0.95],
                ],
            ],
        },
        't' => Glyph {
            w: 0.44,
            strokes: &[
                &[[0.22, 0.14], [0.22, 0.84], [0.29, 0.95], [0.40, 0.94]],
                &[[0.06, 0.38], [0.38, 0.38]],
            ],
        },
        'i' => Glyph {
            w: 0.26,
            strokes: &[&[[0.13, 0.39], [0.13, 0.95]], &[[0.12, 0.14], [0.14, 0.19]]],
        },
        'o' => Glyph {
            w: 0.60,
            strokes: &[&[
                [0.30, 0.37],
                [0.15, 0.44],
                [0.07, 0.62],
                [0.10, 0.83],
                [0.24, 0.95],
                [0.41, 0.94],
                [0.53, 0.80],
                [0.54, 0.58],
                [0.45, 0.42],
                [0.30, 0.37],
            ]],
        },
        'e' => Glyph {
            w: 0.58,
            strokes: &[&[
                [0.09, 0.64],
                [0.52, 0.64],
                [0.51, 0.48],
                [0.41, 0.38],
                [0.24, 0.38],
                [0.11, 0.49],
                [0.08, 0.70],
                [0.16, 0.89],
                [0.32, 0.96],
                [0.48, 0.90],
            ]],
        },
        'd' => Glyph {
            w: 0.60,
            strokes: &[
                &[
                    [0.50, 0.50],
                    [0.39, 0.38],
                    [0.21, 0.39],
                    [0.09, 0.54],
                    [0.08, 0.76],
                    [0.18, 0.92],
                    [0.34, 0.96],
                    [0.48, 0.87],
                ],
                &[[0.51, 0.05], [0.51, 0.95]],
            ],
        },
        // Digits for game titles (e.g. "RESIDENT EVIL 2", "GRAN TURISMO 2", "TEKKEN 3").
        '0' => Glyph {
            w: 0.62,
            strokes: &[&[
                [0.31, 0.06],
                [0.15, 0.16],
                [0.08, 0.40],
                [0.08, 0.64],
                [0.15, 0.86],
                [0.31, 0.95],
                [0.47, 0.86],
                [0.54, 0.64],
                [0.54, 0.40],
                [0.47, 0.16],
                [0.31, 0.06],
            ]],
        },
        '1' => Glyph {
            w: 0.44,
            strokes: &[
                &[[0.12, 0.24], [0.25, 0.06], [0.25, 0.95]],
                &[[0.10, 0.95], [0.38, 0.95]],
            ],
        },
        '2' => Glyph {
            w: 0.60,
            strokes: &[&[
                [0.09, 0.24],
                [0.18, 0.09],
                [0.34, 0.06],
                [0.49, 0.14],
                [0.52, 0.30],
                [0.42, 0.48],
                [0.08, 0.95],
                [0.54, 0.95],
            ]],
        },
        '3' => Glyph {
            w: 0.60,
            strokes: &[
                &[
                    [0.10, 0.18],
                    [0.22, 0.06],
                    [0.38, 0.06],
                    [0.50, 0.16],
                    [0.50, 0.34],
                    [0.38, 0.46],
                    [0.24, 0.48],
                ],
                &[
                    [0.38, 0.46],
                    [0.52, 0.58],
                    [0.52, 0.80],
                    [0.40, 0.94],
                    [0.22, 0.95],
                    [0.09, 0.84],
                ],
            ],
        },
        '4' => Glyph {
            w: 0.62,
            strokes: &[&[[0.44, 0.95], [0.44, 0.06], [0.07, 0.66], [0.56, 0.66]]],
        },
        '5' => Glyph {
            w: 0.60,
            strokes: &[&[
                [0.50, 0.06],
                [0.13, 0.06],
                [0.10, 0.46],
                [0.26, 0.38],
                [0.44, 0.42],
                [0.54, 0.58],
                [0.52, 0.80],
                [0.38, 0.95],
                [0.20, 0.95],
                [0.08, 0.84],
            ]],
        },
        '6' => Glyph {
            w: 0.60,
            strokes: &[&[
                [0.48, 0.14],
                [0.34, 0.06],
                [0.18, 0.14],
                [0.09, 0.38],
                [0.09, 0.72],
                [0.18, 0.92],
                [0.36, 0.95],
                [0.50, 0.84],
                [0.52, 0.64],
                [0.42, 0.48],
                [0.24, 0.46],
                [0.09, 0.58],
            ]],
        },
        '7' => Glyph {
            w: 0.58,
            strokes: &[&[[0.08, 0.06], [0.52, 0.06], [0.22, 0.95]]],
        },
        '8' => Glyph {
            w: 0.62,
            strokes: &[&[
                [0.31, 0.46],
                [0.16, 0.38],
                [0.12, 0.22],
                [0.20, 0.08],
                [0.31, 0.05],
                [0.42, 0.08],
                [0.50, 0.22],
                [0.46, 0.38],
                [0.31, 0.46],
                [0.14, 0.58],
                [0.10, 0.78],
                [0.20, 0.93],
                [0.31, 0.96],
                [0.42, 0.93],
                [0.52, 0.78],
                [0.48, 0.58],
                [0.31, 0.46],
            ]],
        },
        '9' => Glyph {
            w: 0.60,
            strokes: &[&[
                [0.51, 0.42],
                [0.38, 0.54],
                [0.20, 0.52],
                [0.09, 0.36],
                [0.11, 0.16],
                [0.26, 0.06],
                [0.44, 0.10],
                [0.52, 0.30],
                [0.52, 0.64],
                [0.43, 0.86],
                [0.28, 0.95],
                [0.13, 0.88],
            ]],
        },
        // Punctuation.
        ':' => Glyph {
            w: 0.28,
            strokes: &[&[[0.14, 0.32], [0.14, 0.38]], &[[0.14, 0.74], [0.14, 0.80]]],
        },
        '-' => Glyph {
            w: 0.44,
            strokes: &[&[[0.08, 0.52], [0.36, 0.52]]],
        },
        '.' => Glyph {
            w: 0.26,
            strokes: &[&[[0.13, 0.86], [0.13, 0.92]]],
        },
        ',' => Glyph {
            w: 0.28,
            strokes: &[&[[0.15, 0.82], [0.11, 0.98]]],
        },
        '\'' => Glyph {
            w: 0.24,
            strokes: &[&[[0.12, 0.08], [0.11, 0.28]]],
        },
        '!' => Glyph {
            w: 0.28,
            strokes: &[&[[0.14, 0.06], [0.14, 0.68]], &[[0.14, 0.86], [0.14, 0.93]]],
        },
        '?' => Glyph {
            w: 0.56,
            strokes: &[
                &[
                    [0.10, 0.22],
                    [0.20, 0.08],
                    [0.38, 0.07],
                    [0.48, 0.20],
                    [0.44, 0.38],
                    [0.28, 0.52],
                    [0.28, 0.68],
                ],
                &[[0.28, 0.86], [0.28, 0.93]],
            ],
        },
        '/' => Glyph {
            w: 0.46,
            strokes: &[&[[0.38, 0.06], [0.08, 0.95]]],
        },
        '+' => Glyph {
            w: 0.56,
            strokes: &[&[[0.28, 0.24], [0.28, 0.78]], &[[0.06, 0.51], [0.50, 0.51]]],
        },
        '&' => Glyph {
            w: 0.70,
            strokes: &[&[
                [0.62, 0.94],
                [0.16, 0.34],
                [0.15, 0.16],
                [0.28, 0.06],
                [0.42, 0.14],
                [0.40, 0.32],
                [0.10, 0.64],
                [0.12, 0.86],
                [0.28, 0.95],
                [0.48, 0.84],
                [0.60, 0.58],
            ]],
        },
        '(' => Glyph {
            w: 0.36,
            strokes: &[&[
                [0.28, 0.06],
                [0.14, 0.28],
                [0.10, 0.50],
                [0.14, 0.74],
                [0.28, 0.95],
            ]],
        },
        ')' => Glyph {
            w: 0.36,
            strokes: &[&[
                [0.08, 0.06],
                [0.22, 0.28],
                [0.26, 0.50],
                [0.22, 0.74],
                [0.08, 0.95],
            ]],
        },
        ' ' => SPACE,
        other => {
            let up = other.to_ascii_uppercase();
            if up != other {
                glyph(up)
            } else {
                SPACE
            }
        }
    }
}

/// Sanitize a game title for etching onto the bottom middle track: strip
/// diacritics via NFKD, uppercase, keep supported ASCII characters, collapse
/// whitespace.
pub fn sanitize_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.nfkd() {
        let mapped = match ch {
            'A'..='Z'
            | '0'..='9'
            | ':'
            | '-'
            | '.'
            | ','
            | '\''
            | '!'
            | '?'
            | '/'
            | '+'
            | '&'
            | '('
            | ')' => Some(ch),
            'a'..='z' => Some(ch.to_ascii_uppercase()),
            '_' | '\u{2013}' | '\u{2014}' => Some('-'),
            '\u{2018}' | '\u{2019}' => Some('\''),
            c if c.is_whitespace() => Some(' '),
            _ => None,
        };
        if let Some(c) = mapped {
            if c == ' ' {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(c);
                prev_space = false;
            }
        }
    }
    out.trim().to_string()
}

// ------------------------------------------------------------- arc strokes ---

#[derive(Clone, Debug)]
pub struct StrokePath {
    pub pts: Vec<[f32; 2]>,
    pub cum: Vec<f32>,
    pub len: f32,
    pub start_dist: f32,
    pub end_dist: f32,
}

#[derive(Clone, Debug)]
pub struct LabelStrokes {
    pub strokes: Vec<StrokePath>,
    pub total_len: f32,
    pub total_w: f32,
}

/// Map a glyph local point `(u, v)` onto the upright upper circular arc centered
/// at `-PI/2` (top of disc).
pub fn upper_arc_point(u: f32, v: f32, total_w: f32, r_mid: f32, height_px: f32) -> [f32; 2] {
    let theta = -FRAC_PI_2 + (u - total_w * 0.5) / r_mid;
    let r = r_mid + (0.5 - v) * height_px;
    [CX + theta.cos() * r, CY + theta.sin() * r]
}

/// Map a glyph local point `(u, v)` onto the inverted bottom circular arc
/// centered at `+PI/2` (exact 180-degree rotation of `upper_arc_point`).
pub fn inverted_bottom_arc_point(
    u: f32,
    v: f32,
    total_w: f32,
    r_mid: f32,
    height_px: f32,
) -> [f32; 2] {
    let theta = FRAC_PI_2 + (u - total_w * 0.5) / r_mid;
    let r = r_mid + (0.5 - v) * height_px;
    [CX + theta.cos() * r, CY + theta.sin() * r]
}

fn measure_text_width(text: &str, height_px: f32, tracking: f32) -> f32 {
    let mut total = 0.0;
    let mut count = 0usize;
    for ch in text.chars() {
        if count > 0 {
            total += tracking;
        }
        total += glyph(ch).w * height_px;
        count += 1;
    }
    total
}

pub fn build_label_strokes(
    text: &str,
    height_px: f32,
    tracking: f32,
    r_mid: f32,
    inverted_bottom: bool,
) -> LabelStrokes {
    let total_w = measure_text_width(text, height_px, tracking);
    let mut strokes = Vec::new();
    let mut cursor = 0.0f32;
    let mut total_len = 0.0f32;

    let map = |u: f32, v: f32| {
        if inverted_bottom {
            inverted_bottom_arc_point(u, v, total_w, r_mid, height_px)
        } else {
            upper_arc_point(u, v, total_w, r_mid, height_px)
        }
    };

    for ch in text.chars() {
        let g = glyph(ch);
        for raw in g.strokes {
            if raw.is_empty() {
                continue;
            }
            let mut pts = Vec::with_capacity(raw.len() * 3);
            for (p_idx, p0) in raw.iter().enumerate() {
                if p_idx == 0 {
                    pts.push(map(cursor + p0[0] * height_px, p0[1]));
                } else {
                    let prev = raw[p_idx - 1];
                    const SUBSTEPS: usize = 3;
                    for k in 1..=SUBSTEPS {
                        let t = k as f32 / SUBSTEPS as f32;
                        let u = cursor + (prev[0] + (p0[0] - prev[0]) * t) * height_px;
                        let v = prev[1] + (p0[1] - prev[1]) * t;
                        pts.push(map(u, v));
                    }
                }
            }
            let mut cum = Vec::with_capacity(pts.len());
            cum.push(0.0);
            let mut s_len = 0.0f32;
            for j in 1..pts.len() {
                s_len += (pts[j][0] - pts[j - 1][0]).hypot(pts[j][1] - pts[j - 1][1]);
                cum.push(s_len);
            }
            if s_len < 0.01 {
                s_len = 1.5;
            }
            strokes.push(StrokePath {
                pts,
                cum,
                len: s_len,
                start_dist: total_len,
                end_dist: total_len + s_len,
            });
            total_len += s_len;
        }
        cursor += g.w * height_px + tracking;
    }

    LabelStrokes {
        strokes,
        total_len,
        total_w,
    }
}

/// Build strokes for Core 0 (`SwanStation` on outer track) or Core 1 (`PCSX ReARMed` on inner track).
pub fn build_core_strokes(core_idx: usize) -> LabelStrokes {
    if core_idx == 0 {
        build_label_strokes(CORE_LABELS[0], 18.5, 2.0, TRACK_OUTER.r_mid, false)
    } else {
        build_label_strokes(CORE_LABELS[1], 14.0, 1.2, TRACK_INNER.r_mid, false)
    }
}

/// Fit and build strokes for the upside-down bottom middle-track game title,
/// dynamically scaling/truncating so even very long titles fit cleanly inside
/// ~115 degrees (`r = 85..111`, mid `98`).
pub fn build_title_strokes(raw_title: &str) -> LabelStrokes {
    let clean = sanitize_title(raw_title);
    if clean.is_empty() {
        return LabelStrokes {
            strokes: Vec::new(),
            total_len: 0.0,
            total_w: 0.0,
        };
    }
    let max_arc_w = TRACK_MID.r_mid * 115.0_f32.to_radians();
    // Preferred height/tracking matching the v2 preview.
    let (base_h, base_tr) = if clean.len() > 15 {
        (12.5, 1.5)
    } else {
        (14.0, 2.1)
    };
    let base_w = measure_text_width(&clean, base_h, base_tr);
    if base_w <= max_arc_w {
        return build_label_strokes(&clean, base_h, base_tr, TRACK_MID.r_mid, true);
    }
    // Scale down smoothly down to 10.2 px before truncating.
    let min_h = 10.2f32;
    let scale = (max_arc_w / base_w).clamp(min_h / base_h, 1.0);
    let h = base_h * scale;
    let tr = (base_tr * scale).max(1.0);
    if measure_text_width(&clean, h, tr) <= max_arc_w {
        return build_label_strokes(&clean, h, tr, TRACK_MID.r_mid, true);
    }
    // Truncate cleanly with "..." so angular span never exceeds ~115 deg.
    let chars: Vec<char> = clean.chars().collect();
    let mut keep = chars.len();
    while keep > 1 {
        keep -= 1;
        let candidate: String = chars[..keep]
            .iter()
            .collect::<String>()
            .trim_end()
            .to_string()
            + "...";
        if measure_text_width(&candidate, min_h, 1.0) <= max_arc_w {
            return build_label_strokes(&candidate, min_h, 1.0, TRACK_MID.r_mid, true);
        }
    }
    build_label_strokes(
        &clean.chars().take(1).collect::<String>(),
        min_h,
        1.0,
        TRACK_MID.r_mid,
        true,
    )
}

/// Sample the logical 312x312 coordinates of the laser tip at `progress` in `0..=1`.
pub fn sample_stroke_tip(data: &LabelStrokes, progress: f32) -> [f32; 2] {
    if data.strokes.is_empty() || data.total_len <= 0.0 {
        return [CX, CY - TRACK_OUTER.r_mid];
    }
    let target = progress.clamp(0.0, 1.0) * data.total_len;
    for (i, s) in data.strokes.iter().enumerate() {
        if target <= s.end_dist || i + 1 == data.strokes.len() {
            let local = (target - s.start_dist).clamp(0.0, s.len);
            for j in 1..s.pts.len() {
                if local <= s.cum[j] || j + 1 == s.pts.len() {
                    let seg_len = (s.cum[j] - s.cum[j - 1]).max(1e-4);
                    let t = ((local - s.cum[j - 1]) / seg_len).clamp(0.0, 1.0);
                    return [
                        s.pts[j - 1][0] + (s.pts[j][0] - s.pts[j - 1][0]) * t,
                        s.pts[j - 1][1] + (s.pts[j][1] - s.pts[j - 1][1]) * t,
                    ];
                }
            }
            return *s.pts.last().unwrap_or(&[CX, CY - TRACK_OUTER.r_mid]);
        }
    }
    [CX, CY - TRACK_OUTER.r_mid]
}

// -------------------------------------------------- anti-aliased rasterizer ---

#[derive(Copy, Clone, Debug)]
struct StrokeStyle {
    /// Core body RGBA (0..255).
    body: [u8; 4],
    /// Logical stroke diameter.
    width: f32,
    /// Optional luminous inner filament RGBA (alpha 0 disables).
    core: [u8; 4],
    core_width: f32,
    /// Optional soft outer glow RGBA (alpha 0 disables).
    glow: [u8; 4],
    glow_radius: f32,
}

impl StrokeStyle {
    fn max_radius(&self) -> f32 {
        let base = self.width * 0.5;
        if self.glow[3] > 0 {
            base.max(self.glow_radius)
        } else {
            base
        }
    }
}

/// Completely non-glowing dim matte slate-grey for the non-selected core.
fn dim_matte_style(core_idx: usize) -> StrokeStyle {
    StrokeStyle {
        body: [115, 138, 152, 87], // rgba(115, 138, 152, 0.34)
        width: if core_idx == 0 { 1.85 } else { 1.55 },
        core: [0, 0, 0, 0],
        core_width: 0.0,
        glow: [0, 0, 0, 0],
        glow_radius: 0.0,
    }
}

/// Non-glowing cool silver for the upside-down bottom middle-track game title.
fn title_silver_style() -> StrokeStyle {
    StrokeStyle {
        body: [165, 185, 198, 122], // rgba(165, 185, 198, 0.48)
        width: 1.55,
        core: [0, 0, 0, 0],
        core_width: 0.0,
        glow: [0, 0, 0, 0],
        glow_radius: 0.0,
    }
}

/// Bright solid glowing PlayStation cyan for the selected core (both initial
/// flip and Left/Right preview, as well as settled post-burn state).
fn glowing_cyan_style(core_idx: usize) -> StrokeStyle {
    let w = if core_idx == 0 { 2.25 } else { 1.90 };
    StrokeStyle {
        body: [56, 214, 255, 250], // #38d6ff
        width: w,
        core: [226, 251, 255, 215], // luminous cyan-white inner core
        core_width: w * 0.46,
        glow: [0, 180, 255, 118], // soft PlayStation cyan halo
        glow_radius: w * 2.55,
    }
}

#[inline]
fn dist_sq_point_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-8 {
        let ex = px - ax;
        let ey = py - ay;
        return ex * ex + ey * ey;
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0);
    let qx = ax + dx * t - px;
    let qy = ay + dy * t - py;
    qx * qx + qy * qy
}

#[inline]
fn blend_over(dst: &mut [u8], sr: f32, sg: f32, sb: f32, sa: f32) {
    if sa <= 0.0005 {
        return;
    }
    let sa = sa.clamp(0.0, 1.0);
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-5 {
        return;
    }
    let inv = 1.0 / out_a;
    let dr = dst[0] as f32;
    let dg = dst[1] as f32;
    let db = dst[2] as f32;
    let r = (sr * sa + dr * da * (1.0 - sa)) * inv;
    let g = (sg * sa + dg * da * (1.0 - sa)) * inv;
    let b = (sb * sa + db * da * (1.0 - sa)) * inv;
    dst[0] = r.round().clamp(0.0, 255.0) as u8;
    dst[1] = g.round().clamp(0.0, 255.0) as u8;
    dst[2] = b.round().clamp(0.0, 255.0) as u8;
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

/// Annular clip coverage for `r_min..r_max` with 0.65-texel anti-aliasing.
#[inline]
fn annulus_mask(lx: f32, ly: f32, r_min: f32, r_max: f32, aa: f32) -> f32 {
    let r = (lx - CX).hypot(ly - CY);
    let inner = smoothstep(r_min - aa, r_min + aa, r);
    let outer = 1.0 - smoothstep(r_max - aa, r_max + aa, r);
    inner * outer
}

/// Draw subtle concentric divider rings (`DIVIDER_RADII`) onto an RGBA buffer.
fn draw_divider_rings(rgba: &mut [u8], size: u32) {
    let scale = size as f32 / DISC_SIZE as f32;
    let inv = 1.0 / scale;
    let aa = 0.65 * inv;
    let half_w = 0.85 * 0.5;
    let alpha_base = 0.14;
    let (sr, sg, sb) = (135.0, 182.0, 206.0);

    for y in 0..size {
        let ly = (y as f32 + 0.5) * inv;
        let dy = ly - CY;
        for x in 0..size {
            let lx = (x as f32 + 0.5) * inv;
            let r = (lx - CX).hypot(dy);
            if r < R_PRINT_IN - aa || r > R_PRINT_OUT + aa {
                continue;
            }
            let mut min_d = f32::INFINITY;
            for &rd in &DIVIDER_RADII {
                min_d = min_d.min((r - rd).abs());
            }
            if min_d < half_w + aa {
                let cov = (1.0 - smoothstep(half_w - aa, half_w + aa, min_d))
                    * annulus_mask(lx, ly, R_PRINT_IN, R_PRINT_OUT, aa);
                if cov > 0.001 {
                    let i = ((y * size + x) * 4) as usize;
                    blend_over(&mut rgba[i..i + 4], sr, sg, sb, alpha_base * cov);
                }
            }
        }
    }
}

/// Rasterize `data` up to `progress` (in `0..=1`) using an exact distance field
/// so stroke corners have zero overlap blobs, clipped to `clip_r`.
fn rasterize_strokes(
    rgba: &mut [u8],
    size: u32,
    data: &LabelStrokes,
    progress: f32,
    style: StrokeStyle,
    clip_r: (f32, f32),
    hot_trail: bool,
) {
    let target = progress.clamp(0.0, 1.0) * data.total_len;
    if target <= 0.0 || data.strokes.is_empty() {
        return;
    }
    let scale = size as f32 / DISC_SIZE as f32;
    let inv = 1.0 / scale;
    let aa = 0.65 * inv;
    let trail_len = (data.total_len * 0.14).max(22.0);
    // Cool the hot trail smoothly to 0 in the final 8% of progress so the final
    // burn frame settles cleanly into the glowing cyan state without a pop.
    let trail_amp = if hot_trail && progress > 0.0 && progress < 1.0 {
        ((1.0 - progress) / 0.08).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let max_r = style
        .max_radius()
        .max(if trail_amp > 0.0 { 4.4 } else { 0.0 })
        + aa;
    let max_r_sq = max_r * max_r;

    // Collect clipped segments and their tight texel bounding box.
    struct Seg {
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
        heat: f32,
    }
    let mut segs = Vec::new();
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);

    for s in &data.strokes {
        if target <= s.start_dist {
            break;
        }
        let local = (target - s.start_dist).min(s.len);
        if s.pts.len() == 1 {
            let p = s.pts[0];
            let heat = if trail_amp > 0.0 {
                (1.0 - (target - s.end_dist).max(0.0) / trail_len).clamp(0.0, 1.0) * trail_amp
            } else {
                0.0
            };
            segs.push(Seg {
                ax: p[0],
                ay: p[1],
                bx: p[0],
                by: p[1],
                heat,
            });
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
            continue;
        }
        for j in 1..s.pts.len() {
            let a = s.pts[j - 1];
            let b_raw = s.pts[j];
            let c0 = s.cum[j - 1];
            let c1 = s.cum[j];
            if local < c0 {
                break;
            }
            let (bx, by, seg_end_dist) = if local >= c1 {
                (b_raw[0], b_raw[1], s.start_dist + c1)
            } else {
                let seg_len = (c1 - c0).max(1e-4);
                let t = ((local - c0) / seg_len).clamp(0.0, 1.0);
                (
                    a[0] + (b_raw[0] - a[0]) * t,
                    a[1] + (b_raw[1] - a[1]) * t,
                    target,
                )
            };
            let heat = if trail_amp > 0.0 {
                let h = (1.0 - (target - seg_end_dist).max(0.0) / trail_len).clamp(0.0, 1.0);
                h * h * trail_amp
            } else {
                0.0
            };
            segs.push(Seg {
                ax: a[0],
                ay: a[1],
                bx,
                by,
                heat,
            });
            min_x = min_x.min(a[0]).min(bx);
            max_x = max_x.max(a[0]).max(bx);
            min_y = min_y.min(a[1]).min(by);
            max_y = max_y.max(a[1]).max(by);
            if local < c1 {
                break;
            }
        }
    }
    if segs.is_empty() {
        return;
    }

    let bx0 = ((min_x - max_r) * scale).floor().max(0.0) as u32;
    let by0 = ((min_y - max_r) * scale).floor().max(0.0) as u32;
    let bx1 = ((max_x + max_r) * scale).ceil().min(size as f32) as u32;
    let by1 = ((max_y + max_r) * scale).ceil().min(size as f32) as u32;
    if bx1 <= bx0 || by1 <= by0 {
        return;
    }

    let bw = (bx1 - bx0) as usize;
    let bh = (by1 - by0) as usize;
    let mut dist_sq = vec![f32::INFINITY; bw * bh];
    let mut heat_field = if trail_amp > 0.0 {
        vec![0.0f32; bw * bh]
    } else {
        Vec::new()
    };

    for seg in &segs {
        let sx0 = ((seg.ax.min(seg.bx) - max_r) * scale)
            .floor()
            .max(bx0 as f32) as u32;
        let sy0 = ((seg.ay.min(seg.by) - max_r) * scale)
            .floor()
            .max(by0 as f32) as u32;
        let sx1 = ((seg.ax.max(seg.bx) + max_r) * scale)
            .ceil()
            .min(bx1 as f32) as u32;
        let sy1 = ((seg.ay.max(seg.by) + max_r) * scale)
            .ceil()
            .min(by1 as f32) as u32;
        for y in sy0..sy1 {
            let ly = (y as f32 + 0.5) * inv;
            let row = (y - by0) as usize * bw;
            for x in sx0..sx1 {
                let lx = (x as f32 + 0.5) * inv;
                let d2 = dist_sq_point_segment(lx, ly, seg.ax, seg.ay, seg.bx, seg.by);
                if d2 < max_r_sq {
                    let idx = row + (x - bx0) as usize;
                    if d2 < dist_sq[idx] {
                        dist_sq[idx] = d2;
                    }
                    if seg.heat > 0.001 {
                        let d = d2.sqrt();
                        let h_cov = (1.0 - smoothstep(0.0, 4.3, d)) * seg.heat;
                        if h_cov > heat_field[idx] {
                            heat_field[idx] = h_cov;
                        }
                    }
                }
            }
        }
    }

    let half_w = style.width * 0.5;
    let core_half_w = style.core_width * 0.5;
    let body_a = style.body[3] as f32 / 255.0;
    let core_a = style.core[3] as f32 / 255.0;
    let glow_a = style.glow[3] as f32 / 255.0;

    for y in by0..by1 {
        let ly = (y as f32 + 0.5) * inv;
        let row = (y - by0) as usize * bw;
        for x in bx0..bx1 {
            let idx = row + (x - bx0) as usize;
            let d2 = dist_sq[idx];
            if !d2.is_finite() {
                continue;
            }
            let lx = (x as f32 + 0.5) * inv;
            let clip = annulus_mask(lx, ly, clip_r.0, clip_r.1, aa);
            if clip <= 0.001 {
                continue;
            }
            let d = d2.sqrt();
            let px_i = ((y * size + x) * 4) as usize;
            let dst = &mut rgba[px_i..px_i + 4];

            if glow_a > 0.0 && d < style.glow_radius {
                let g = (1.0 - d / style.glow_radius).powf(1.65);
                blend_over(
                    dst,
                    style.glow[0] as f32,
                    style.glow[1] as f32,
                    style.glow[2] as f32,
                    glow_a * g * clip,
                );
            }
            if d < half_w + aa {
                let cov = (1.0 - smoothstep(half_w - aa, half_w + aa, d)) * clip;
                blend_over(
                    dst,
                    style.body[0] as f32,
                    style.body[1] as f32,
                    style.body[2] as f32,
                    body_a * cov,
                );
            }
            if core_a > 0.0 && d < core_half_w + aa {
                let cov = (1.0 - smoothstep(core_half_w - aa, core_half_w + aa, d)) * clip;
                blend_over(
                    dst,
                    style.core[0] as f32,
                    style.core[1] as f32,
                    style.core[2] as f32,
                    core_a * cov,
                );
            }
            if !heat_field.is_empty() {
                let h = heat_field[idx] * clip;
                if h > 0.002 {
                    // Electric cyan outer heat bloom + white-hot incandescent core.
                    blend_over(dst, 56.0, 214.0, 255.0, 0.58 * h);
                    if d < 1.55 + aa {
                        let c_cov = (1.0 - smoothstep(1.25 - aa, 1.25 + aa, d)) * h;
                        blend_over(dst, 242.0, 254.0, 255.0, 0.96 * c_cov);
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------- texture builders ---

/// Default texel side length for the disc underside at the current panel density
/// (312 at 1x, 416 at 4/3x KONKR, capped at 624 for fast upload).
pub fn disc_tex_size() -> u32 {
    px(DISC_SIZE).clamp(DISC_SIZE, DISC_SIZE * 2)
}

/// Obsidian-black optical underside (`psx_board.png`) with:
/// - subtle concentric track divider rings (`r = 58.0, 84.5, 111.5, 138.0`),
/// - permanently etched upside-down bottom middle-track game title (non-glowing cool silver),
/// - both core tracks' non-glowing dim matte slate-grey etchings.
pub fn render_underside_base(title: &str, tex_size: u32) -> CartFace {
    let mut rgba = {
        let raw = home::board_rgba(HomeMould::Psx, false);
        let cur = px(DISC_SIZE);
        if cur == tex_size && raw.len() == (tex_size * tex_size * 4) as usize {
            raw
        } else {
            let (decoded, sw, sh) = crate::art::decode_png_bytes(HomeMould::Psx.art().board)
                .expect("psx_board.png decodes");
            if (sw, sh) == (tex_size, tex_size) {
                decoded
            } else {
                crate::native_assets::resample(&decoded, sw, sh, tex_size, tex_size)
            }
        }
    };

    draw_divider_rings(&mut rgba, tex_size);

    let title_strokes = build_title_strokes(title);
    rasterize_strokes(
        &mut rgba,
        tex_size,
        &title_strokes,
        1.0,
        title_silver_style(),
        (TRACK_MID.r_min, TRACK_MID.r_max),
        false,
    );

    for core_idx in 0..2 {
        let strokes = build_core_strokes(core_idx);
        rasterize_strokes(
            &mut rgba,
            tex_size,
            &strokes,
            1.0,
            dim_matte_style(core_idx),
            (R_PRINT_IN, R_PRINT_OUT),
            false,
        );
    }

    CartFace {
        rgba,
        w: DISC_SIZE,
        h: DISC_SIZE,
    }
}

/// Transparent overlay holding ONLY `core_idx` (0 = SwanStation, 1 = PCSX ReARMed)
/// in the bright solid glowing PlayStation cyan style (zero rails/brackets).
pub fn render_core_track_glowing(core_idx: usize, tex_size: u32) -> CartFace {
    let mut rgba = vec![0u8; (tex_size * tex_size * 4) as usize];
    let strokes = build_core_strokes(core_idx);
    rasterize_strokes(
        &mut rgba,
        tex_size,
        &strokes,
        1.0,
        glowing_cyan_style(core_idx),
        (R_PRINT_IN, R_PRINT_OUT),
        false,
    );
    CartFace {
        rgba,
        w: DISC_SIZE,
        h: DISC_SIZE,
    }
}

/// Render a single burn frame for `core_idx` at `progress` (`0..=1`) onto a fresh
/// transparent `tex_size x tex_size` buffer (used both by incremental diffing and tests).
pub fn render_burn_frame(core_idx: usize, progress: f32, tex_size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (tex_size * tex_size * 4) as usize];
    let strokes = build_core_strokes(core_idx);
    rasterize_strokes(
        &mut rgba,
        tex_size,
        &strokes,
        progress,
        glowing_cyan_style(core_idx),
        (R_PRINT_IN, R_PRINT_OUT),
        true,
    );
    rgba
}

// ------------------------------------------------- incremental burn patches ---

/// Minimal changed sub-rectangle for `update_texture_region` (same strategy as
/// `label_scene::Ink`, avoiding full-texture uploads during active burn).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BurnPatch {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Precomputed incremental patches and laser tip positions for burning one core.
#[derive(Clone, Debug)]
pub struct BurnReveal {
    pub size: u32,
    pub patches: Vec<BurnPatch>,
    pub tips: Vec<[f32; 2]>,
}

impl BurnReveal {
    /// Diff `before` and `after` (both `size x size` RGBA) into a tight sub-rect patch.
    pub fn diff_patch(before: &[u8], after: &[u8], size: u32) -> BurnPatch {
        let empty = BurnPatch {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            rgba: Vec::new(),
        };
        let expected = (size * size * 4) as usize;
        if before.len() != expected || after.len() != expected {
            return empty;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (size, size, 0u32, 0u32);
        let stride = (size * 4) as usize;
        for y in 0..size {
            let row = (y as usize) * stride..(y as usize + 1) * stride;
            if before[row.clone()] == after[row] {
                continue;
            }
            for x in 0..size {
                let i = (y * size + x) as usize * 4;
                if before[i..i + 4] != after[i..i + 4] {
                    x0 = x0.min(x);
                    x1 = x1.max(x + 1);
                    y0 = y0.min(y);
                    y1 = y1.max(y + 1);
                }
            }
        }
        if x1 <= x0 || y1 <= y0 {
            return empty;
        }
        let (pw, ph) = (x1 - x0, y1 - y0);
        let mut rgba = Vec::with_capacity((pw * ph * 4) as usize);
        for y in y0..y1 {
            let from = ((y * size + x0) * 4) as usize;
            rgba.extend_from_slice(&after[from..from + (pw * 4) as usize]);
        }
        BurnPatch {
            x: x0,
            y: y0,
            w: pw,
            h: ph,
            rgba,
        }
    }

    /// Build all `steps` incremental patches + laser tip positions for `core_idx`.
    pub fn build(core_idx: usize, tex_size: u32, steps: usize) -> Self {
        let steps = steps.max(1);
        let strokes = build_core_strokes(core_idx);
        let style = glowing_cyan_style(core_idx);
        let len = (tex_size * tex_size * 4) as usize;
        let mut prev = vec![0u8; len];
        let mut cur = vec![0u8; len];
        let mut patches = Vec::with_capacity(steps);
        let mut tips = Vec::with_capacity(steps);

        for step in 0..steps {
            let progress = (step + 1) as f32 / steps as f32;
            cur.fill(0);
            rasterize_strokes(
                &mut cur,
                tex_size,
                &strokes,
                progress,
                style,
                (R_PRINT_IN, R_PRINT_OUT),
                true,
            );
            patches.push(Self::diff_patch(&prev, &cur, tex_size));
            tips.push(sample_stroke_tip(&strokes, progress));
            std::mem::swap(&mut prev, &mut cur);
        }

        BurnReveal {
            size: tex_size,
            patches,
            tips,
        }
    }

    /// Map burn progress `0..=1` to the step index `0..self.patches.len()`.
    pub fn step_for(&self, progress: f32) -> usize {
        if self.patches.is_empty() {
            return 0;
        }
        let max_idx = self.patches.len() - 1;
        ((progress.clamp(0.0, 1.0) * self.patches.len() as f32).floor() as usize).min(max_idx)
    }

    /// Apply patch `p` onto a CPU RGBA buffer (for tests and offline verification).
    pub fn apply_patch(buf: &mut [u8], size: u32, p: &BurnPatch) {
        if p.w == 0 || p.h == 0 {
            return;
        }
        for row in 0..p.h {
            let dst = (((p.y + row) * size + p.x) * 4) as usize;
            let src = (row * p.w * 4) as usize;
            let n = (p.w * 4) as usize;
            buf[dst..dst + n].copy_from_slice(&p.rgba[src..src + n]);
        }
    }
}

// ------------------------------------------------- procedural GPU sprites ---

/// Subtle annular optical iridescence + spin-streak + hub-tick overlay rotated
/// via `Draw::Turned` while the platter spins during burn.
pub fn spin_sheen_face(tex_size: u32) -> CartFace {
    let mut rgba = vec![0u8; (tex_size * tex_size * 4) as usize];
    let scale = tex_size as f32 / DISC_SIZE as f32;
    let inv = 1.0 / scale;
    let aa = 0.7 * inv;

    for y in 0..tex_size {
        let ly = (y as f32 + 0.5) * inv;
        let dy = ly - CY;
        for x in 0..tex_size {
            let lx = (x as f32 + 0.5) * inv;
            let dx = lx - CX;
            let r = dx.hypot(dy);
            if r < R_HOLE - aa || r > R_OUTER + aa {
                continue;
            }
            let mask = annulus_mask(lx, ly, R_HOLE, R_OUTER, aa);
            let ang = dy.atan2(dx);
            let aniso = 0.72 * (2.0 * (ang + 0.55)).cos() + 0.28 * (4.0 * (ang - 0.30)).cos();
            let i = ((y * tex_size + x) * 4) as usize;

            if r < R_CLAMP {
                let gate = smoothstep(0.95, 1.0, (ang * 4.0).cos()) * 0.16;
                let a = (gate + aniso.max(0.0) * 0.06) * mask;
                if a > 0.002 {
                    rgba[i] = 170;
                    rgba[i + 1] = 200;
                    rgba[i + 2] = 225;
                    rgba[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            } else if r < R_PRINT_IN {
                let tick = smoothstep(0.92, 1.0, (ang * 12.0).cos()) * 0.18;
                let a = (tick + aniso.max(0.0) * 0.14) * mask;
                if a > 0.002 {
                    rgba[i] = 195;
                    rgba[i + 1] = 222;
                    rgba[i + 2] = 248;
                    rgba[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            } else {
                let flare = aniso.max(0.0).powf(2.1);
                let phase = ang * 3.0 + r * 0.048;
                let streak = (ang * 3.0 + r * 0.02).cos().max(0.0).powf(14.0) * 0.18;
                let cr = (flare * (0.28 + 0.22 * phase.sin()) + streak * 0.6).clamp(0.0, 1.0);
                let cg =
                    (flare * (0.38 + 0.24 * (phase + 2.1).sin()) + streak * 0.85).clamp(0.0, 1.0);
                let cb = (flare * (0.72 + 0.24 * (phase + 4.2).sin()) + streak).clamp(0.0, 1.0);
                let a = ((flare * 0.22 + streak * 0.28) * mask).clamp(0.0, 0.38);
                if a > 0.002 {
                    rgba[i] = (cr * 255.0).round() as u8;
                    rgba[i + 1] = (cg * 255.0).round() as u8;
                    rgba[i + 2] = (cb * 255.0).round() as u8;
                    rgba[i + 3] = (a * 255.0).round() as u8;
                }
            }
        }
    }

    CartFace {
        rgba,
        w: DISC_SIZE,
        h: DISC_SIZE,
    }
}

/// Top-right Option 1 gunmetal optical emitter pod sprite (support arm +
/// rounded gunmetal housing with cyan rim + dark lens bezel at `EMITTER_LENS_LOCAL`).
pub fn emitter_pod_face() -> CartFace {
    let (w, h) = (px(EMITTER_W), px(EMITTER_H));
    let scale = w as f32 / EMITTER_W as f32;
    let inv = 1.0 / scale;
    let aa = 0.7 * inv;
    let mut rgba = vec![0u8; (w * h * 4) as usize];

    // Arm goes from sleek pivot cap (84, 13) into pod body (48, 36).
    let (arm_ax, arm_ay) = (84.0f32, 13.0f32);
    let (arm_bx, arm_by) = (48.0f32, 36.0f32);
    // Pod rounded rectangle centered at (41, 40), half-extents (22, 16), corner r=7.
    let (pcx, pcy, phx, phy, pr) = (41.0f32, 40.0f32, 22.0f32, 16.0f32, 7.0f32);
    let (lx, ly) = (EMITTER_LENS_LOCAL[0], EMITTER_LENS_LOCAL[1]);

    for y in 0..h {
        let py = (y as f32 + 0.5) * inv;
        for x in 0..w {
            let px_l = (x as f32 + 0.5) * inv;
            let idx = ((y * w + x) * 4) as usize;
            let dst = &mut rgba[idx..idx + 4];

            // 1. Support arm + finished metallic pivot hub at its outer end.
            let arm_d = dist_sq_point_segment(px_l, py, arm_ax, arm_ay, arm_bx, arm_by).sqrt();
            if arm_d < 4.6 + aa {
                let cov = 1.0 - smoothstep(4.2 - aa, 4.2 + aa, arm_d);
                let hi = 1.0 - smoothstep(1.2, 3.8, arm_d);
                blend_over(
                    dst,
                    51.0 + 36.0 * hi,
                    65.0 + 44.0 * hi,
                    85.0 + 48.0 * hi,
                    cov,
                );
            }
            let pivot_d = (px_l - arm_ax).hypot(py - arm_ay);
            if pivot_d < 7.2 + aa {
                let cov = 1.0 - smoothstep(6.6 - aa, 6.6 + aa, pivot_d);
                blend_over(dst, 30.0, 41.0, 59.0, cov);
                let ring_d = (pivot_d - 5.4).abs();
                if ring_d < 1.1 + aa {
                    let r_cov = 1.0 - smoothstep(0.75 - aa, 0.75 + aa, ring_d);
                    blend_over(dst, 100.0, 148.0, 178.0, 0.75 * r_cov);
                }
                if pivot_d < 2.2 + aa {
                    let c_cov = 1.0 - smoothstep(1.8 - aa, 1.8 + aa, pivot_d);
                    blend_over(dst, 56.0, 214.0, 255.0, 0.55 * c_cov);
                }
            }

            // 2. Rounded gunmetal housing SDF + recessed tech rib + status LED.
            let qx = (px_l - pcx).abs() - (phx - pr);
            let qy = (py - pcy).abs() - (phy - pr);
            let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - pr;
            if sdf < aa + 1.2 {
                let fill_cov = 1.0 - smoothstep(-aa, aa, sdf);
                if fill_cov > 0.001 {
                    let grad = ((py - (pcy - phy)) / (2.0 * phy)).clamp(0.0, 1.0);
                    let r = 38.0 - 13.0 * grad;
                    let g = 52.0 - 15.0 * grad;
                    let b = 72.0 - 18.0 * grad;
                    blend_over(dst, r, g, b, fill_cov);
                    // Subtle inner machined recess line.
                    if (py - 33.0).abs() < 1.1 && px_l > 27.0 && px_l < 55.0 {
                        blend_over(dst, 90.0, 130.0, 158.0, 0.25 * fill_cov);
                    }
                    // Tiny cyan power-status LED on upper-right of pod.
                    let led_d = (px_l - 53.0).hypot(py - 33.0);
                    if led_d < 2.6 + aa {
                        let l_cov = 1.0 - smoothstep(1.4, 2.6 + aa, led_d);
                        blend_over(dst, 56.0, 214.0, 255.0, 0.92 * l_cov);
                    }
                }
                // Crisp cyan tech rim border.
                let rim_d = (sdf + 0.7).abs();
                if rim_d < 1.35 + aa {
                    let rim_cov = 1.0 - smoothstep(1.05 - aa, 1.05 + aa, rim_d);
                    blend_over(dst, 56.0, 214.0, 255.0, 0.72 * rim_cov);
                }
            }

            // 3. Optical lens housing ring at bottom-left nose.
            let lens_d = (px_l - lx).hypot(py - ly);
            if lens_d < 7.2 + aa {
                let cov = 1.0 - smoothstep(6.6 - aa, 6.6 + aa, lens_d);
                blend_over(dst, 14.0, 24.0, 36.0, cov);
                let ring_d = (lens_d - 5.5).abs();
                if ring_d < 1.2 + aa {
                    let r_cov = 1.0 - smoothstep(0.85 - aa, 0.85 + aa, ring_d);
                    blend_over(dst, 56.0, 214.0, 255.0, 0.85 * r_cov);
                }
            }
        }
    }

    CartFace {
        rgba,
        w: EMITTER_W,
        h: EMITTER_H,
    }
}

/// Soft radial cyan-to-white glow sprite (used for lens glow, disc surface
/// bounce light, plasma burn spark, and ballistic micro-sparks).
pub fn radial_glow_face(side: u32) -> CartFace {
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    let c = side as f32 * 0.5;
    let inv_r = 1.0 / c;
    for y in 0..side {
        let dy = (y as f32 + 0.5 - c) * inv_r;
        for x in 0..side {
            let dx = (x as f32 + 0.5 - c) * inv_r;
            let d = dx.hypot(dy);
            if d >= 1.0 {
                continue;
            }
            // Match HTML radial gradient stops: 0 white -> 0.28 bright cyan -> 0.65 #00b4ff -> 1.0 clear.
            let (r, g, b, a): (f32, f32, f32, f32) = if d < 0.28 {
                let t = d / 0.28;
                (255.0 - 130.0 * t, 255.0 - 19.0 * t, 255.0, 0.98 - 0.12 * t)
            } else if d < 0.65 {
                let t = (d - 0.28) / 0.37;
                (125.0 * (1.0 - t), 236.0 - 56.0 * t, 255.0, 0.86 - 0.52 * t)
            } else {
                let t = (d - 0.65) / 0.35;
                let fade = (1.0 - t) * (1.0 - t);
                (0.0, 180.0, 255.0, 0.34 * fade)
            };
            let i = ((y * side + x) * 4) as usize;
            rgba[i] = r.round().clamp(0.0, 255.0) as u8;
            rgba[i + 1] = g.round().clamp(0.0, 255.0) as u8;
            rgba[i + 2] = b.round().clamp(0.0, 255.0) as u8;
            rgba[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    CartFace {
        rgba,
        w: side,
        h: side,
    }
}

/// Horizontal 3-layer PlayStation cyan laser beam strip (wide `#00b4ff` bloom,
/// vivid `#38d6ff` mid beam, white-hot `#eefdff` core) stretched between emitter
/// and laser tip with `oriented_beam_quad`.
pub fn beam_strip_face(w: u32, h: u32) -> CartFace {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let half_h = h as f32 * 0.5;
    for y in 0..h {
        let ny = ((y as f32 + 0.5) - half_h).abs() / half_h;
        let outer = (1.0 - ny).max(0.0).powf(2.4);
        let mid = (-ny * ny * 16.0).exp();
        let core = (-ny * ny * 72.0).exp();
        for x in 0..w {
            let nx = (x as f32 + 0.5) / w as f32;
            let end_fade = smoothstep(0.0, 0.05, nx) * smoothstep(0.0, 0.05, 1.0 - nx);
            let i = ((y * w + x) * 4) as usize;
            let dst = &mut rgba[i..i + 4];
            blend_over(dst, 0.0, 180.0, 255.0, 0.42 * outer * end_fade);
            blend_over(dst, 56.0, 214.0, 255.0, 0.86 * mid * end_fade);
            blend_over(dst, 238.0, 253.0, 255.0, 0.98 * core * end_fade);
        }
    }
    CartFace { rgba, w, h }
}

/// Crisp 4-point diffraction star sprite drawn at the laser burn tip.
pub fn diffraction_star_face(side: u32) -> CartFace {
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    let c = side as f32 * 0.5;
    let inv = 1.0 / c;
    for y in 0..side {
        let ny = (y as f32 + 0.5 - c) * inv;
        for x in 0..side {
            let nx = (x as f32 + 0.5 - c) * inv;
            let ax = nx.abs();
            let ay = ny.abs();
            // Horizontal arm extends full radius; vertical arm extends 0.72x.
            let h_arm = (1.0 - ax).max(0.0).powf(1.8) * (-ay * ay * 180.0).exp();
            let v_arm = (1.0 - ay / 0.74).max(0.0).powf(1.8) * (-ax * ax * 180.0).exp();
            let core = (-(ax * ax + ay * ay) * 24.0).exp();
            let a = (h_arm.max(v_arm) * 0.95 + core * 0.9).clamp(0.0, 1.0);
            if a > 0.002 {
                let i = ((y * side + x) * 4) as usize;
                rgba[i] = (218.0 + 37.0 * core).round().clamp(0.0, 255.0) as u8;
                rgba[i + 1] = (250.0 + 5.0 * core).round().clamp(0.0, 255.0) as u8;
                rgba[i + 2] = 255;
                rgba[i + 3] = (a * 255.0).round() as u8;
            }
        }
    }
    CartFace {
        rgba,
        w: side,
        h: side,
    }
}

// ---------------------------------------------- perspective & screen math ---

/// Where the opened PSX disc rests on a canvas of logical width `canvas_w` (480 high).
pub fn disc_stage_rect(canvas_w: f32) -> Placed {
    let d = STAGE_DIAMETER.min(canvas_w - 40.0);
    Placed {
        x: (canvas_w - d) * 0.5,
        y: STAGE_CENTER_Y - d * 0.5,
        w: d,
        h: d,
    }
}

/// Linearly interpolate the disc rect between its shelf resting box and its
/// opened stage box using eased openness `t` in `0..=1`.
pub fn disc_rect_at(shelf: Placed, stage: Placed, t: f32) -> Placed {
    let t = ease_in_out_cubic(t);
    Placed {
        x: shelf.x + (stage.x - shelf.x) * t,
        y: shelf.y + (stage.y - shelf.y) * t,
        w: shelf.w + (stage.w - shelf.w) * t,
        h: shelf.h + (stage.h - shelf.h) * t,
    }
}

/// Horizontal screen span covered by the PSX disc picker so side carts stay clear.
pub fn disc_picker_span(shelf: Placed, openness: f32, canvas_w: f32) -> [f32; 2] {
    let rect = disc_rect_at(shelf, disc_stage_rect(canvas_w), openness);
    [rect.x - 8.0, rect.x + rect.w + 8.0]
}

/// Horizontal Y-axis 3D perspective trapezoid corners `[tl, tr, br, bl]` for a
/// disc placed at `rect` rotated by `flip_angle` radians (`0` = front, `PI` = back).
/// Returns `(corners, showing_back)`.
pub fn perspective_flip_quad(rect: Placed, flip_angle: f32) -> ([[f32; 2]; 4], bool) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let hx = rect.w * 0.5;
    let hy = rect.h * 0.5;
    let c = flip_angle.cos();
    let s = flip_angle.sin();
    let showing_back = c < 0.0;
    // Clamp cosine away from exact 0 so the disc keeps a crisp thin sliver at 90 deg.
    let c_eff = if showing_back {
        c.min(-0.018)
    } else {
        c.max(0.018)
    };
    let depth = 760.0f32;

    let project = |lx: f32, ly: f32| -> [f32; 2] {
        let (rx, rz) = if showing_back {
            (lx * (-c_eff), lx * s)
        } else {
            (lx * c_eff, -lx * s)
        };
        let k = depth / (depth - rz);
        [cx + rx * k, cy + ly * k]
    };

    (
        [
            project(-hx, -hy), // top-left
            project(hx, -hy),  // top-right
            project(hx, hy),   // bottom-right
            project(-hx, hy),  // bottom-left
        ],
        showing_back,
    )
}

/// Oriented quad corners `[tl, tr, br, bl]` for a beam strip from `from` to `to`.
pub fn oriented_beam_quad(from: [f32; 2], to: [f32; 2], half_width: f32) -> [[f32; 2]; 4] {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let len = dx.hypot(dy).max(1e-4);
    let nx = -dy / len * half_width;
    let ny = dx / len * half_width;
    [
        [from[0] - nx, from[1] - ny],
        [to[0] - nx, to[1] - ny],
        [to[0] + nx, to[1] + ny],
        [from[0] + nx, from[1] + ny],
    ]
}

/// Horizontal offset of the PSX optical pickup lens from the slot bar center
/// (matches `tools/psx-mould/make.py` `BAR_LENS_X = 340.0`).
pub const TRAY_LENS_OFFSET_X: f32 = -20.0;
/// Vertical canvas position of the mostly-obscured PSX optical pickup lens
/// just off the bottom edge of the 480-high canvas (`422 + 60.0 = 482.0`).
pub const TRAY_LENS_Y: f32 = 482.0;

/// Screen coordinates of the PSX optical pickup laser lens inside the open
/// top-down CD bay, kept locked to the centered slot band on any canvas width.
pub fn tray_laser_origin(canvas_w: f32) -> [f32; 2] {
    [canvas_w * 0.5 + TRAY_LENS_OFFSET_X, TRAY_LENS_Y]
}

/// Screen placement of the top-right Option 1 gunmetal optical emitter pod.
/// Returns `(pod_rect, lens_screen_xy)` when `presence > 0`.
pub fn emitter_placement(stage: Placed, presence: f32) -> (Placed, [f32; 2]) {
    let slide = (1.0 - presence.clamp(0.0, 1.0)) * 34.0;
    let scale = (stage.w / STAGE_DIAMETER).clamp(0.75, 1.25);
    let w = EMITTER_W as f32 * scale;
    let h = EMITTER_H as f32 * scale;
    let x = stage.x + stage.w - w * 0.48 + slide;
    let y = stage.y - h * 0.14 - slide * 0.65;
    let lens = [
        x + EMITTER_LENS_LOCAL[0] * scale,
        y + EMITTER_LENS_LOCAL[1] * scale,
    ];
    (Placed { x, y, w, h }, lens)
}

/// Convert a logical 312x312 disc-underside coordinate into screen canvas coordinates.
pub fn disc_point_to_screen(stage: Placed, pt: [f32; 2]) -> [f32; 2] {
    [
        stage.x + pt[0] * (stage.w / DISC_SIZE as f32),
        stage.y + pt[1] * (stage.h / DISC_SIZE as f32),
    ]
}

/// Touch hit test on the resting underside: returns `Some(0)` for outer track
/// (`SwanStation`), `Some(1)` for inner track (`PCSX ReARMed`), or `None` outside the disc.
pub fn hit_test_track(stage: Placed, x: f32, y: f32) -> Option<usize> {
    let cx = stage.x + stage.w * 0.5;
    let cy = stage.y + stage.h * 0.5;
    let r_logical = (x - cx).hypot(y - cy) * (DISC_SIZE as f32 / stage.w.max(1.0));
    if r_logical > R_OUTER + 10.0 {
        return None;
    }
    if r_logical >= TRACK_MID.r_mid {
        Some(0)
    } else {
        Some(1)
    }
}

// -------------------------------------------------- ballistic micro-sparks ---

#[derive(Copy, Clone, Debug)]
pub struct BallisticSpark {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub max_life: f32,
    pub size: f32,
}

#[derive(Clone, Debug)]
pub struct SparkPool {
    pub sparks: Vec<BallisticSpark>,
    rng: u32,
    spawn_accum: f32,
}

impl Default for SparkPool {
    fn default() -> Self {
        Self {
            sparks: Vec::new(),
            rng: 0x51a7_c0de,
            spawn_accum: 0.0,
        }
    }
}

impl SparkPool {
    fn next_f32(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.rng >> 8) as f32) / ((1u32 << 24) as f32)
    }

    pub fn clear(&mut self) {
        self.sparks.clear();
        self.spawn_accum = 0.0;
    }

    /// Advance sparks by `dt` seconds and optionally emit fresh sparks at `emitter_xy`.
    pub fn tick(&mut self, dt: f32, emitter_xy: Option<[f32; 2]>) {
        let dt = dt.clamp(0.0, 0.05);
        if let Some([sx, sy]) = emitter_xy {
            self.spawn_accum += dt * 110.0;
            while self.spawn_accum >= 1.0 {
                self.spawn_accum -= 1.0;
                let ang = -PI * 0.18 + (self.next_f32() - 0.5) * 2.4;
                let spd = 48.0 + self.next_f32() * 125.0;
                let life = 0.16 + self.next_f32() * 0.24;
                let ox = (self.next_f32() - 0.5) * 3.0;
                let oy = (self.next_f32() - 0.5) * 3.0;
                let size = 1.8 + self.next_f32() * 2.2;
                self.sparks.push(BallisticSpark {
                    x: sx + ox,
                    y: sy + oy,
                    vx: ang.cos() * spd,
                    vy: ang.sin() * spd - 14.0,
                    life,
                    max_life: 0.40,
                    size,
                });
            }
            if self.sparks.len() > 80 {
                let drop = self.sparks.len() - 80;
                self.sparks.drain(..drop);
            }
        }
        let drag = 0.94_f32.powf(dt * 60.0);
        self.sparks.retain_mut(|sp| {
            sp.life -= dt;
            if sp.life <= 0.0 {
                return false;
            }
            sp.x += sp.vx * dt;
            sp.y += sp.vy * dt;
            sp.vx *= drag;
            sp.vy = sp.vy * drag + 42.0 * dt;
            true
        });
    }
}

// ------------------------------------------------------------ state machine ---

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    FlipToBack,
    BackIdle,
    Preview,
    BurnSpinUp,
    Burning,
    BurnCooldown,
    FlipToFront,
    Done,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    /// Selected core is already active: flipped back without re-burning.
    KeepActive,
    /// Selected core differs: caller should validate + save `Core`, then call `begin_burn()`.
    SaveAndBurn(Core),
    /// Ignored (already burning or closing).
    Ignored,
}

#[derive(Clone, Debug)]
pub struct DiscPicker {
    pub active_core: usize,
    pub target_core: usize,
    pub only_core: Option<usize>,
    pub phase: Phase,
    pub phase_ms: f32,
    pub elapsed_ms: f32,
    pub flip_angle: f32,
    flip_start: f32,
    flip_end: f32,
    pub spin_angle: f32,
    pub spin_vel: f32,
    pub spinup_progress: f32,
    pub burn_progress: f32,
    pub cooldown_progress: f32,
    queued_burn: bool,
}

impl DiscPicker {
    pub fn open(active: Core, only: Option<Core>) -> Self {
        let idx = core_index(active);
        Self {
            active_core: idx,
            target_core: idx,
            only_core: only.map(core_index),
            phase: Phase::FlipToBack,
            phase_ms: 0.0,
            elapsed_ms: 0.0,
            flip_angle: 0.0,
            flip_start: 0.0,
            flip_end: PI,
            spin_angle: 0.0,
            spin_vel: 0.0,
            spinup_progress: 0.0,
            burn_progress: 0.0,
            cooldown_progress: 0.0,
            queued_burn: false,
        }
    }

    pub fn target(&self) -> Core {
        core_of(self.target_core)
    }

    pub fn active(&self) -> Core {
        core_of(self.active_core)
    }

    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    pub fn is_closing(&self) -> bool {
        matches!(self.phase, Phase::FlipToFront | Phase::Done)
    }

    pub fn is_burning_sequence(&self) -> bool {
        matches!(
            self.phase,
            Phase::BurnSpinUp | Phase::Burning | Phase::BurnCooldown
        )
    }

    pub fn fixed(&self) -> bool {
        self.only_core.is_some()
    }

    /// Openness in `0..=1` driving side-cart recession, disc lift, and button hints.
    pub fn openness(&self) -> f32 {
        match self.phase {
            Phase::FlipToBack => (self.phase_ms / FLIP_MS).clamp(0.0, 1.0),
            Phase::BackIdle
            | Phase::Preview
            | Phase::BurnSpinUp
            | Phase::Burning
            | Phase::BurnCooldown => 1.0,
            Phase::FlipToFront => (1.0 - self.phase_ms / FLIP_MS).clamp(0.0, 1.0),
            Phase::Done => 0.0,
        }
    }

    /// Top-right optical emitter visibility (`0.0` outside burn phases!).
    pub fn emitter_presence(&self) -> f32 {
        match self.phase {
            Phase::BurnSpinUp => ease_out_cubic(self.spinup_progress),
            Phase::Burning => 1.0,
            Phase::BurnCooldown => (1.0
                - ease_in_cubic(((self.cooldown_progress - 0.22) / 0.78).clamp(0.0, 1.0)))
            .max(0.0),
            _ => 0.0,
        }
    }

    /// Cyan laser beam & spark power (`0.0` outside burn phases!).
    pub fn laser_power(&self) -> f32 {
        match self.phase {
            Phase::BurnSpinUp => ((self.spinup_progress - 0.25) / 0.75).clamp(0.0, 1.0) * 0.75,
            Phase::Burning => 1.0,
            Phase::BurnCooldown => (1.0 - self.cooldown_progress * 3.2).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// Toggle between SwanStation (0) and PCSX ReARMed (1). Returns false if refused.
    pub fn toggle_core(&mut self) -> bool {
        self.select_core(1 - self.target_core)
    }

    /// Select a specific core index (`0` = SwanStation, `1` = PCSX ReARMed).
    pub fn select_core(&mut self, next: usize) -> bool {
        let next = next.min(1);
        if self.is_burning_sequence() || self.is_closing() {
            return false;
        }
        if let Some(only) = self.only_core {
            if next != only {
                return false;
            }
        }
        self.target_core = next;
        if matches!(self.phase, Phase::BackIdle | Phase::Preview) {
            self.phase = if self.target_core == self.active_core {
                Phase::BackIdle
            } else {
                Phase::Preview
            };
            self.phase_ms = 0.0;
        }
        true
    }

    /// Player pressed A: either close smoothly if already active, or ask Engine
    /// to validate & persist the newly chosen core before burning.
    pub fn confirm(&mut self) -> ConfirmAction {
        if self.is_burning_sequence() || self.is_closing() {
            return ConfirmAction::Ignored;
        }
        if self.target_core == self.active_core {
            self.begin_flip_to_front();
            ConfirmAction::KeepActive
        } else {
            ConfirmAction::SaveAndBurn(self.target())
        }
    }

    /// Called by Engine after persisting the newly chosen core.
    pub fn begin_burn(&mut self) {
        if self.is_burning_sequence() || self.is_closing() {
            return;
        }
        if self.phase == Phase::FlipToBack {
            self.queued_burn = true;
            return;
        }
        self.enter_spinup();
    }

    /// Player pressed B / SELECT: cancel without saving (or finish cleanly if already burning).
    pub fn cancel(&mut self) {
        if self.is_closing() {
            return;
        }
        self.queued_burn = false;
        if self.is_burning_sequence() {
            // Core was already saved when A confirmed; settle active_core and flip back cleanly.
            self.active_core = self.target_core;
            self.spin_vel = 0.0;
        } else {
            self.target_core = self.active_core;
        }
        self.begin_flip_to_front();
    }

    fn enter_spinup(&mut self) {
        self.phase = Phase::BurnSpinUp;
        self.phase_ms = 0.0;
        self.flip_angle = PI;
        self.spinup_progress = 0.0;
        self.burn_progress = 0.0;
        self.cooldown_progress = 0.0;
    }

    fn begin_flip_to_front(&mut self) {
        self.flip_start = self.flip_angle;
        self.flip_end = if self.flip_angle < FRAC_PI_2 {
            0.0
        } else {
            TAU
        };
        self.phase = Phase::FlipToFront;
        self.phase_ms = 0.0;
    }

    /// Advance the state machine by `dt_ms` milliseconds.
    pub fn tick(&mut self, dt_ms: f32) {
        let dt_ms = dt_ms.clamp(0.0, 50.0);
        let dt = dt_ms * 0.001;
        self.elapsed_ms += dt_ms;
        self.phase_ms += dt_ms;

        match self.phase {
            Phase::FlipToBack => {
                let t = (self.phase_ms / FLIP_MS).clamp(0.0, 1.0);
                self.flip_angle =
                    self.flip_start + (self.flip_end - self.flip_start) * ease_in_out_cubic(t);
                self.spin_vel *= 0.1_f32.powf(dt);
                if t >= 1.0 {
                    self.flip_angle = PI;
                    if self.queued_burn {
                        self.queued_burn = false;
                        self.enter_spinup();
                    } else {
                        self.phase = if self.target_core == self.active_core {
                            Phase::BackIdle
                        } else {
                            Phase::Preview
                        };
                        self.phase_ms = 0.0;
                    }
                }
            }
            Phase::BackIdle | Phase::Preview => {
                self.flip_angle = PI;
                self.spin_vel *= 0.06_f32.powf(dt);
            }
            Phase::BurnSpinUp => {
                let t = (self.phase_ms / SPINUP_MS).clamp(0.0, 1.0);
                self.spinup_progress = t;
                self.spin_vel = MAX_SPIN_VEL * ease_in_out_cubic(t);
                if t >= 1.0 {
                    self.phase = Phase::Burning;
                    self.phase_ms = 0.0;
                    self.burn_progress = 0.0;
                }
            }
            Phase::Burning => {
                let t = (self.phase_ms / BURN_MS).clamp(0.0, 1.0);
                self.burn_progress = t;
                self.spin_vel = MAX_SPIN_VEL;
                if t >= 1.0 {
                    self.burn_progress = 1.0;
                    self.active_core = self.target_core;
                    self.phase = Phase::BurnCooldown;
                    self.phase_ms = 0.0;
                    self.cooldown_progress = 0.0;
                }
            }
            Phase::BurnCooldown => {
                let t = (self.phase_ms / COOLDOWN_MS).clamp(0.0, 1.0);
                self.cooldown_progress = t;
                self.spin_vel = MAX_SPIN_VEL * (1.0 - ease_in_out_cubic(t));
                if t >= 1.0 {
                    self.spin_vel = 0.0;
                    self.begin_flip_to_front();
                }
            }
            Phase::FlipToFront => {
                let t = (self.phase_ms / FLIP_MS).clamp(0.0, 1.0);
                self.flip_angle =
                    self.flip_start + (self.flip_end - self.flip_start) * ease_in_out_cubic(t);
                self.spin_vel *= 0.05_f32.powf(dt);
                if t >= 1.0 {
                    self.flip_angle = 0.0;
                    self.phase = Phase::Done;
                    self.phase_ms = 0.0;
                }
            }
            Phase::Done => {}
        }

        self.spin_angle = (self.spin_angle + self.spin_vel * dt) % (PI * 200.0);
    }
}

// ------------------------------------------------------------------ tests ---

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_core_and_title_glyphs_have_valid_strokes() {
        for label in CORE_LABELS {
            let strokes = build_label_strokes(label, 16.0, 1.5, TRACK_OUTER.r_mid, false);
            assert!(!strokes.strokes.is_empty(), "{label} should have strokes");
            assert!(
                strokes.total_len > 100.0,
                "{label} total length too small: {}",
                strokes.total_len
            );
        }
        // Every uppercase letter, digit, and core lowercase letter produces strokes.
        let sample = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789wantioed:-.'&/!+,()?";
        for ch in sample.chars() {
            let g = glyph(ch);
            assert!(g.w > 0.2, "glyph {ch:?} width {}", g.w);
            assert!(!g.strokes.is_empty(), "glyph {ch:?} missing strokes");
        }
    }

    #[test]
    fn tracks_stay_strictly_inside_annular_print_bounds() {
        let checks: [(&str, LabelStrokes, TrackBand); 5] = [
            ("SwanStation", build_core_strokes(0), TRACK_OUTER),
            ("PCSX ReARMed", build_core_strokes(1), TRACK_INNER),
            (
                "RIDGE CIRCUIT",
                build_title_strokes("Ridge Circuit"),
                TRACK_MID,
            ),
            (
                "CASTLEVANIA: SOTN",
                build_title_strokes("Castlevania: Symphony of the Night"),
                TRACK_MID,
            ),
            (
                "FINAL FANTASY VII",
                build_title_strokes("Final Fantasy VII"),
                TRACK_MID,
            ),
        ];
        for (name, strokes, band) in checks {
            assert!(!strokes.strokes.is_empty(), "{name}");
            for s in &strokes.strokes {
                for &[x, y] in &s.pts {
                    let r = (x - CX).hypot(y - CY);
                    assert!(
                        r >= band.r_min && r <= band.r_max,
                        "{name}: point ({x:.2},{y:.2}) at r={r:.2} outside band {}..{}",
                        band.r_min,
                        band.r_max
                    );
                    assert!(
                        r >= R_PRINT_IN + 2.0 && r <= R_PRINT_OUT - 2.0,
                        "{name}: point at r={r:.2} too close to print edge {R_PRINT_IN}..{R_PRINT_OUT}"
                    );
                }
            }
        }
        // Divider rings are strictly inside R_PRINT_IN..R_PRINT_OUT.
        for r in DIVIDER_RADII {
            assert!(r > R_PRINT_IN && r < R_PRINT_OUT);
        }
    }

    #[test]
    fn bottom_title_is_exact_180_degree_rotation_of_upper_arc() {
        let total_w = 140.0;
        let r_mid = TRACK_MID.r_mid;
        let h = 14.0;
        for &(u, v) in &[(0.0, 0.0), (70.0, 0.5), (140.0, 1.0), (35.0, 0.2)] {
            let top = upper_arc_point(u, v, total_w, r_mid, h);
            let bot = inverted_bottom_arc_point(u, v, total_w, r_mid, h);
            let dx_top = top[0] - CX;
            let dy_top = top[1] - CY;
            let dx_bot = bot[0] - CX;
            let dy_bot = bot[1] - CY;
            assert!(
                (dx_top + dx_bot).abs() < 1e-4,
                "x not 180 deg inverted: {top:?} vs {bot:?}"
            );
            assert!(
                (dy_top + dy_bot).abs() < 1e-4,
                "y not 180 deg inverted: {top:?} vs {bot:?}"
            );
        }
        // Bottom title points live strictly in the lower half (y > CY).
        let title = build_title_strokes("Metal Gear Solid");
        for s in &title.strokes {
            for &[_x, y] in &s.pts {
                assert!(y > CY + 20.0, "title point y={y:.2} not in bottom half");
            }
        }
        // Very long titles fit cleanly within ~115 deg without overflowing to the upper half.
        let long =
            build_title_strokes("Castlevania: Symphony of the Night - Greatest Hits Edition");
        let angular_span = long.total_w / TRACK_MID.r_mid;
        assert!(
            angular_span <= 116.0_f32.to_radians(),
            "angular span too wide: {:.1} deg",
            angular_span.to_degrees()
        );
    }

    #[test]
    fn incremental_burn_patches_match_full_render_pixel_for_pixel() {
        let size = 312u32;
        let steps = 12usize;
        let reveal = BurnReveal::build(1, size, steps);
        assert_eq!(reveal.patches.len(), steps);
        assert_eq!(reveal.tips.len(), steps);

        let mut acc = vec![0u8; (size * size * 4) as usize];
        let mut non_empty = 0usize;
        for (i, patch) in reveal.patches.iter().enumerate() {
            if patch.w > 0 && patch.h > 0 {
                non_empty += 1;
                // Patch is much smaller than full texture (incremental upload savings).
                assert!(
                    patch.w * patch.h < size * size / 2,
                    "step {i} patch too large: {}x{}",
                    patch.w,
                    patch.h
                );
            }
            BurnReveal::apply_patch(&mut acc, size, patch);
            let expected = render_burn_frame(1, (i + 1) as f32 / steps as f32, size);
            assert_eq!(
                acc, expected,
                "incremental patch accumulation mismatch at step {i}"
            );
        }
        assert!(
            non_empty >= steps - 1,
            "expected almost every burn step to have non-empty patch"
        );
        // Final frame matches glowing cyan settled state cleanly.
        let settled = render_core_track_glowing(1, size);
        assert_eq!(
            acc, settled.rgba,
            "final burn frame should settle seamlessly into glowing cyan state"
        );
    }

    #[test]
    fn laser_and_emitter_stay_hidden_until_confirm_and_run_at_2x_speed() {
        let mut p = DiscPicker::open(Core::SwanStation, None);
        assert_eq!(p.phase, Phase::FlipToBack);
        assert_eq!(p.emitter_presence(), 0.0);
        assert_eq!(p.laser_power(), 0.0);

        // Flip to back completes at 360ms (2x faster than 720ms).
        for _ in 0..10 {
            p.tick(36.0);
            assert_eq!(p.emitter_presence(), 0.0);
            assert_eq!(p.laser_power(), 0.0);
        }
        assert_eq!(p.phase, Phase::BackIdle);
        assert!((p.flip_angle - PI).abs() < 1e-4);

        // Switching to PCSX ReARMed enters Preview with ZERO laser/emitter.
        assert!(p.toggle_core());
        assert_eq!(p.target(), Core::PcsxRearmed);
        assert_eq!(p.phase, Phase::Preview);
        for _ in 0..10 {
            p.tick(20.0);
            assert_eq!(
                p.emitter_presence(),
                0.0,
                "emitter must stay hidden in preview"
            );
            assert_eq!(p.laser_power(), 0.0, "laser must stay hidden in preview");
        }

        // Confirm asks caller to save PCSX ReARMed and then burn.
        assert_eq!(p.confirm(), ConfirmAction::SaveAndBurn(Core::PcsxRearmed));
        p.begin_burn();
        assert_eq!(p.phase, Phase::BurnSpinUp);

        // Spin-up takes 190ms.
        for _ in 0..4 {
            p.tick(47.5);
        }
        assert_eq!(p.phase, Phase::Burning);
        assert_eq!(p.emitter_presence(), 1.0);
        assert_eq!(p.laser_power(), 1.0);

        // Burning takes 775ms.
        for _ in 0..31 {
            p.tick(25.0);
        }
        assert_eq!(p.phase, Phase::BurnCooldown);
        assert_eq!(p.active(), Core::PcsxRearmed);

        // Cooldown takes 375ms.
        for _ in 0..15 {
            p.tick(25.0);
        }
        assert_eq!(p.phase, Phase::FlipToFront);
        assert_eq!(p.emitter_presence(), 0.0);
        assert_eq!(p.laser_power(), 0.0);

        // Flip back to front takes 360ms.
        for _ in 0..10 {
            p.tick(36.0);
        }
        assert_eq!(p.phase, Phase::Done);
    }

    #[test]
    fn confirming_already_active_core_flips_back_without_burning() {
        let mut p = DiscPicker::open(Core::SwanStation, None);
        for _ in 0..10 {
            p.tick(36.0);
        }
        assert_eq!(p.phase, Phase::BackIdle);
        assert_eq!(p.confirm(), ConfirmAction::KeepActive);
        assert_eq!(p.phase, Phase::FlipToFront);
        assert_eq!(p.emitter_presence(), 0.0);
        assert_eq!(p.laser_power(), 0.0);
    }

    #[test]
    fn perspective_flip_quad_switches_side_cleanly_and_stays_upright() {
        let stage = disc_stage_rect(720.0);
        let (front, back0) = perspective_flip_quad(stage, 0.0);
        assert!(!back0);
        assert!((front[0][0] - stage.x).abs() < 1e-3);
        assert!((front[1][0] - (stage.x + stage.w)).abs() < 1e-3);

        let (back, back_pi) = perspective_flip_quad(stage, PI);
        assert!(back_pi);
        assert!(
            (back[0][0] - stage.x).abs() < 1e-3,
            "back face must be upright, not mirrored"
        );
        assert!((back[1][0] - (stage.x + stage.w)).abs() < 1e-3);
    }

    #[test]
    fn selected_and_unselected_tracks_have_clear_glowing_vs_matte_contrast() {
        let base = render_underside_base("RIDGE CIRCUIT", 312);
        let glow0 = render_core_track_glowing(0, 312);
        let glow1 = render_core_track_glowing(1, 312);
        // Glowing layer for SwanStation (outer) has bright cyan pixels only in outer band,
        // and zero pixels in inner band (confirming clean separation & zero highlight rails).
        let (mut outer_lit, mut inner_lit_in_0) = (0usize, 0usize);
        for y in 0..312u32 {
            for x in 0..312u32 {
                let a = glow0.rgba[((y * 312 + x) * 4 + 3) as usize];
                if a > 128 {
                    let r = (x as f32 + 0.5 - CX).hypot(y as f32 + 0.5 - CY);
                    if r >= TRACK_OUTER.r_min - 4.0 && r <= TRACK_OUTER.r_max + 4.0 {
                        outer_lit += 1;
                    }
                    if r >= TRACK_INNER.r_min && r <= TRACK_INNER.r_max {
                        inner_lit_in_0 += 1;
                    }
                }
            }
        }
        assert!(
            outer_lit > 200,
            "SwanStation glowing track should have bright cyan pixels"
        );
        assert_eq!(
            inner_lit_in_0, 0,
            "SwanStation glowing layer must not bleed into inner track"
        );
        assert!(
            glow1
                .rgba
                .iter()
                .skip(3)
                .step_by(4)
                .filter(|&&a| a > 128)
                .count()
                > 150
        );
        assert_eq!(base.rgba.len(), 312 * 312 * 4);
    }

    fn blit_scaled(
        dst: &mut [u8],
        dw: u32,
        dh: u32,
        src: &[u8],
        sw: u32,
        sh: u32,
        rect: Placed,
        alpha: f32,
    ) {
        let x0 = rect.x.floor().max(0.0) as u32;
        let y0 = rect.y.floor().max(0.0) as u32;
        let x1 = (rect.x + rect.w).ceil().min(dw as f32) as u32;
        let y1 = (rect.y + rect.h).ceil().min(dh as f32) as u32;
        for y in y0..y1 {
            let v = ((y as f32 + 0.5 - rect.y) / rect.h).clamp(0.0, 0.9999);
            let sy = (v * sh as f32) as u32;
            for x in x0..x1 {
                let u = ((x as f32 + 0.5 - rect.x) / rect.w).clamp(0.0, 0.9999);
                let sx = (u * sw as f32) as u32;
                let si = ((sy * sw + sx) * 4) as usize;
                let sa = (src[si + 3] as f32 / 255.0) * alpha;
                if sa > 0.001 {
                    let di = ((y * dw + x) * 4) as usize;
                    blend_over(
                        &mut dst[di..di + 4],
                        src[si] as f32,
                        src[si + 1] as f32,
                        src[si + 2] as f32,
                        sa,
                    );
                }
            }
        }
    }

    fn blit_beam(
        dst: &mut [u8],
        dw: u32,
        dh: u32,
        src: &[u8],
        sw: u32,
        sh: u32,
        from: [f32; 2],
        to: [f32; 2],
        half_w: f32,
        alpha: f32,
    ) {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let len = dx.hypot(dy).max(1e-4);
        let ux = dx / len;
        let uy = dy / len;
        let nx = -uy;
        let ny = ux;
        let min_x = (from[0].min(to[0]) - half_w - 2.0).floor().max(0.0) as u32;
        let max_x = (from[0].max(to[0]) + half_w + 2.0).ceil().min(dw as f32) as u32;
        let min_y = (from[1].min(to[1]) - half_w - 2.0).floor().max(0.0) as u32;
        let max_y = (from[1].max(to[1]) + half_w + 2.0).ceil().min(dh as f32) as u32;
        for y in min_y..max_y {
            for x in min_x..max_x {
                let px_x = x as f32 + 0.5 - from[0];
                let px_y = y as f32 + 0.5 - from[1];
                let along = px_x * ux + px_y * uy;
                let perp = px_x * nx + px_y * ny;
                if along < 0.0 || along > len || perp.abs() > half_w {
                    continue;
                }
                let u = (along / len).clamp(0.0, 0.9999);
                let v = ((perp / half_w) * 0.5 + 0.5).clamp(0.0, 0.9999);
                let sx = (u * sw as f32) as u32;
                let sy = (v * sh as f32) as u32;
                let si = ((sy * sw + sx) * 4) as usize;
                let sa = (src[si + 3] as f32 / 255.0) * alpha;
                if sa > 0.001 {
                    let di = ((y * dw + x) * 4) as usize;
                    blend_over(
                        &mut dst[di..di + 4],
                        src[si] as f32,
                        src[si + 1] as f32,
                        src[si + 2] as f32,
                        sa,
                    );
                }
            }
        }
    }

    fn write_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) {
        let file = std::fs::File::create(path).expect("create preview png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }

    fn dark_stage(w: u32, h: u32) -> Vec<u8> {
        let mut out = vec![0u8; (w * h * 4) as usize];
        let cx = w as f32 * 0.5;
        let cy = h as f32 * 0.48;
        let max_r = (w as f32 * 0.65).max(1.0);
        for y in 0..h {
            for x in 0..w {
                let t = ((x as f32 - cx).hypot(y as f32 - cy) / max_r).clamp(0.0, 1.0);
                let r = (24.0 - 15.0 * t).round() as u8;
                let g = (31.0 - 19.0 * t).round() as u8;
                let b = (43.0 - 25.0 * t).round() as u8;
                let i = ((y * w + x) * 4) as usize;
                out[i] = r;
                out[i + 1] = g;
                out[i + 2] = b;
                out[i + 3] = 255;
            }
        }
        out
    }

    #[test]
    fn renders_visual_verification_frames_when_requested() {
        let Ok(dir) = std::env::var("SLOT_DISC_BURN_PREVIEW_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let tex_size = 416u32; // Exact KONKR 4/3x texel size.
        let (sw, sh) = (480u32, 480u32);
        let stage = Placed {
            x: 60.0,
            y: 60.0,
            w: 360.0,
            h: 360.0,
        };

        let base = render_underside_base("FINAL FANTASY VII", tex_size);
        let glow0 = render_core_track_glowing(0, tex_size);
        let glow1 = render_core_track_glowing(1, tex_size);
        let sheen = spin_sheen_face(tex_size);
        let pod = crate::density::with_scale(4.0 / 3.0, emitter_pod_face);
        let (pod_tw, pod_th) = crate::density::Face::texels(&pod);
        let radial = radial_glow_face(64);
        let beam = beam_strip_face(64, 32);
        let star = diffraction_star_face(64);

        // 1. Idle with SwanStation active & upside-down title (laser hidden, no rails/brackets).
        let mut s1 = dark_stage(sw, sh);
        blit_scaled(&mut s1, sw, sh, &base.rgba, tex_size, tex_size, stage, 1.0);
        blit_scaled(
            &mut s1,
            sw,
            sh,
            &sheen.rgba,
            tex_size,
            tex_size,
            stage,
            0.25,
        );
        blit_scaled(&mut s1, sw, sh, &glow0.rgba, tex_size, tex_size, stage, 1.0);
        write_png(&dir.join("psx_disc_idle_swanstation.png"), sw, sh, &s1);

        // 2. Preview on PCSX ReARMed: glowing/matte cleanly inverted, laser hidden, no rails/brackets.
        let mut s2 = dark_stage(sw, sh);
        blit_scaled(&mut s2, sw, sh, &base.rgba, tex_size, tex_size, stage, 1.0);
        blit_scaled(
            &mut s2,
            sw,
            sh,
            &sheen.rgba,
            tex_size,
            tex_size,
            stage,
            0.25,
        );
        blit_scaled(&mut s2, sw, sh, &glow1.rgba, tex_size, tex_size, stage, 1.0);
        write_png(&dir.join("psx_disc_preview_pcsx.png"), sw, sh, &s2);

        // 3. Mid-burn of PCSX ReARMed via incremental BurnReveal patches + cyan laser + sparks.
        let reveal = BurnReveal::build(1, tex_size, BURN_STEPS);
        let target_step = reveal.step_for(0.58);
        let mut burn_buf = vec![0u8; (tex_size * tex_size * 4) as usize];
        for patch in &reveal.patches[..=target_step] {
            BurnReveal::apply_patch(&mut burn_buf, tex_size, patch);
        }
        let tip_logical = reveal.tips[target_step];
        let tip_xy = disc_point_to_screen(stage, tip_logical);
        let (pod_rect, lens_xy) = emitter_placement(stage, 1.0);

        let mut sparks = SparkPool::default();
        for _ in 0..14 {
            sparks.tick(0.016, Some(tip_xy));
        }

        let mut s3 = dark_stage(sw, sh);
        blit_scaled(&mut s3, sw, sh, &base.rgba, tex_size, tex_size, stage, 1.0);
        blit_scaled(
            &mut s3,
            sw,
            sh,
            &sheen.rgba,
            tex_size,
            tex_size,
            stage,
            0.65,
        );
        blit_scaled(&mut s3, sw, sh, &burn_buf, tex_size, tex_size, stage, 1.0);
        // Cyan surface bounce light.
        blit_scaled(
            &mut s3,
            sw,
            sh,
            &radial.rgba,
            64,
            64,
            Placed {
                x: tip_xy[0] - 36.0,
                y: tip_xy[1] - 36.0,
                w: 72.0,
                h: 72.0,
            },
            0.46,
        );
        // 3-layer cyan laser beam.
        blit_beam(
            &mut s3, sw, sh, &beam.rgba, 64, 32, lens_xy, tip_xy, 8.5, 0.96,
        );
        // Plasma spark flare + 4-point diffraction star.
        blit_scaled(
            &mut s3,
            sw,
            sh,
            &radial.rgba,
            64,
            64,
            Placed {
                x: tip_xy[0] - 22.0,
                y: tip_xy[1] - 22.0,
                w: 44.0,
                h: 44.0,
            },
            0.96,
        );
        blit_scaled(
            &mut s3,
            sw,
            sh,
            &star.rgba,
            64,
            64,
            Placed {
                x: tip_xy[0] - 26.0,
                y: tip_xy[1] - 26.0,
                w: 52.0,
                h: 52.0,
            },
            0.96,
        );
        // Gunmetal emitter pod + glowing lens.
        blit_scaled(&mut s3, sw, sh, &pod.rgba, pod_tw, pod_th, pod_rect, 1.0);
        blit_scaled(
            &mut s3,
            sw,
            sh,
            &radial.rgba,
            64,
            64,
            Placed {
                x: lens_xy[0] - 10.0,
                y: lens_xy[1] - 10.0,
                w: 20.0,
                h: 20.0,
            },
            1.0,
        );
        // Ballistic micro-sparks.
        for sp in &sparks.sparks {
            let t = (sp.life / sp.max_life).clamp(0.0, 1.0);
            let r = sp.size * (0.4 + 0.6 * t);
            blit_scaled(
                &mut s3,
                sw,
                sh,
                &radial.rgba,
                64,
                64,
                Placed {
                    x: sp.x - r,
                    y: sp.y - r,
                    w: r * 2.0,
                    h: r * 2.0,
                },
                (t * 1.15).min(1.0),
            );
        }
        write_png(&dir.join("psx_disc_mid_burn_pcsx.png"), sw, sh, &s3);
    }

    #[test]
    fn tray_laser_origin_tracks_open_bay_slightly_left_of_center() {
        let p32 = tray_laser_origin(720.0);
        assert_eq!(p32, [340.0, 482.0]);
        let wide = tray_laser_origin(854.0);
        assert_eq!(wide, [407.0, 482.0]);
        assert!(p32[0] < 360.0);
        assert!(p32[1] >= 480.0);
    }
}
