//! Deterministic, dependency-free software rasterization for local fixtures.
//! Pixel format: 0x00RRGGBB, compatible with a 32-bit little-endian BGRX DIB.
use crate::Page;

pub const MAX_PIXELS: usize = 4_194_304;
pub const MAX_SIDE: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    fn packed(self) -> u32 {
        (u32::from(self.r) << 16) | (u32::from(self.g) << 8) | u32::from(self.b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self { x, y, width, height }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Clear(Color),
    Fill(Rect, Color),
    Glyph { x: i32, y: i32, ch: char, scale: u8, color: Color },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterError {
    InvalidSize,
    AllocationFailed,
    InvalidDocument,
}

#[derive(Debug)]
pub struct Surface {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
}

impl Surface {
    pub fn new(width: u32, height: u32) -> Result<Self, RasterError> {
        let count = (width as usize).checked_mul(height as usize)
            .ok_or(RasterError::InvalidSize)?;
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || count > MAX_PIXELS {
            return Err(RasterError::InvalidSize);
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(count).map_err(|_| RasterError::AllocationFailed)?;
        pixels.resize(count, 0);
        Ok(Self { width, height, pixels })
    }

    /// Decode the fixed offline renderer frame. No caller-controlled geometry or format.
    pub fn from_lab_renderer_frame(frame: &[u8]) -> Result<Self, RasterError> {
        const WIDTH: u32 = 256;
        const HEIGHT: u32 = 64;
        if frame.len() != 12 + WIDTH as usize * HEIGHT as usize * 4 ||
            &frame[..4] != b"NRP1" || frame[4..8] != WIDTH.to_le_bytes() ||
            frame[8..12] != HEIGHT.to_le_bytes() {
            return Err(RasterError::InvalidSize);
        }
        let mut surface = Self::new(WIDTH, HEIGHT)?;
        for (pixel, bytes) in surface.pixels.iter_mut().zip(frame[12..].chunks_exact(4)) {
            let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            if value & 0xff000000 != 0 { return Err(RasterError::InvalidDocument); }
            *pixel = value;
        }
        Ok(surface)
    }

    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }
    pub fn pixels(&self) -> &[u32] { &self.pixels }

    pub fn pixel(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.width || y >= self.height { return None; }
        Some(self.pixels[y as usize * self.width as usize + x as usize])
    }

    /// Clear resets the opaque target; alpha is not retained by the surface.
    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color.packed());
    }

    /// Clip before indexing. i64 arithmetic handles extreme input coordinates.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        if color.a == 0 || rect.width == 0 || rect.height == 0 { return; }
        let left = i64::from(rect.x).clamp(0, i64::from(self.width)) as usize;
        let right = (i64::from(rect.x) + i64::from(rect.width)).clamp(0, i64::from(self.width)) as usize;
        let top = i64::from(rect.y).clamp(0, i64::from(self.height)) as usize;
        let bottom = (i64::from(rect.y) + i64::from(rect.height)).clamp(0, i64::from(self.height)) as usize;
        if left >= right || top >= bottom { return; }
        let stride = self.width as usize;
        for y in top..bottom {
            let row = &mut self.pixels[y * stride + left..y * stride + right];
            if color.a == 255 {
                row.fill(color.packed());
            } else {
                for pixel in row {
                    *pixel = blend(*pixel, color);
                }
            }
        }
    }

    pub fn draw_glyph(&mut self, x: i32, y: i32, ch: char, scale: u8, color: Color) {
        if !(1..=4).contains(&scale) || color.a == 0 { return; }
        let size = u32::from(scale);
        // Clip the entire glyph before visiting its pixels.
        if i64::from(x) + i64::from(crate::font::GLYPH_WIDTH * size) <= 0 ||
            i64::from(y) + i64::from(crate::font::GLYPH_HEIGHT * size) <= 0 ||
            i64::from(x) >= i64::from(self.width) || i64::from(y) >= i64::from(self.height) { return; }
        for (row, bits) in crate::font::rows(ch).into_iter().enumerate() {
            for col in 0..crate::font::GLYPH_WIDTH {
                if bits & (1 << (4-col)) != 0 {
                    self.fill_rect(Rect::new(x.saturating_add((col * size) as i32),
                        y.saturating_add((row as u32 * size) as i32),size,size), color);
                }
            }
        }
    }

    pub fn paint(&mut self, commands: &[Paint]) {
        for command in commands {
            match *command {
                Paint::Clear(color) => self.clear(color),
                Paint::Fill(rect, color) => self.fill_rect(rect, color),
                Paint::Glyph {x,y,ch,scale,color} => self.draw_glyph(x,y,ch,scale,color),
            }
        }
    }
}

