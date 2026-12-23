//! Experimental block and inline flow with bitmap glyphs.
mod flex;

use crate::{
    dom::{Document, Kind, NodeId},
    font::outline::Typeface,
    raster::{Color, Paint, Rect},
    style::{Display, Sheet, Style},
};

#[derive(Debug)]
pub struct Layout {
    pub paint: Vec<Paint>,
    pub height: u32,
}

pub(crate) fn coord(value: u32) -> i32 {
    value.min(i32::MAX as u32) as i32
}

/// Width is outer box width excluding margin. Margins do not collapse.
pub fn layout(doc: &Document, sheet: &Sheet, width: u32) -> Layout {
    layout_with_typeface(doc, sheet, width, Typeface::Bitmap)
}

pub(crate) fn layout_with_typeface(
    doc: &Document,
    sheet: &Sheet,
    width: u32,
    typeface: Typeface<'_>,
) -> Layout {
    let mut context = LayoutContext {
        doc,
        sheet,
        paint: Vec::new(),
        measuring: false,
    };
    let root = doc.node(doc.root()).expect("document root");
    let mut flow = InlineFlow::new(0, 0, width.min(crate::raster::MAX_SIDE), typeface);
    for &id in &root.children {
        context.visit(id, Style::default(), &mut flow);
    }
    flow.flush_line(&mut context.paint);
    Layout {
        paint: context.paint,
        height: flow.y,
    }
}

struct LayoutContext<'a> {
    doc: &'a Document,
    sheet: &'a Sheet,
    paint: Vec<Paint>,
    measuring: bool,
}

impl LayoutContext<'_> {
    fn visit(&mut self, id: NodeId, inherited: Style, flow: &mut InlineFlow<'_>) {
        if flow.width == 0 {
            return;
        }
        let node = self.doc.node(id).expect("document-owned node");
        let inherited_link = flow.link;
        if node.link_target().is_some() { flow.link = Some(id); }
        self.visit_node(id, node, inherited, flow);
        flow.link = inherited_link;
    }

    fn visit_node(&mut self, id: NodeId, node: &crate::dom::Node, inherited: Style, flow: &mut InlineFlow<'_>) {
        match &node.kind {
            Kind::Text(text) => flow.text(text, inherited, &mut self.paint),
            Kind::Document => {}
            Kind::Element { tag, .. } => {
                if matches!(tag.as_str(), "head" | "title" | "meta") {
                    return;
                }
                let style = self.sheet.compute_for_node(
                    &node.kind,
                    inherited.color,
                    inherited.font_scale,
                    self.doc.node_style(id),
                );
                if style.display == Display::None {
                    return;
                }
                if tag == "br" {
                    flow.line_break(style.font_scale, &mut self.paint);
                    return;
                }
                if tag == "img" {
                    if style.display == Display::Block {
                        flow.flush_line(&mut self.paint);
                    }
                    if let Some(image) = self.doc.image(id) {
                        flow.image(id, image.width, image.height, &mut self.paint);
                    } else if let Kind::Element { attributes, .. } = &node.kind {
                        if let Some((_, alt)) = attributes.iter().find(|(name, _)| name == "alt") {
                            flow.text(alt, style, &mut self.paint);
                        }
                    }
                    if style.display == Display::Block {
                        flow.flush_line(&mut self.paint);
                    }
                    return;
                }
                let inline = match style.display {
                    Display::Inline => true,
                    Display::Default => matches!(
                        tag.as_str(),
                        "a" | "span" | "strong" | "em" | "b" | "i" | "small" | "code"
                    ),
                    Display::Block | Display::Flex | Display::None => false,
                };
                if inline {
                    for &child in &node.children {
                        self.visit(child, style, flow);
                    }
                } else {
                    flow.flush_line(&mut self.paint);
                    flow.y = self.block(&node.children, style, flow);
                }
            }
        }
    }

    fn block(&mut self, children: &[NodeId], style: Style, parent: &InlineFlow<'_>) -> u32 {
        let left = style.margin.left.unwrap_or(0);
        let right = style.margin.right.unwrap_or(0);
        let outer = parent.width.saturating_sub(left.saturating_add(right));
        let width = style.width.unwrap_or(outer).min(outer).min(style.max_width.unwrap_or(outer));
        if width == 0 {
            return parent.y;
        }

        let spare = outer - width;
        let left = match (style.margin.left, style.margin.right) {
            (None, None) => spare / 2,
            (None, Some(_)) => spare,
            (Some(left), _) => left,
        };
        let x = parent.x.saturating_add(left);
        let top = parent.y.saturating_add(style.margin.top.unwrap_or(0));
        self.block_at(children, style, x, top, width, parent.typeface, parent.link)
            .saturating_add(style.margin.bottom.unwrap_or(0))
    }

    fn block_at(
        &mut self,
        children: &[NodeId],
        style: Style,
        x: u32,
        top: u32,
        width: u32,
        typeface: Typeface<'_>,
        link: Option<NodeId>,
    ) -> u32 {
        let padding = style.padding.min(width / 2);
        let background = style.background.map(|color| {
            let index = self.paint.len();
            self.paint.push(Paint::Fill(
                Rect::new(coord(x), coord(top), width, 0),
                color,
            ));
            (index, color)
        });
        let mut content = InlineFlow::new(
            x.saturating_add(padding),
            top.saturating_add(padding),
            width - padding * 2,
            typeface,
        );
        content.link = link;
        if style.display != Display::Flex
            || self.measuring
            || self.flex(children, style, &mut content).is_none()
        {
            for &child in children {
                self.visit(child, style, &mut content);
            }
            content.flush_line(&mut self.paint);
        }
        let bottom = content
            .y
            .saturating_add(padding)
            .max(top.saturating_add(style.min_height));
        if let Some((index, color)) = background {
            self.paint[index] = Paint::Fill(
                Rect::new(coord(x), coord(top), width, bottom.saturating_sub(top)),
                color,
            );
        }
        bottom
    }
}

