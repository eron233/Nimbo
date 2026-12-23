use crate::raster::Color;
use base64::{engine::general_purpose::STANDARD, Engine};
use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
use std::io::Cursor;

const MAX_ENCODED_BYTES: usize = 32 * 1024;
const MAX_SIDE: u32 = 256;
const MAX_ATTEMPTS: usize = 16;
const MAX_DOCUMENT_PIXELS: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Color>,
}

pub(super) struct ImageBudget {
    attempts: usize,
    remaining_pixels: usize,
}

impl Default for ImageBudget {
    fn default() -> Self {
        Self {
            attempts: 0,
            remaining_pixels: MAX_DOCUMENT_PIXELS,
        }
    }
}

impl ImageBudget {
    /// The laboratory resolves only inline PNG. Unavailable images can use alt text.
    pub(super) fn decode(&mut self, source: &str) -> Option<EmbeddedImage> {
        let payload = source.strip_prefix("data:image/png;base64,")?;
        if payload.len() > MAX_ENCODED_BYTES || self.attempts >= MAX_ATTEMPTS {
            return None;
        }
        self.attempts += 1;
        let png = STANDARD.decode(payload).ok()?;
        let mut decoder = Decoder::new_with_limits(Cursor::new(png), Limits { bytes: 256 * 1024 });
        decoder.set_transformations(Transformations::normalize_to_color8());
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        let mut reader = decoder.read_info().ok()?;
        let (width, height) = reader.info().size();
        let pixel_count = (width as usize).checked_mul(height as usize)?;
        if width == 0
            || height == 0
            || width > MAX_SIDE
            || height > MAX_SIDE
            || pixel_count > self.remaining_pixels
            || reader.info().animation_control.is_some()
        {
            return None;
        }
        let buffer_size = reader.output_buffer_size()?;
        if buffer_size > pixel_count.checked_mul(4)? {
            return None;
        }
        let mut bytes = vec![0; buffer_size];
        let frame = reader.next_frame(&mut bytes).ok()?;
        if (frame.width, frame.height) != (width, height) || frame.bit_depth != BitDepth::Eight {
            return None;
        }
        reader.finish().ok()?;
        let channels = frame.color_type.samples();
        let bytes = bytes.get(..frame.buffer_size())?;
        if bytes.len() != pixel_count.checked_mul(channels)? {
            return None;
        }
        let pixels = match frame.color_type {
            ColorType::Rgba => bytes
                .chunks_exact(4)
                .map(|p| Color::rgba(p[0], p[1], p[2], p[3]))
                .collect(),
            ColorType::Rgb => bytes
                .chunks_exact(3)
                .map(|p| Color::rgb(p[0], p[1], p[2]))
                .collect(),
            ColorType::GrayscaleAlpha => bytes
                .chunks_exact(2)
                .map(|p| Color::rgba(p[0], p[0], p[0], p[1]))
                .collect(),
            ColorType::Grayscale => bytes.iter().map(|&p| Color::rgb(p, p, p)).collect(),
            ColorType::Indexed => return None,
        };
        self.remaining_pixels -= pixel_count;
        Some(EmbeddedImage {
            width,
            height,
            pixels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn png(width: u32, height: u32, animated: bool) -> String {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(ColorType::Rgba);
            if animated {
                encoder.set_animated(1, 0).unwrap();
            }
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![255; width as usize * height as usize * 4])
                .unwrap();
        }
        format!("data:image/png;base64,{}", STANDARD.encode(bytes))
    }

    #[test]
    fn enforces_scheme_dimensions_animation_and_document_budget() {
        let mut budget = ImageBudget::default();
        assert!(budget.decode("https://example.invalid/image.png").is_none());
        assert!(budget.decode(&png(MAX_SIDE + 1, 1, false)).is_none());
        assert!(budget.decode(&png(8, 4, true)).is_none());
        let maximum = png(MAX_SIDE, MAX_SIDE, false);
        assert!(budget.decode(&maximum).is_some());
        assert!(budget.decode(&maximum).is_some());
        assert!(budget.decode(&maximum).is_none());
    }
}
