use super::{coord, InlineFlow, LayoutContext};
use crate::{
    dom::{Kind, NodeId},
    font::outline::Typeface,
    raster::{Paint, MAX_SIDE},
    style::{Display, FlexDirection, Style},
};
use taffy::{prelude::*, style::FlexDirection as TaffyDirection};

#[derive(Clone, Copy)]
struct Item {
    id: NodeId,
    style: Style,
    link: Option<NodeId>,
}

impl LayoutContext<'_> {
    pub(super) fn flex(
        &mut self,
        children: &[NodeId],
        style: Style,
        flow: &mut InlineFlow<'_>,
    ) -> Option<()> {
        let mut tree = TaffyTree::<Item>::new();
        let mut items = Vec::new();
        let mut ids = Vec::new();
        for &id in children {
            let node = self.doc.node(id)?;
            let item_style = match &node.kind {
                Kind::Text(text) if !text.trim().is_empty() => Style {
                    color: style.color,
                    font_scale: style.font_scale,
                    ..Style::default()
                },
                Kind::Element { tag, .. } if !matches!(tag.as_str(), "head" | "title" | "meta") => {
                    self.sheet.compute_for_node(
                        &node.kind,
                        style.color,
                        style.font_scale,
                        self.doc.node_style(id),
                    )
                }
                _ => continue,
            };
            if item_style.display == Display::None {
                continue;
            }
            let item = Item {
                id,
                style: item_style,
                link: if node.link_target().is_some() { Some(id) } else { flow.link },
            };
            let margin = |value: Option<u32>| value.map_or(LengthPercentageAuto::Auto, |px| {
                LengthPercentageAuto::Length(px as f32)
            });
            let leaf = tree
                .new_leaf_with_context(
                    taffy::Style {
                        size: Size {
                            width: item_style
                                .width
                                .map_or(Dimension::Auto, |w| Dimension::Length(w as f32)),
                            height: Dimension::Auto,
                        },
                        min_size: Size {
                            width: Dimension::Length(0.0),
                            height: Dimension::Length(item_style.min_height as f32),
                        },
                        max_size: Size {
                            width: item_style.max_width.map_or(Dimension::Auto, |px| Dimension::Length(px as f32)),
                            height: Dimension::Auto,
                        },
                        margin: Rect {
                            left: margin(item_style.margin.left),
                            right: margin(item_style.margin.right),
                            top: margin(item_style.margin.top),
                            bottom: margin(item_style.margin.bottom),
                        },
                        flex_grow: f32::from(item_style.flex_grow),
                        flex_shrink: f32::from(item_style.flex_shrink),
                        ..taffy::Style::default()
                    },
                    item,
                )
                .ok()?;
            items.push(item);
            ids.push(leaf);
        }
        let root = tree
            .new_with_children(
                taffy::Style {
                    display: taffy::style::Display::Flex,
                    size: Size {
                        width: Dimension::Length(flow.width as f32),
                        height: Dimension::Auto,
                    },
                    gap: Size {
                        width: LengthPercentage::Length(style.gap as f32),
                        height: LengthPercentage::Length(style.gap as f32),
                    },
                    flex_direction: match style.flex_direction {
                        FlexDirection::Row => TaffyDirection::Row,
                        FlexDirection::Column => TaffyDirection::Column,
                    },
                    ..taffy::Style::default()
                },
                &ids,
            )
            .ok()?;
        let typeface = flow.typeface;
        tree.compute_layout_with_measure(
            root,
            Size {
                width: AvailableSpace::Definite(flow.width as f32),
                height: AvailableSpace::MaxContent,
            },
            |known, available, _, item, _| {
                if let (Some(width), Some(height)) = (known.width, known.height) {
                    return Size { width, height };
                }
                let Some(&mut item) = item else {
                    return Size::ZERO;
                };
                let width = known
                    .width
                    .or(match available.width {
                        AvailableSpace::Definite(width) => Some(width),
                        _ => None,
                    })
                    .map_or(MAX_SIDE, rounded);
                let (measured_width, height) = self.measure_flex_item(item, width, typeface);
                Size {
                    width: known.width.unwrap_or(measured_width as f32),
                    height: known.height.unwrap_or(height as f32),
                }
            },
        )
        .ok()?;

        // Read all boxes before emitting any paint so fallback cannot double-paint.
        let boxes = ids
            .iter()
            .map(|&id| tree.layout(id).copied())
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let height = rounded(tree.layout(root).ok()?.size.height);
        for (mut item, bounds) in items.into_iter().zip(boxes) {
            let x = flow.x.saturating_add(rounded(bounds.location.x));
            let y = flow.y.saturating_add(rounded(bounds.location.y));
            let width = rounded(bounds.size.width).min(MAX_SIDE);
            item.style.min_height = item.style.min_height.max(rounded(bounds.size.height));
            self.paint_flex_item(item, x, y, width, typeface);
        }
        flow.y = flow.y.saturating_add(height);
        Some(())
    }

    fn measure_flex_item(&self, mut item: Item, width: u32, typeface: Typeface<'_>) -> (u32, u32) {
        let mut measure = LayoutContext {
            doc: self.doc,
            sheet: self.sheet,
            paint: Vec::new(),
            measuring: true,
        };
        item.style.background = None;
        let bottom = measure.paint_flex_item(item, 0, 0, width, typeface);
        let right = measure
            .paint
            .iter()
            .map(|command| match command {
                Paint::Glyph { x, ch, scale, .. } => {
                    x.saturating_add(coord(typeface.advance(*ch, *scale)))
                }
                Paint::Fill(rect, _) => rect.x.saturating_add(coord(rect.width)),
                Paint::Image { x, width, .. } => x.saturating_add(coord(*width)),
                Paint::Clear(_) | Paint::LinkArea(..) => 0,
            })
            .max()
            .unwrap_or(0)
            .max(0) as u32;
        (right.saturating_add(item.style.padding).min(width), bottom)
    }

    fn paint_flex_item(
        &mut self,
        item: Item,
        x: u32,
        y: u32,
        width: u32,
        typeface: Typeface<'_>,
    ) -> u32 {
        if width == 0 {
            return y;
        }
        let node = self.doc.node(item.id).expect("document-owned flex item");
        if let Kind::Element { tag, .. } = &node.kind {
            if !matches!(tag.as_str(), "img" | "br") {
                return self.block_at(&node.children, item.style, x, y, width, typeface, item.link);
            }
        }
        let mut flow = InlineFlow::new(x, y, width, typeface);
        flow.link = item.link;
        self.visit(item.id, item.style, &mut flow);
        flow.flush_line(&mut self.paint);
        flow.y
    }
}

fn rounded(value: f32) -> u32 {
    value.round().max(0.0) as u32
}