struct Glyph {
    ch: char,
    scale: u8,
    color: Color,
    link: Option<NodeId>,
}

struct InlineFlow<'a> {
    typeface: Typeface<'a>,
    x: u32,
    y: u32,
    width: u32,
    used: u32,
    line_height: u32,
    space_scale: Option<u8>,
    word: Vec<Glyph>,
    word_width: u32,
    link: Option<NodeId>,
}

impl<'a> InlineFlow<'a> {
    fn new(x: u32, y: u32, width: u32, typeface: Typeface<'a>) -> Self {
        Self {
            typeface,
            x,
            y,
            width,
            used: 0,
            line_height: 0,
            space_scale: None,
            word: Vec::new(),
            word_width: 0,
            link: None,
        }
    }

    fn text(&mut self, text: &str, style: Style, paint: &mut Vec<Paint>) {
        for ch in text.chars() {
            if ch.is_ascii_whitespace() {
                self.finish_word(paint);
                if self.used > 0 {
                    self.space_scale.get_or_insert(style.font_scale);
                }
            } else {
                let glyph = Glyph {
                    ch,
                    scale: style.font_scale,
                    color: style.color,
                    link: self.link,
                };
                self.word_width += self.typeface.advance(glyph.ch, glyph.scale);
                self.word.push(glyph);
            }
        }
    }

    fn image(
        &mut self,
        id: NodeId,
        intrinsic_width: u32,
        intrinsic_height: u32,
        paint: &mut Vec<Paint>,
    ) {
        self.finish_word(paint);
        let width = intrinsic_width.min(self.width);
        let height = (intrinsic_height * width / intrinsic_width).max(1);
        let space = self
            .space_scale
            .take()
            .map_or(0, |scale| self.typeface.advance(' ', scale));
        if self.used > 0 && self.used + space + width > self.width {
            self.advance_line();
        } else {
            self.used += space;
        }
        let rect = Rect::new(coord(self.x.saturating_add(self.used)), coord(self.y), width, height);
        paint.push(Paint::Image {
            id,
            x: rect.x,
            y: rect.y,
            width,
            height,
        });
        if let Some(link) = self.link { paint.push(Paint::LinkArea(rect, link)); }
        self.used += width;
        self.line_height = self.line_height.max(height);
    }

