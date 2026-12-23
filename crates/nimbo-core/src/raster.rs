//! Software rasterization for local fixtures.
//! Pixel format: 0x00RRGGBB, compatible with a 32-bit little-endian BGRX DIB.
use crate::{desktop::LocalDestination, dom::{Document, EmbeddedImage, NodeId}, font::outline::{self, Typeface}, Page};

pub const MAX_PIXELS: usize = 4_194_304;
pub const MAX_SIDE: u32 = 4096;
pub const LAB_WIDTH: u32 = 256;
pub const LAB_HEIGHT: u32 = 64;
pub const LAB_PIXEL_FRAME_SIZE: usize = 12 + LAB_WIDTH as usize * LAB_HEIGHT as usize * 4;
pub const LAB_VIEWPORT_FRAME_SIZE: usize = LAB_PIXEL_FRAME_SIZE + 8;
const LAB_LINK_LIMIT: usize = 64;
const LINK_RECORD_SIZE: usize = 9;
const FOCUS_RECORD_SIZE: usize = 5;
pub const LAB_VIEWPORT_FRAME_MAX_SIZE: usize =
    LAB_VIEWPORT_FRAME_SIZE + 2 + LAB_LINK_LIMIT * (LINK_RECORD_SIZE + FOCUS_RECORD_SIZE);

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
    Image { id: NodeId, x: i32, y: i32, width: u32, height: u32 },
    LinkArea(Rect, NodeId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterError {
    InvalidSize,
    AllocationFailed,
    InvalidDocument,
    FontUnavailable,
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
        Self::decode_lab_pixels(frame, b"NRP1", 12)
    }

    fn decode_lab_pixels(frame: &[u8], magic: &[u8; 4], header: usize) -> Result<Self, RasterError> {
        if frame.len() != LAB_PIXEL_FRAME_SIZE - 12 + header ||
            &frame[..4] != magic || frame[4..8] != LAB_WIDTH.to_le_bytes() ||
            frame[8..12] != LAB_HEIGHT.to_le_bytes() {
            return Err(RasterError::InvalidSize);
        }
        let mut surface = Self::new(LAB_WIDTH, LAB_HEIGHT)?;
        for (pixel, bytes) in surface.pixels.iter_mut().zip(frame[header..].chunks_exact(4)) {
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

    fn draw_outline_mask(&mut self, x: i32, y: i32, color: Color, width: usize, mask: &[u8]) {
        if width == 0 || color.a == 0 { return; }
        let stride = self.width as usize;
        for (dy, row) in mask.chunks_exact(width).enumerate() {
            let target_y = i64::from(y) + dy as i64;
            if !(0..i64::from(self.height)).contains(&target_y) { continue; }
            for (dx, &coverage) in row.iter().enumerate() {
                let target_x = i64::from(x) + dx as i64;
                if coverage == 0 || !(0..i64::from(self.width)).contains(&target_x) { continue; }
                let pixel = &mut self.pixels[target_y as usize * stride + target_x as usize];
                let a = ((u16::from(color.a) * u16::from(coverage) + 127) / 255) as u8;
                *pixel = blend(*pixel, Color { a, ..color });
            }
        }
    }

    fn draw_embedded_image(&mut self, rect: Rect, image: &EmbeddedImage) {
        if rect.width == 0 || rect.height == 0 { return; }
        let left = i64::from(rect.x).clamp(0, i64::from(self.width));
        let top = i64::from(rect.y).clamp(0, i64::from(self.height));
        let right = (i64::from(rect.x) + i64::from(rect.width)).clamp(0, i64::from(self.width));
        let bottom = (i64::from(rect.y) + i64::from(rect.height)).clamp(0, i64::from(self.height));
        for y in top..bottom {
            let sy = ((y - i64::from(rect.y)) * i64::from(image.height) / i64::from(rect.height)) as usize;
            for x in left..right {
                let sx = ((x - i64::from(rect.x)) * i64::from(image.width) / i64::from(rect.width)) as usize;
                let source = image.pixels[sy * image.width as usize + sx];
                let pixel = &mut self.pixels[y as usize * self.width as usize + x as usize];
                *pixel = blend(*pixel, source);
            }
        }
    }

    fn paint_outline(&mut self, commands: &[Paint], doc: &Document, font: &fontdue::Font, scroll_y: i32) {
        let mut masks = std::collections::HashMap::new();
        for command in commands {
            match *command {
                Paint::LinkArea(..) => {}
                Paint::Clear(color) => self.clear(color),
                Paint::Fill(mut rect, color) => {
                    rect.y = rect.y.saturating_sub(scroll_y);
                    self.fill_rect(rect, color);
                }
                Paint::Image { id, x, y, width, height } => {
                    if let Some(image) = doc.image(id) {
                        self.draw_embedded_image(Rect::new(x, y.saturating_sub(scroll_y), width, height), image);
                    }
                }
                Paint::Glyph { x, y, ch, scale, color } => {
                    let y = y.saturating_sub(scroll_y);
                    if color.a == 0 { continue; }
                    if y < 0 || y >= self.height as i32 {
                        let (top, bottom) = outline::vertical_bounds(font, ch, scale);
                        if y.saturating_add(bottom) <= 0 || y.saturating_add(top) >= self.height as i32 {
                            continue;
                        }
                    }
                    let key = (ch, scale);
                    let temporary;
                    let (metrics, mask, top) = if masks.len() < 256 {
                        masks.entry(key).or_insert_with(|| outline::rasterize(font, ch, scale))
                    } else if let Some(cached) = masks.get(&key) {
                        cached
                    } else {
                        temporary = outline::rasterize(font, ch, scale);
                        &temporary
                    };
                    self.draw_outline_mask(
                        x.saturating_add(metrics.xmin), y.saturating_add(*top),
                        color, metrics.width, mask,
                    );
                }
            }
        }
    }

    pub fn paint(&mut self, commands: &[Paint]) {
        self.paint_bitmap(commands, None);
    }

    fn paint_bitmap(&mut self, commands: &[Paint], doc: Option<&Document>) {
        for command in commands {
            match *command {
                Paint::LinkArea(..) => {}
                Paint::Clear(color) => self.clear(color),
                Paint::Fill(rect, color) => self.fill_rect(rect, color),
                Paint::Image { id, x, y, width, height } => {
                    if let Some(image) = doc.and_then(|doc| doc.image(id)) {
                        self.draw_embedded_image(Rect::new(x, y, width, height), image);
                    }
                }
                Paint::Glyph {x,y,ch,scale,color} => self.draw_glyph(x,y,ch,scale,color),
            }
        }
    }
}

pub struct Viewport {
    pub surface: Surface,
    pub scroll_y: u32,
    pub max_scroll_y: u32,
    links: Vec<LocalLink>,
    keyboard_links: Vec<KeyboardLink>,
}

struct LocalLink {
    rect: Rect,
    destination: LocalDestination,
    focus_index: Option<usize>,
}

#[derive(Clone, Copy)]
pub struct KeyboardLink {
    pub destination: LocalDestination,
    pub scroll_y: u32,
}

impl Viewport {
    pub fn from_lab_viewport_frame(frame: &[u8], requested_y: u32) -> Result<Self, RasterError> {
        if !(LAB_VIEWPORT_FRAME_SIZE..=LAB_VIEWPORT_FRAME_MAX_SIZE).contains(&frame.len()) {
            return Err(RasterError::InvalidSize);
        }
        let scroll_y = u32::from_le_bytes(frame[12..16].try_into().map_err(|_| RasterError::InvalidSize)?);
        let max_scroll_y = u32::from_le_bytes(frame[16..20].try_into().map_err(|_| RasterError::InvalidSize)?);
        if max_scroll_y > MAX_SIDE || scroll_y != requested_y.min(max_scroll_y) {
            return Err(RasterError::InvalidDocument);
        }
        let (pixels, tail) = frame.split_at(LAB_VIEWPORT_FRAME_SIZE);
        let (magic, links, keyboard_links) = if frame.starts_with(b"NRV3") {
            let (links, targets) = Self::decode_keyboard_links(tail, max_scroll_y)?;
            (b"NRV3", links, targets)
        } else if frame.starts_with(b"NRV2") {
            (b"NRV2", Self::decode_lab_links(tail)?, Vec::new())
        } else if tail.is_empty() {
            (b"NRV1", Vec::new(), Vec::new())
        } else {
            return Err(RasterError::InvalidSize);
        };
        let surface = Surface::decode_lab_pixels(pixels, magic, 20)?;
        Ok(Self { surface, scroll_y, max_scroll_y, links, keyboard_links })
    }

    pub fn local_link_at(&self, x: i32, y: i32) -> Option<LocalDestination> {
        self.links.iter().rev().find_map(|link| {
            let rect = link.rect;
            ((rect.x..rect.x + rect.width as i32).contains(&x)
                && (rect.y..rect.y + rect.height as i32).contains(&y)).then_some(link.destination)
        })
    }

    pub fn write_lab_links(&self, mut out: impl std::io::Write) -> std::io::Result<()> {
        out.write_all(&[self.keyboard_links.len() as u8, self.links.len() as u8])?;
        for target in &self.keyboard_links {
            out.write_all(&target.scroll_y.to_le_bytes())?;
            out.write_all(&[link_destination_code(target.destination)])?;
        }
        for link in &self.links {
            let rect = link.rect;
            for value in [rect.x as u16, rect.y as u16, rect.width as u16, rect.height as u16] {
                out.write_all(&value.to_le_bytes())?;
            }
            let index = link.focus_index.ok_or_else(|| std::io::Error::other("Missing anchor focus index"))?;
            out.write_all(&[index as u8])?;
        }
        Ok(())
    }

    pub fn keyboard_links(&self) -> &[KeyboardLink] { &self.keyboard_links }

    pub fn focus_regions(&self, index: usize) -> impl Iterator<Item = Rect> + '_ {
        self.links.iter().filter_map(move |link| (link.focus_index == Some(index)).then_some(link.rect))
    }

    fn decode_keyboard_links(bytes: &[u8], max_scroll_y: u32) -> Result<(Vec<LocalLink>, Vec<KeyboardLink>), RasterError> {
        let Some(([targets, regions], records)) = bytes.split_first_chunk::<2>() else {
            return Err(RasterError::InvalidSize);
        };
        let (targets, regions) = (*targets as usize, *regions as usize);
        let targets_size = targets * FOCUS_RECORD_SIZE;
        if targets > LAB_LINK_LIMIT || regions > LAB_LINK_LIMIT
            || records.len() != targets_size + regions * LINK_RECORD_SIZE {
            return Err(RasterError::InvalidSize);
        }
        let (targets, regions) = records.split_at(targets_size);
        let keyboard_links: Vec<_> = targets.chunks_exact(FOCUS_RECORD_SIZE).map(|entry| {
            let scroll_y = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
            if scroll_y > max_scroll_y { return Err(RasterError::InvalidDocument); }
            let destination = decode_link_destination(entry[4])?;
            Ok(KeyboardLink { destination, scroll_y })
        }).collect::<Result<_, RasterError>>()?;
        let links = regions.chunks_exact(LINK_RECORD_SIZE).map(|record| {
            let index = record[8] as usize;
            let target = keyboard_links.get(index).ok_or(RasterError::InvalidDocument)?;
            Ok(LocalLink { rect: decode_link_rect(record)?, destination: target.destination, focus_index: Some(index) })
        }).collect::<Result<_, RasterError>>()?;
        Ok((links, keyboard_links))
    }

    fn decode_lab_links(bytes: &[u8]) -> Result<Vec<LocalLink>, RasterError> {
        let Some((count, records)) = bytes.split_first_chunk::<2>() else {
            return Err(RasterError::InvalidSize);
        };
        let count = u16::from_le_bytes(*count) as usize;
        if count > LAB_LINK_LIMIT || records.len() != count * LINK_RECORD_SIZE {
            return Err(RasterError::InvalidSize);
        }
        records.chunks_exact(LINK_RECORD_SIZE).map(|record| {
            Ok(LocalLink { rect: decode_link_rect(record)?, destination: decode_link_destination(record[8])?, focus_index: None })
        }).collect()
    }
}

fn link_destination_code(destination: LocalDestination) -> u8 {
    match destination {
        LocalDestination::NewTab => 1,
        LocalDestination::Documents => 2,
        LocalDestination::About => 3,
    }
}

fn decode_link_destination(code: u8) -> Result<LocalDestination, RasterError> {
    match code {
        1 => Ok(LocalDestination::NewTab),
        2 => Ok(LocalDestination::Documents),
        3 => Ok(LocalDestination::About),
        _ => Err(RasterError::InvalidDocument),
    }
}

fn decode_link_rect(record: &[u8]) -> Result<Rect, RasterError> {
    let field = |i| u32::from(u16::from_le_bytes([record[i], record[i + 1]]));
    let (x, y, width, height) = (field(0), field(2), field(4), field(6));
    if width == 0 || height == 0 || x + width > LAB_WIDTH || y + height > LAB_HEIGHT {
        return Err(RasterError::InvalidDocument);
    }
    Ok(Rect::new(x as i32, y as i32, width, height))
}

fn local_links(doc: &Document, commands: &[Paint], width: u32, height: u32, scroll_y: i32, max_scroll_y: u32)
    -> (Vec<LocalLink>, Vec<KeyboardLink>)
{
    let mut targets = std::collections::BTreeMap::<NodeId, KeyboardLink>::new();
    for command in commands {
        let Paint::LinkArea(rect, node) = *command else { continue };
        if rect.x as i64 + i64::from(rect.width) <= 0 || rect.x as i64 >= i64::from(width) {
            continue;
        }
        let Some(destination) = doc.node(node).and_then(|node| node.link_target())
            .and_then(LocalDestination::from_address) else { continue };
        let scroll_y = (rect.y.max(0) as u32).min(max_scroll_y);
        if let Some(target) = targets.get_mut(&node) {
            target.scroll_y = target.scroll_y.min(scroll_y);
        } else if targets.len() < LAB_LINK_LIMIT {
            targets.insert(node, KeyboardLink { destination, scroll_y });
        }
    }
    let (ordered_nodes, keyboard_links): (Vec<_>, Vec<_>) = targets.into_iter().unzip();
    let visible = commands.iter().filter_map(|command| {
        let Paint::LinkArea(rect, node) = *command else { return None };
        let index = ordered_nodes.binary_search(&node).ok()?;
        let top = i64::from(rect.y) - i64::from(scroll_y);
        let (x, end_x) = (i64::from(rect.x), i64::from(rect.x) + i64::from(rect.width));
        let (left, right) = (x.max(0), end_x.min(i64::from(width)));
        let (start, end) = (top.max(0), (top + i64::from(rect.height)).min(i64::from(height)));
        if left >= right || start >= end { return None; }
        Some(LocalLink {
            rect: Rect::new(left as i32, start as i32, (right - left) as u32, (end - start) as u32),
            destination: keyboard_links[index].destination,
            focus_index: Some(index),
        })
    });
    let mut links: Vec<LocalLink> = Vec::new();
    for link in visible {
        if let Some(previous) = links.last_mut() {
            let rect = &mut previous.rect;
            if previous.focus_index == link.focus_index && rect.y == link.rect.y
                && rect.height == link.rect.height && rect.x + rect.width as i32 == link.rect.x {
                rect.width += link.rect.width;
                continue;
            }
        }
        if links.len() == LAB_LINK_LIMIT { break; }
        links.push(link);
    }
    (links, keyboard_links)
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
    surface.paint_bitmap(&layout.paint, Some(doc));
    Ok(surface)
}

/// Rasterize a restricted DOM with the bundled outline font using only local data.
pub fn outline_document_scene(doc: &crate::dom::Document, sheet: &crate::style::Sheet,
    width: u32, height: u32) -> Result<Surface, RasterError> {
    outline_document_viewport(doc, sheet, width, height, 0).map(|viewport| viewport.surface)
}

/// Render only the requested vertical viewport. Overscroll stops at the document end.
pub fn outline_document_viewport(doc: &Document, sheet: &crate::style::Sheet,
    width: u32, height: u32, requested_y: u32) -> Result<Viewport, RasterError> {
    let mut surface = Surface::new(width, height)?;
    let font = outline::noto_sans().map_err(|_| RasterError::FontUnavailable)?;
    surface.clear(Color::rgb(241, 245, 249));
    let layout = crate::layout::layout_with_typeface(doc, sheet, width, Typeface::Outline(font));
    let max_scroll_y = layout.height.saturating_sub(height);
    let scroll_y = requested_y.min(max_scroll_y);
    surface.paint_outline(&layout.paint, doc, font, crate::layout::coord(scroll_y));
    let (links, keyboard_links) = local_links(doc, &layout.paint, width, height, crate::layout::coord(scroll_y), max_scroll_y);
    Ok(Viewport { surface, scroll_y, max_scroll_y, links, keyboard_links })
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
