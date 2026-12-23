use fontdue::{Font, FontSettings, Metrics};
use std::sync::OnceLock;

static NOTO_SANS: OnceLock<Result<Font, &'static str>> = OnceLock::new();

pub(crate) fn noto_sans() -> Result<&'static Font, &'static str> {
    NOTO_SANS
        .get_or_init(|| {
            Font::from_bytes(
                include_bytes!("../../assets/noto-sans/NotoSans-Regular.ttf").as_slice(),
                FontSettings {
                    load_substitutions: false,
                    ..FontSettings::default()
                },
            )
        })
        .as_ref()
        .map_err(|error| *error)
}

#[derive(Clone, Copy)]
pub(crate) enum Typeface<'a> {
    Bitmap,
    Outline(&'a Font),
}

impl Typeface<'_> {
    pub(crate) fn advance(self, ch: char, scale: u8) -> u32 {
        match self {
            Self::Bitmap => super::ADVANCE * u32::from(scale),
            Self::Outline(font) => font
                .metrics(covered_character(font, ch), pixels(scale))
                .advance_width
                .ceil()
                .max(1.0) as u32,
        }
    }

    pub(crate) fn line_height(self, scale: u8) -> u32 {
        match self {
            Self::Bitmap => super::LINE_HEIGHT * u32::from(scale),
            Self::Outline(font) => font
                .horizontal_line_metrics(pixels(scale))
                .map_or_else(|| pixels(scale), |metrics| metrics.new_line_size)
                .ceil()
                .max(1.0) as u32,
        }
    }
}

// The laboratory's bitmap scale levels map to four fixed outline sizes.
fn pixels(scale: u8) -> f32 {
    f32::from(scale) * 14.0
}

fn covered_character(font: &Font, ch: char) -> char {
    if font.lookup_glyph_index(ch) == 0 {
        '\u{fffd}'
    } else {
        ch
    }
}

pub(crate) fn rasterize(font: &Font, ch: char, scale: u8) -> (Metrics, Vec<u8>, i32) {
    let px = pixels(scale);
    let (metrics, mask) = font.rasterize(covered_character(font, ch), px);
    (metrics, mask, mask_top(font, px, metrics))
}

pub(crate) fn vertical_bounds(font: &Font, ch: char, scale: u8) -> (i32, i32) {
    let px = pixels(scale);
    let metrics = font.metrics(covered_character(font, ch), px);
    let top = mask_top(font, px, metrics);
    (top, top + metrics.height as i32)
}

fn mask_top(font: &Font, px: f32, metrics: Metrics) -> i32 {
    let ascent = font
        .horizontal_line_metrics(px)
        .map_or(px, |metrics| metrics.ascent);
    ascent.ceil() as i32 - metrics.ymin - metrics.height as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_font_distinguishes_accented_latin_glyphs() {
        let font = noto_sans().unwrap();
        for (plain, accented) in [('a', 'ã'), ('e', 'é'), ('c', 'ç')] {
            assert_ne!(font.lookup_glyph_index(accented), 0);
            assert_ne!(
                font.lookup_glyph_index(plain),
                font.lookup_glyph_index(accented)
            );
            assert_ne!(rasterize(font, plain, 1).1, rasterize(font, accented, 1).1);
        }
    }
}