    fn finish_word(&mut self, paint: &mut Vec<Paint>) {
        if self.word.is_empty() {
            return;
        }
        let space = self.space_scale.take();
        let space_width = space.map_or(0, |scale| self.typeface.advance(' ', scale));
        if self.used > 0 && self.used + space_width + self.word_width > self.width {
            self.advance_line();
        } else if let Some(scale) = space {
            self.used += space_width;
            self.line_height = self.line_height.max(self.typeface.line_height(scale));
        }

        for glyph in self.word.drain(..) {
            let advance = self.typeface.advance(glyph.ch, glyph.scale);
            if advance > self.width {
                continue;
            }
            if self.used + advance > self.width {
                self.y = self.y.saturating_add(self.line_height);
                self.used = 0;
                self.line_height = 0;
            }
            if glyph.ch != '\u{a0}' {
                let x = coord(self.x.saturating_add(self.used));
                let y = coord(self.y);
                paint.push(Paint::Glyph {
                    x,
                    y,
                    ch: glyph.ch,
                    scale: glyph.scale,
                    color: glyph.color,
                });
                if let Some(link) = glyph.link {
                    paint.push(Paint::LinkArea(Rect::new(x, y, advance, self.typeface.line_height(glyph.scale)), link));
                }
            }
            self.used += advance;
            self.line_height = self.line_height.max(self.typeface.line_height(glyph.scale));
        }
        self.word_width = 0;
    }

    fn advance_line(&mut self) {
        self.y = self.y.saturating_add(self.line_height);
        self.used = 0;
        self.line_height = 0;
        self.space_scale = None;
    }

    fn flush_line(&mut self, paint: &mut Vec<Paint>) {
        self.finish_word(paint);
        self.advance_line();
    }

