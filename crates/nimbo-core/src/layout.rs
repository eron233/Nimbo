//! Experimental vertical block flow with bitmap text and word wrapping.
use crate::{dom::{Document, Kind, NodeId}, raster::{Color, Paint, Rect}, style::{Sheet, Style}};

#[derive(Debug)]
pub struct Layout {
    pub paint: Vec<Paint>,
    pub height: u32,
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect::new(x.min(i32::MAX as u32) as i32, y.min(i32::MAX as u32) as i32, width, height)
}

/// Width means outer box width excluding margin in this laboratory model.
/// Margins are uniform and never collapse. All elements use vertical flow.
pub fn layout(doc: &Document, sheet: &Sheet, width: u32) -> Layout {
    let mut paint = Vec::new();
    let mut y = 0;
    let root = doc.node(doc.root()).expect("document root");
    for &id in &root.children {
        y = visit(doc, sheet, id, 0, y, width.min(crate::raster::MAX_SIDE),
            Style::default().color, 1, &mut paint);
    }
    Layout { paint, height: y }
}

fn visit(doc: &Document, sheet: &Sheet, id: NodeId, x: u32, y: u32,
    available: u32, inherited: Color, inherited_scale: u8, paint: &mut Vec<Paint>) -> u32 {
    let node = doc.node(id).expect("document-owned node");
    match &node.kind {
        Kind::Text(text) => {
            let scale = u32::from(inherited_scale.clamp(1,4));
            let advance = crate::font::ADVANCE * scale;
            let line_height = crate::font::LINE_HEIGHT * scale;
            let lines = crate::font::wrap(text, (available / advance) as usize);
            let mut bottom = y;
            for line in lines {
                for (i, ch) in line.into_iter().enumerate() {
                    if ch != ' ' {
                        paint.push(Paint::Glyph {
                            x: x.saturating_add(i as u32 * advance).min(i32::MAX as u32) as i32,
                            y: bottom.min(i32::MAX as u32) as i32,
                            ch, scale: scale as u8, color: inherited,
                        });
                    }
                }
                bottom = bottom.saturating_add(line_height);
            }
            bottom
        }
        Kind::Document => y,
        Kind::Element { tag, .. } => {
            // Document metadata never participates in visual layout.
            if matches!(tag.as_str(), "head" | "title" | "meta") { return y; }
            let style = sheet.compute_inherited(&node.kind, inherited, inherited_scale);
            if style.hidden || available == 0 { return y; }
            let margin = style.margin.min(available / 2);
            let outer = available.saturating_sub(margin * 2);
            let width = style.width.unwrap_or(outer).min(outer);
            if width == 0 { return y; }
            let x = x.saturating_add(margin);
            let top = y.saturating_add(style.margin);
            let padding = style.padding.min(width / 2);
            let content_width = width.saturating_sub(padding * 2);
            let background = style.background.map(|color| {
                let index = paint.len();
                paint.push(Paint::Fill(rect(x, top, width, 0), color));
                (index, color)
            });
            let mut bottom = top.saturating_add(padding);
            if tag == "br" {
                bottom = bottom.saturating_add(crate::font::LINE_HEIGHT * u32::from(style.font_scale));
            } else {
                for &child in &node.children {
                    bottom = visit(doc, sheet, child, x.saturating_add(padding),
                        bottom, content_width, style.color, style.font_scale, paint);
                }
            }
            bottom = bottom.saturating_add(padding).max(top.saturating_add(style.min_height));
            if let Some((index,color)) = background {
                paint[index] = Paint::Fill(rect(x, top, width, bottom.saturating_sub(top)), color);
            }
            bottom.saturating_add(style.margin)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::parse;
    const BLACK: Color = Color::rgb(0,0,0);
    const WHITE: Color = Color::rgb(255,255,255);
    fn glyph(x:i32,y:i32,ch:char) -> Paint { Paint::Glyph {x,y,ch,scale:1,color:BLACK} }

    #[test] fn nested_box_geometry_and_paint_order() {
        let doc = parse("<div><p>x</p></div>").unwrap();
        let sheet = Sheet::parse("div{margin:4px;padding:2px;background-color:#ffffff;color:#000000}p{margin:1px}").unwrap();
        let result = layout(&doc,&sheet,30);
        assert_eq!(result.height,24);
        assert_eq!(result.paint,vec![
            Paint::Fill(Rect::new(4,4,22,16),WHITE),
            glyph(7,7,'x'),
        ]);
    }
    #[test] fn width_is_bounded_by_parent() {
        let doc = parse("<div><p>abcdefghij</p></div>").unwrap();
        let sheet = Sheet::parse("div{width:20px;padding:3px}p{width:100px;color:#000000}").unwrap();
        let result = layout(&doc,&sheet,100);
        assert_eq!(result.height,56);
        assert_eq!(result.paint.len(),10);
        assert_eq!(result.paint[0],glyph(3,3,'a'));
        assert_eq!(result.paint[9],glyph(9,43,'j'));
    }
    #[test] fn hidden_subtree_has_no_geometry() {
        let doc = parse("<div class='hide'><p>x</p></div><p>y</p>").unwrap();
        let sheet = Sheet::parse(".hide{display:none}p{color:#000000}").unwrap();
        let result = layout(&doc,&sheet,100);
        assert_eq!(result.height,10);
        assert_eq!(result.paint,vec![glyph(0,0,'y')]);
    }
    #[test] fn minimum_height_and_sibling_position() {
        let doc = parse("<div></div><p>x</p>").unwrap();
        let sheet = Sheet::parse("div{min-height:20px;background-color:#ffffff}p{color:#000000}").unwrap();
        assert_eq!(layout(&doc,&sheet,100).paint,vec![Paint::Fill(Rect::new(0,0,100,20),WHITE),glyph(0,20,'x')]);
    }
    #[test] fn metadata_never_contributes_to_paint_or_height() {
        let doc = parse("<!doctype html><html><head><title>Invisible</title><meta charset='utf-8'></head><body><p>x</p></body></html>").unwrap();
        let sheet = Sheet::parse("head{min-height:200px;background-color:#ffffff}title{display:block}p{color:#000000}").unwrap();
        let result = layout(&doc,&sheet,100);
        assert_eq!(result.height,10);
        assert_eq!(result.paint,vec![glyph(0,0,'x')]);
    }
    #[test] fn zero_viewport_has_no_paint() {
        let doc = parse("<p>x</p>").unwrap();
        let sheet = Sheet::parse("p{margin:100px;padding:100px}").unwrap();
        assert!(layout(&doc,&sheet,0).paint.is_empty());
    }
    #[test] fn narrow_viewport_and_large_padding_are_bounded() {
        let doc = parse("<div><p>x</p></div>").unwrap();
        let sheet = Sheet::parse("div{padding:4096px;background-color:#ffffff}").unwrap();
        let result = layout(&doc,&sheet,2);
        assert_eq!(result.paint,vec![Paint::Fill(Rect::new(0,0,2,2),WHITE)]);
    }
    #[test] fn line_break_consumes_vertical_space() {
        let doc = parse("<p>a<br>b</p>").unwrap();
        let sheet = Sheet::parse("p{color:#000000}").unwrap();
        let result = layout(&doc,&sheet,100);
        assert_eq!(result.height,30);
        assert_eq!(result.paint[1],glyph(0,20,'b'));
    }

    #[test] fn font_size_changes_line_height_and_wrap() {
        let doc = parse("<div><p>ab cd</p></div>").unwrap();
        let sheet = Sheet::parse("div{font-size:14px;color:#000000}").unwrap();
        let result = layout(&doc,&sheet,24);
        assert_eq!(result.height,40);
        assert_eq!(result.paint[0],Paint::Glyph{x:0,y:0,ch:'a',scale:2,color:BLACK});
        assert_eq!(result.paint[2],Paint::Glyph{x:0,y:20,ch:'c',scale:2,color:BLACK});
    }
}
