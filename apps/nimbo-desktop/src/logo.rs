//! The Nimbo mark: a white N on a dark rounded square, the same drawing as `icon/nimbo.svg`.
//!
//! Drawn in code so the new tab page stays sharp at any display scale without an image decoder.

/// Background of the mark, `#15171c`.
pub const BACKGROUND: [u8; 3] = [0x15, 0x17, 0x1c];

/// Corner radius and N outline in the 64-unit grid of `icon/nimbo.svg`.
const RADIUS: f32 = 15.0;
const N: [(f32, f32); 10] = [
    (18.0, 47.0),
    (18.0, 17.0),
    (26.0, 17.0),
    (38.0, 35.5),
    (38.0, 17.0),
    (46.0, 17.0),
    (46.0, 47.0),
    (38.0, 47.0),
    (26.0, 28.5),
    (26.0, 47.0),
];

/// Samples per pixel along each axis; 4 gives 16 coverage levels, enough for smooth edges.
const SAMPLES: usize = 4;

/// Largest side drawn, so a bad scale factor cannot ask for a huge buffer.
pub const MAX_SIDE: usize = 1024;

/// Premultiplied RGBA pixels of the mark, `side` by `side`, row by row.
/// `side` is clamped to `1..=MAX_SIDE`.
pub fn rgba(side: usize) -> (usize, Vec<u8>) {
    let side = clamp_side(side);
    let scale = 64.0 / side as f32;
    let step = 1.0 / SAMPLES as f32;
    let total = (SAMPLES * SAMPLES) as f32;
    let mut pixels = Vec::with_capacity(side * side * 4);
    for row in 0..side {
        for column in 0..side {
            let (mut inside, mut letter) = (0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (column as f32 + (sx as f32 + 0.5) * step) * scale;
                    let y = (row as f32 + (sy as f32 + 0.5) * step) * scale;
                    if in_rounded_square(x, y) {
                        inside += 1;
                        if in_polygon(x, y, &N) {
                            letter += 1;
                        }
                    }
                }
            }
            let alpha = inside as f32 / total;
            let white = letter as f32 / total;
            let dark = alpha - white;
            for channel in BACKGROUND {
                pixels.push((channel as f32 * dark + 255.0 * white).round() as u8);
            }
            pixels.push((255.0 * alpha).round() as u8);
        }
    }
    (side, pixels)
}

/// The side `rgba` actually draws for a requested one.
pub fn clamp_side(side: usize) -> usize {
    side.clamp(1, MAX_SIDE)
}

fn in_rounded_square(x: f32, y: f32) -> bool {
    if !(0.0..=64.0).contains(&x) || !(0.0..=64.0).contains(&y) {
        return false;
    }
    let cx = x.clamp(RADIUS, 64.0 - RADIUS);
    let cy = y.clamp(RADIUS, 64.0 - RADIUS);
    (x - cx).powi(2) + (y - cy).powi(2) <= RADIUS * RADIUS
}

/// Even-odd rule, which is also how a single SVG path without holes fills.
fn in_polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut previous = points[points.len() - 1];
    for &current in points {
        let ((x1, y1), (x2, y2)) = (previous, current);
        if (y1 > y) != (y2 > y) && x < x1 + (y - y1) * (x2 - x1) / (y2 - y1) {
            inside = !inside;
        }
        previous = current;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(side: usize, pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        let at = (y * side + x) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
    }

    #[test]
    fn draws_white_n_on_dark_square_with_transparent_corners() {
        let (side, pixels) = rgba(64);
        assert_eq!(pixels.len(), 64 * 64 * 4);
        // Rounded corner stays transparent.
        assert_eq!(pixel(side, &pixels, 0, 0)[3], 0);
        // Background between the two strokes of the N, above the diagonal.
        assert_eq!(pixel(side, &pixels, 33, 20), [0x15, 0x17, 0x1c, 255]);
        // Left and right strokes and the middle of the diagonal.
        assert_eq!(pixel(side, &pixels, 21, 40), [255, 255, 255, 255]);
        assert_eq!(pixel(side, &pixels, 42, 22), [255, 255, 255, 255]);
        assert_eq!(pixel(side, &pixels, 31, 30), [255, 255, 255, 255]);
        // Below the diagonal, between the strokes, is background again.
        assert_eq!(pixel(side, &pixels, 29, 42), [0x15, 0x17, 0x1c, 255]);
    }

    #[test]
    fn edges_are_antialiased_and_premultiplied() {
        let (side, pixels) = rgba(48);
        let mut partial = 0;
        for chunk in pixels.chunks_exact(4) {
            let alpha = chunk[3];
            assert!(chunk[..3].iter().all(|&c| c <= alpha), "premultiplied color never exceeds alpha");
            if alpha > 0 && alpha < 255 {
                partial += 1;
            }
        }
        assert!(partial > side, "rounded corners need intermediate coverage");
    }

    #[test]
    fn side_is_clamped() {
        assert_eq!(rgba(0).0, 1);
        assert_eq!(clamp_side(usize::MAX), MAX_SIDE);
    }
}