    fn line_break(&mut self, scale: u8, paint: &mut Vec<Paint>) {
        self.finish_word(paint);
        self.line_height = self.line_height.max(self.typeface.line_height(scale));
        self.advance_line();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::parse;
    const BLACK: Color = Color::rgb(0, 0, 0);
    const WHITE: Color = Color::rgb(255, 255, 255);
    fn glyph(x: i32, y: i32, ch: char) -> Paint {
        Paint::Glyph {
            x,
            y,
            ch,
            scale: 1,
            color: BLACK,
        }
    }

    #[test]
    fn flex_rows_distribute_space_and_keep_the_gap() {
        let doc = crate::dom::parse_styled_html5(concat!(
            "<style>.row{display:flex;gap:4px}",
            ".left{width:20px;min-height:8px;background-color:#ff0000;flex-grow:1}",
            ".right{width:20px;min-height:10px;background-color:#0000ff;flex-grow:2}</style>",
            "<div class=row><div class=left></div><div class=right></div></div>"
        ))
        .unwrap();
        let result = layout(&doc, &Sheet::default(), 80);
        assert_eq!(result.height, 10);
        assert_eq!(
            result.paint,
            vec![
                Paint::Fill(Rect::new(0, 0, 32, 10), Color::rgb(255, 0, 0)),
                Paint::Fill(Rect::new(36, 0, 44, 10), Color::rgb(0, 0, 255)),
            ]
        );
    }

    #[test]
    fn flex_max_width_and_auto_margin_share_remaining_space() {
        let doc = crate::dom::parse_styled_html5(concat!(
            "<div style='display:flex'>",
            "<div style='flex-grow:1;max-width:18px;margin-left:auto;min-height:4px;background-color:#ffffff'></div>",
            "<div style='width:10px;min-height:4px;background-color:#000000'></div></div>",
        )).unwrap();
        assert_eq!(layout(&doc, &Sheet::default(), 100).paint, [
            Paint::Fill(Rect::new(72, 0, 18, 4), WHITE),
            Paint::Fill(Rect::new(90, 0, 10, 4), BLACK),
        ]);
    }

    #[test]
    fn flex_columns_skip_hidden_items_and_measure_text() {
        let doc = crate::dom::parse_styled_html5(concat!(
            "<style>.column{display:flex;flex-direction:column;gap:3px;color:#000000}",
            ".off{display:none}</style>",
            "<div class=column><p>ab cd</p><p class=off>z</p><p>x</p></div>"
        ))
        .unwrap();
        let result = layout(&doc, &Sheet::default(), 24);
        assert_eq!(result.height, 33);
        assert_eq!(
            result.paint,
            vec![
                glyph(0, 0, 'a'),
                glyph(6, 0, 'b'),
                glyph(0, 10, 'c'),
                glyph(6, 10, 'd'),
                glyph(0, 23, 'x'),
            ]
        );
    }

    #[test]
    fn unavailable_images_use_alt_text_and_respect_display_none() {
        let doc = crate::dom::parse_styled_html5(concat!(
            "<p style='color:#000000'>A<img src='https://example.invalid/image.png' alt=B>",
            "<img src='data:image/png;base64,invalid' alt=C>",
            "<img style='display:none' alt=D>"
        ))
        .unwrap();
        let result = layout(&doc, &Sheet::default(), 100);
        assert_eq!(
            result.paint,
            vec![glyph(0, 0, 'A'), glyph(6, 0, 'B'), glyph(12, 0, 'C')]
        );
    }

    #[test]
    fn inline_runs_share_words_lines_and_color() {
        let doc = parse("<p>A <em>B</em>C <strong>D</strong></p>").unwrap();
        let sheet = Sheet::parse("p{color:#000000}em{color:#ff0000}").unwrap();
        let result = layout(&doc, &sheet, 24);
        assert_eq!(result.height, 20);
        assert_eq!(
            result.paint,
            vec![
                glyph(0, 0, 'A'),
                Paint::Glyph {
                    x: 12,
                    y: 0,
                    ch: 'B',
                    scale: 1,
                    color: Color::rgb(255, 0, 0)
                },
                glyph(18, 0, 'C'),
                glyph(0, 10, 'D'),
            ]
        );
    }

    #[test]
    fn inline_style_and_breaks_determine_line_height() {
        let doc = parse("<p>a<em>b</em><br><br>c<em>d</em>e</p>").unwrap();
        let sheet = Sheet::parse("p{color:#000000}em{font-size:14px}").unwrap();
        let result = layout(&doc, &sheet, 100);
        assert_eq!(result.height, 50);
        assert_eq!(result.paint[0], glyph(0, 0, 'a'));
        assert_eq!(
            result.paint[1],
            Paint::Glyph {
                x: 6,
                y: 0,
                ch: 'b',
                scale: 2,
                color: BLACK
            }
        );
        assert_eq!(result.paint[2], glyph(0, 30, 'c'));
        assert_eq!(result.paint[4], glyph(18, 30, 'e'));
    }

    #[test]
    fn display_switches_between_inline_block_and_hidden() {
        let sheet = Sheet::parse(
            "div{color:#000000}span{display:block}em{display:none}div div{display:inline}",
        );
        assert!(sheet.is_err()); // The legacy sheet grammar remains strict.
        let doc = crate::dom::parse_styled_html5(concat!(
            "<style>div{color:#000000}span{display:block}em{display:none}div div{display:inline}</style>",
            "<div>a<span>b</span><em>hide</em><div>c</div>d</div>"
        )).unwrap();
        let result = layout(&doc, &Sheet::default(), 100);
        assert_eq!(result.height, 30);
        assert_eq!(
            result.paint,
            vec![
                glyph(0, 0, 'a'),
                glyph(0, 10, 'b'),
                glyph(0, 20, 'c'),
                glyph(6, 20, 'd'),
            ]
        );
    }

    #[test]
    fn nested_box_geometry_and_paint_order() {
        let doc = parse("<div><p>x</p></div>").unwrap();
        let sheet = Sheet::parse(
            "div{margin:4px;padding:2px;background-color:#ffffff;color:#000000}p{margin:1px}",
        )
        .unwrap();
        let result = layout(&doc, &sheet, 30);
        assert_eq!(result.height, 24);
        assert_eq!(
            result.paint,
            vec![
                Paint::Fill(Rect::new(4, 4, 22, 16), WHITE),
                glyph(7, 7, 'x'),
            ]
        );
    }
    #[test]
    fn width_is_bounded_by_parent() {
        let doc = parse("<div><p>abcdefghij</p></div>").unwrap();
        let sheet =
            Sheet::parse("div{width:20px;padding:3px}p{width:100px;color:#000000}").unwrap();
        let result = layout(&doc, &sheet, 100);
        assert_eq!(result.height, 56);
        assert_eq!(result.paint.len(), 10);
        assert_eq!(result.paint[0], glyph(3, 3, 'a'));
        assert_eq!(result.paint[9], glyph(9, 43, 'j'));
    }

    #[test]
    fn max_width_and_automatic_margins_center_blocks_without_overflow() {
        let doc = crate::dom::parse_styled_html5(concat!(
            "<style>.card{max-width:40px;margin:3px auto 6px;min-height:4px;",
            "background-color:#ffffff}.end{max-width:18px;margin:0 auto 0 2px;",
            "margin-left:auto;margin-right:2px;min-height:3px;background-color:#ffffff}</style>",
            "<div class=card></div><div class=end></div>",
        )).unwrap();
        let wide = layout(&doc, &Sheet::default(), 101);
        assert_eq!(wide.height, 16);
        assert_eq!(wide.paint, [
            Paint::Fill(Rect::new(30, 3, 40, 4), WHITE),
            Paint::Fill(Rect::new(81, 13, 18, 3), WHITE),
        ]);
        let narrow = layout(&doc, &Sheet::default(), 12);
        assert_eq!(narrow.paint, [
            Paint::Fill(Rect::new(0, 3, 12, 4), WHITE),
            Paint::Fill(Rect::new(0, 13, 10, 3), WHITE),
        ]);
    }
    #[test]
    fn hidden_subtree_has_no_geometry() {
        let doc = parse("<div class='hide'><p>x</p></div><p>y</p>").unwrap();
        let sheet = Sheet::parse(".hide{display:none}p{color:#000000}").unwrap();
        let result = layout(&doc, &sheet, 100);
        assert_eq!(result.height, 10);
        assert_eq!(result.paint, vec![glyph(0, 0, 'y')]);
    }
    #[test]
    fn minimum_height_and_sibling_position() {
        let doc = parse("<div></div><p>x</p>").unwrap();
        let sheet =
            Sheet::parse("div{min-height:20px;background-color:#ffffff}p{color:#000000}").unwrap();
        assert_eq!(
            layout(&doc, &sheet, 100).paint,
            vec![
                Paint::Fill(Rect::new(0, 0, 100, 20), WHITE),
                glyph(0, 20, 'x')
            ]
        );
    }
    #[test]
    fn metadata_never_contributes_to_paint_or_height() {
        let doc = parse("<!doctype html><html><head><title>Invisible</title><meta charset='utf-8'></head><body><p>x</p></body></html>").unwrap();
        let sheet = Sheet::parse(
            "head{min-height:200px;background-color:#ffffff}title{display:block}p{color:#000000}",
        )
        .unwrap();
        let result = layout(&doc, &sheet, 100);
        assert_eq!(result.height, 10);
        assert_eq!(result.paint, vec![glyph(0, 0, 'x')]);
    }
    #[test]
    fn zero_viewport_has_no_paint() {
        let doc = parse("<p>x</p>").unwrap();
        let sheet = Sheet::parse("p{margin:100px;padding:100px}").unwrap();
        assert!(layout(&doc, &sheet, 0).paint.is_empty());
    }
    #[test]
    fn narrow_viewport_and_large_padding_are_bounded() {
        let doc = parse("<div><p>x</p></div>").unwrap();
        let sheet = Sheet::parse("div{padding:4096px;background-color:#ffffff}").unwrap();
        let result = layout(&doc, &sheet, 2);
        assert_eq!(
            result.paint,
            vec![Paint::Fill(Rect::new(0, 0, 2, 2), WHITE)]
        );
    }
    #[test]
    fn line_break_consumes_vertical_space() {
        let doc = parse("<p>a<br>b</p>").unwrap();
        let sheet = Sheet::parse("p{color:#000000}").unwrap();
        let result = layout(&doc, &sheet, 100);
        assert_eq!(result.height, 20);
        assert_eq!(result.paint[1], glyph(0, 10, 'b'));
    }

    #[test]
    fn font_size_changes_line_height_and_wrap() {
        let doc = parse("<div><p>ab cd</p></div>").unwrap();
        let sheet = Sheet::parse("div{font-size:14px;color:#000000}").unwrap();
        let result = layout(&doc, &sheet, 24);
        assert_eq!(result.height, 40);
        assert_eq!(
            result.paint[0],
            Paint::Glyph {
                x: 0,
                y: 0,
                ch: 'a',
                scale: 2,
                color: BLACK
            }
        );
        assert_eq!(
            result.paint[2],
            Paint::Glyph {
                x: 0,
                y: 20,
                ch: 'c',
                scale: 2,
                color: BLACK
            }
        );
    }
}