fn blend(dst: u32, src: Color) -> u32 {
    let a = u32::from(src.a);
    let channel = |s: u8, d: u32| (u32::from(s) * a + d * (255 - a) + 127) / 255;
    (channel(src.r, (dst >> 16) & 255) << 16)
        | (channel(src.g, (dst >> 8) & 255) << 8)
        | channel(src.b, dst & 255)
}

/// Rasterize a restricted DOM and stylesheet using the laboratory bitmap font.
pub fn document_scene(doc: &crate::dom::Document, sheet: &crate::style::Sheet,
    width: u32, height: u32) -> Result<Surface, RasterError> {
    let mut surface = Surface::new(width, height)?;
    surface.clear(Color::rgb(241, 245, 249));
    let layout = crate::layout::layout(doc, sheet, width);
    surface.paint(&layout.paint);
    Ok(surface)
}

/// Render an embedded, trusted laboratory fixture with its own stylesheet.
pub fn fixture_scene(page: &Page, width: u32, height: u32) -> Result<Surface, RasterError> {
    let accent = match page {
        Page::NewTab => "#2563eb",
        Page::Fixture(name) if name == "documents" => "#0e746e",
        _ => "#6d28d9",
    };
    let css = format!("main{{margin:16px;padding:16px;background-color:#ffffff;font-size:14px}} h1{{color:{accent}}} p{{margin:4px;color:#334155}}");
    let sheet = crate::style::Sheet::parse(&css).map_err(|_| RasterError::InvalidDocument)?;
    let doc = crate::dom::fixture_document(page).map_err(|_| RasterError::InvalidDocument)?;
    document_scene(&doc, &sheet, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: Color = Color::rgb(255, 0, 0);

    #[test]
    fn rejects_invalid_and_excessive_sizes() {
        for (w, h) in [(0, 1), (1, 0), (4097, 1), (4096, 4096), (u32::MAX, u32::MAX)] {
            assert_eq!(Surface::new(w, h).unwrap_err(), RasterError::InvalidSize);
        }
    }

    #[test]
    fn clear_and_pixel_bounds() {
        let mut s = Surface::new(3, 2).unwrap();
        s.clear(RED);
        assert_eq!(s.pixels(), &[0xff0000; 6]);
        assert_eq!(s.pixel(3, 0), None);
        assert_eq!(s.pixel(0, 2), None);
    }

    #[test]
    fn fill_uses_half_open_bounds() {
        let mut s = Surface::new(4, 3).unwrap();
        s.fill_rect(Rect::new(1, 1, 2, 1), RED);
        assert_eq!(s.pixels(), &[0,0,0,0, 0,0xff0000,0xff0000,0, 0,0,0,0]);
    }

    #[test]
    fn negative_and_right_bottom_clipping() {
        let mut s = Surface::new(3, 3).unwrap();
        s.fill_rect(Rect::new(-2, -1, 4, 3), RED);
        s.fill_rect(Rect::new(2, 2, 9, 9), RED);
        assert_eq!(s.pixels(), &[0xff0000,0xff0000,0, 0xff0000,0xff0000,0, 0,0,0xff0000]);
    }

    #[test]
    fn extreme_coordinates_do_not_overflow() {
        let mut s = Surface::new(2, 2).unwrap();
        s.fill_rect(Rect::new(i32::MAX, i32::MAX, u32::MAX, u32::MAX), RED);
        assert_eq!(s.pixels(), &[0; 4]);
        s.fill_rect(Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX), RED);
        assert_eq!(s.pixels(), &[0xff0000; 4]);
    }

    #[test]
    fn empty_and_transparent_rectangles_are_noops() {
        let mut s = Surface::new(2, 2).unwrap();
        s.fill_rect(Rect::new(0, 0, 0, 2), RED);
        s.fill_rect(Rect::new(0, 0, 2, 2), Color::rgba(255, 0, 0, 0));
        assert_eq!(s.pixels(), &[0; 4]);
    }

    #[test]
    fn alpha_blends_with_rounding() {
        let mut s = Surface::new(1, 1).unwrap();
        s.clear(Color::rgb(0, 0, 255));
        s.fill_rect(Rect::new(0, 0, 1, 1), Color::rgba(255, 0, 0, 128));
        assert_eq!(s.pixel(0, 0), Some(0x80007f));
    }

    #[test]
    fn display_list_preserves_paint_order() {
        let mut s = Surface::new(2, 1).unwrap();
        s.paint(&[Paint::Clear(RED), Paint::Fill(Rect::new(1, 0, 1, 1), Color::rgb(0, 255, 0))]);
        assert_eq!(s.pixels(), &[0xff0000, 0x00ff00]);
    }

    #[test]
    fn fixture_colors_are_deterministic_and_distinct() {
        let a = fixture_scene(&Page::NewTab, 320, 200).unwrap();
        let b = fixture_scene(&Page::Fixture("documents".into()), 320, 200).unwrap();
        assert_eq!(a.pixel(32, 32), Some(0x2563eb));
        assert_eq!(b.pixel(32, 32), Some(0x0e746e));
        assert_eq!(a.pixel(0, 0), Some(0xf1f5f9));
        assert_eq!(a.pixels(), fixture_scene(&Page::NewTab, 320, 200).unwrap().pixels());
    }

    #[test]
    fn tiny_fixture_stays_in_bounds() {
        assert_eq!(fixture_scene(&Page::NewTab, 1, 1).unwrap().pixels(), &[0xf1f5f9]);
    }

    #[test]
    fn document_block_count_changes_raster_output() {
        let full = fixture_scene(&Page::NewTab, 320, 140).unwrap();
        let short = fixture_scene(&Page::Fixture("unknown".into()), 320, 140).unwrap();
        assert_eq!(full.pixel(36, 56), Some(0x334155));
        assert_eq!(short.pixel(36, 56), Some(0xffffff));
    }

    #[test]
    fn stylesheet_changes_pixels_and_geometry() {
        let doc = crate::dom::parse("<div class='card'><p>x</p></div>").unwrap();
        let sheet = crate::style::Sheet::parse(".card{margin:4px;padding:2px;background-color:#ffffff}p{color:#ff0000}").unwrap();
        let surface = document_scene(&doc,&sheet,32,32).unwrap();
        assert_eq!(surface.pixel(0,0),Some(0xf1f5f9));
        assert_eq!(surface.pixel(4,4),Some(0xffffff));
        assert_eq!(surface.pixel(6,6),Some(0xff0000));
        assert_eq!(surface.pixel(7,6),Some(0xffffff));
        assert_eq!(surface.pixel(12,6),Some(0xffffff));
    }

    #[test]
    fn glyph_has_real_ink_and_holes() {
        let mut s = Surface::new(6,10).unwrap();
        s.draw_glyph(0,0,'A',1,RED);
        assert_eq!(s.pixel(0,0),Some(0));
        assert_eq!(s.pixel(1,0),Some(0xff0000));
        assert_eq!(s.pixel(2,1),Some(0));
        assert_eq!(s.pixel(4,3),Some(0xff0000));
    }

    #[test]
    fn scales_and_clips_glyphs() {
        let mut s = Surface::new(4,4).unwrap();
        s.draw_glyph(-2,-2,'E',2,RED);
        assert_eq!(s.pixel(0,0),Some(0));
        assert_eq!(s.pixel(0,4),None);
        s.draw_glyph(i32::MAX,i32::MIN,'A',4,RED);
        s.draw_glyph(0,0,'A',0,RED);
        assert_eq!(s.pixels(),&[0;16]);
    }

    #[test]
    fn glyph_alpha_uses_surface_compositor() {
        let mut s = Surface::new(6,7).unwrap();
        s.clear(Color::rgb(0,0,255));
        s.draw_glyph(0,0,'E',1,Color::rgba(255,0,0,128));
        assert_eq!(s.pixel(0,0),Some(0x80007f));
        assert_eq!(s.pixel(1,1),Some(0x0000ff));
    }
}
