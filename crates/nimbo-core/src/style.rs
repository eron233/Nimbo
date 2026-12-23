//! Restricted CSS-like stylesheet for embedded laboratory documents only.
use crate::{dom::Kind, raster::Color};
use cssparser::color::{clamp_unit_f32, parse_hash_color, parse_named_color};

pub(crate) mod author;

const PROPERTY_COUNT: usize = 16;

pub const MAX_CSS: usize = 16 * 1024;
pub const MAX_RULES: usize = 128;
pub const MAX_LENGTH: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssError { Limit, Syntax, UnsupportedSelector, UnsupportedProperty, InvalidValue }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display { Default, None, Block, Inline, Flex }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection { Row, Column }

/// Computed margins in pixels. An absent value is CSS auto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub top: Option<u32>,
    pub right: Option<u32>,
    pub bottom: Option<u32>,
    pub left: Option<u32>,
}

impl Default for Margins {
    fn default() -> Self {
        Self { top: Some(0), right: Some(0), bottom: Some(0), left: Some(0) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub color: Color,
    pub background: Option<Color>,
    pub width: Option<u32>,
    pub max_width: Option<u32>,
    pub min_height: u32,
    pub margin: Margins,
    pub padding: u32,
    pub display: Display,
    pub font_scale: u8,
    pub flex_direction: FlexDirection,
    pub flex_grow: u8,
    pub flex_shrink: u8,
    pub gap: u32,
}
impl Default for Style {
    fn default() -> Self {
        Self { color: Color::rgb(51, 65, 85), background: None, width: None, max_width: None,
            min_height: 0, margin: Margins::default(), padding: 0, display: Display::Default, font_scale: 1, flex_direction: FlexDirection::Row,
            flex_grow: 0, flex_shrink: 1, gap: 0 }
    }
}
#[derive(Debug, Clone)]
enum Selector { Tag(String), Class(String), Id(String) }
impl Selector {
    fn parse(s: &str) -> Result<Self, CssError> {
        let (kind, name) = match s.as_bytes().first() {
            Some(b'.') => (1, &s[1..]), Some(b'#') => (2, &s[1..]), _ => (0, s),
        };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(CssError::UnsupportedSelector);
        }
        Ok(match kind { 1 => Self::Class(name.into()), 2 => Self::Id(name.into()),
            _ => Self::Tag(name.to_ascii_lowercase()) })
    }
    // Match the specificity encoding of the author selector engine.
    fn specificity(&self) -> u32 { match self { Self::Tag(_) => 1, Self::Class(_) => 1 << 10, Self::Id(_) => 1 << 20 } }
    fn matches(&self, kind: &Kind) -> bool {
        let Kind::Element { tag, attributes } = kind else { return false; };
        match self {
            Self::Tag(s) => tag == s,
            Self::Id(s) => attributes.iter().any(|(k,v)| k == "id" && v == s),
            Self::Class(s) => attributes.iter().any(|(k,v)| k == "class" && v.split_ascii_whitespace().any(|c| c == s)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side { Top, Right, Bottom, Left }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Declaration {
    Color(Color), Background(Option<Color>), Width(Option<u32>), MaxWidth(Option<u32>),
    MinHeight(u32), Margin(Side, Option<u32>), Padding(u32), Display(Display), FontScale(u8),
    FlexDirection(FlexDirection), FlexGrow(u8), FlexShrink(u8), Gap(u32),
}
impl Declaration {
    fn property(self) -> usize {
        match self { Self::Color(_) => 0, Self::Background(_) => 1, Self::Width(_) => 2,
            Self::MinHeight(_) => 3, Self::MaxWidth(_) => 4, Self::Padding(_) => 5, Self::Display(_) => 6, Self::FontScale(_) => 7,
            Self::FlexDirection(_) => 8, Self::FlexGrow(_) => 9, Self::FlexShrink(_) => 10, Self::Gap(_) => 11,
            Self::Margin(side, _) => 12 + side as usize }
    }
    fn apply(self, s: &mut Style) {
        match self { Self::Color(v) => s.color = v, Self::Background(v) => s.background = v,
            Self::Width(v) => s.width = v, Self::MaxWidth(v) => s.max_width = v, Self::MinHeight(v) => s.min_height = v,
            Self::Margin(side, value) => match side {
                Side::Top => s.margin.top = value,
                Side::Right => s.margin.right = value,
                Side::Bottom => s.margin.bottom = value,
                Side::Left => s.margin.left = value,
            },
            Self::Padding(v) => s.padding = v, Self::Display(v) => s.display = v, Self::FontScale(v) => s.font_scale = v,
            Self::FlexDirection(v) => s.flex_direction = v, Self::FlexGrow(v) => s.flex_grow = v,
            Self::FlexShrink(v) => s.flex_shrink = v, Self::Gap(v) => s.gap = v }
    }
}
fn color(s: &str) -> Result<Color, CssError> {
    if s == "transparent" { return Ok(Color::rgba(0, 0, 0, 0)); }
    if let Some(hex) = s.strip_prefix('#') {
        let (r, g, b, alpha) = parse_hash_color(hex.as_bytes()).map_err(|_| CssError::InvalidValue)?;
        return Ok(Color::rgba(r, g, b, clamp_unit_f32(alpha)));
    }
    let (r, g, b) = parse_named_color(s).map_err(|_| CssError::InvalidValue)?;
    Ok(Color::rgb(r, g, b))
}
fn length(s: &str) -> Result<u32, CssError> {
    if s == "0" { return Ok(0); }
    let n = s.strip_suffix("px").ok_or(CssError::InvalidValue)?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) { return Err(CssError::InvalidValue); }
    let n: u32 = n.parse().map_err(|_| CssError::InvalidValue)?;
    if n > MAX_LENGTH { return Err(CssError::InvalidValue); }
    Ok(n)
}
fn margin_value(value: &str) -> Result<Option<u32>, CssError> {
    if value == "auto" { Ok(None) } else { length(value).map(Some) }
}

fn margin_shorthand(values: impl IntoIterator<Item = Result<Option<u32>, CssError>>) -> Result<[Declaration; 4], CssError> {
    let mut values = values.into_iter();
    let top = values.next().ok_or(CssError::InvalidValue)??;
    let right = values.next().transpose()?.unwrap_or(top);
    let bottom = values.next().transpose()?.unwrap_or(top);
    let left = values.next().transpose()?.unwrap_or(right);
    if values.next().is_some() { return Err(CssError::InvalidValue); }
    Ok([
        Declaration::Margin(Side::Top, top),
        Declaration::Margin(Side::Right, right),
        Declaration::Margin(Side::Bottom, bottom),
        Declaration::Margin(Side::Left, left),
    ])
}

fn flex_factor(value: &str) -> Result<u8, CssError> {
    value.parse::<u8>().ok().filter(|factor| *factor <= 20).ok_or(CssError::InvalidValue)
}

fn property_value(key: &str, value: &str) -> Result<Declaration, CssError> {
    Ok(match key {
        "color" => Declaration::Color(color(value)?),
        // The shorthand accepts only its color layer; images and positions are rejected.
        "background" if value == "none" => Declaration::Background(None),
        "background-color" | "background" => Declaration::Background(if value == "transparent" { None } else { Some(color(value)?) }),
        "width" => Declaration::Width(if value == "auto" { None } else { Some(length(value)?) }),
        "max-width" => Declaration::MaxWidth(if value == "none" { None } else { Some(length(value)?) }),
        "min-height" => Declaration::MinHeight(length(value)?),
        "margin-top" => Declaration::Margin(Side::Top, margin_value(value)?),
        "margin-right" => Declaration::Margin(Side::Right, margin_value(value)?),
        "margin-bottom" => Declaration::Margin(Side::Bottom, margin_value(value)?),
        "margin-left" => Declaration::Margin(Side::Left, margin_value(value)?),
        "padding" => Declaration::Padding(length(value)?),
        "font-size" => Declaration::FontScale(match length(value)? { 7 => 1, 14 => 2, 21 => 3, 28 => 4, _ => return Err(CssError::InvalidValue) }),
        "display" => Declaration::Display(match value { "none" => Display::None, "block" => Display::Block, "inline" => Display::Inline, "flex" => Display::Flex, _ => return Err(CssError::InvalidValue) }),
        "flex-direction" => Declaration::FlexDirection(match value {
            "row" => FlexDirection::Row,
            "column" => FlexDirection::Column,
            _ => return Err(CssError::InvalidValue),
        }),
        "flex-grow" => Declaration::FlexGrow(flex_factor(value)?),
        "flex-shrink" => Declaration::FlexShrink(flex_factor(value)?),
        "gap" => Declaration::Gap(length(value)?),
        _ => return Err(CssError::UnsupportedProperty),
    })
}
pub(crate) struct CssBudget(usize);

impl Default for CssBudget {
    fn default() -> Self { Self(MAX_CSS) }
}

impl CssBudget {
    fn spend(&mut self, bytes: usize) -> Result<(), CssError> {
        self.0 = self.0.checked_sub(bytes).ok_or(CssError::Limit)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NodeStyles(Vec<((bool, u32), Declaration)>);

#[derive(Debug, Clone)]
struct Rule { selector: Selector, declarations: Vec<Declaration> }
#[derive(Debug, Clone, Default)]
pub struct Sheet { rules: Vec<Rule> }

impl Sheet {
    pub fn parse(source: &str) -> Result<Self, CssError> {
        if source.len() > MAX_CSS { return Err(CssError::Limit); }
        let mut rules = Vec::new();
        append_rules(source, &mut rules)?;
        Ok(Self { rules })
    }

    /// Author rules only. Color and bitmap font scale inherit.
    pub fn compute(&self, kind: &Kind, inherited: Color) -> Style {
        self.compute_inherited(kind, inherited, 1)
    }

    pub fn compute_inherited(&self, kind: &Kind, inherited: Color, font_scale: u8) -> Style {
        self.compute_for_node(kind, inherited, font_scale, None)
    }

    pub(crate) fn compute_for_node(
        &self, kind: &Kind, inherited: Color, font_scale: u8, node_styles: Option<&NodeStyles>,
    ) -> Style {
        let mut style = Style { color: inherited, font_scale: font_scale.clamp(1,4), ..Style::default() };
        let mut ranks = [(false, 0); PROPERTY_COUNT];
        for rule in &self.rules {
            if !rule.selector.matches(kind) { continue; }
            let rank = (false, rule.selector.specificity());
            for &declaration in &rule.declarations {
                let index = declaration.property();
                if rank >= ranks[index] {
                    declaration.apply(&mut style);
                    ranks[index] = rank;
                }
            }
        }
        if let Some(node_styles) = node_styles {
            for &(rank, declaration) in &node_styles.0 {
                if rank >= ranks[declaration.property()] {
                    declaration.apply(&mut style);
                }
            }
        }
        style
    }
}

fn append_rules(source: &str, rules: &mut Vec<Rule>) -> Result<(), CssError> {
    let mut rest = source.trim();
    while !rest.is_empty() {
        if rules.len() >= MAX_RULES {
            return Err(CssError::Limit);
        }
        let (selector, tail) = rest.split_once('{').ok_or(CssError::Syntax)?;
        let (body, next) = tail.split_once('}').ok_or(CssError::Syntax)?;
        let selector = Selector::parse(selector.trim())?;
        let mut declarations = Vec::new();
        for (index, part) in body.split(';').map(str::trim).filter(|part| !part.is_empty()).enumerate() {
            if index >= 32 {
                return Err(CssError::Limit);
            }
            let (key, value) = part.split_once(':').ok_or(CssError::Syntax)?;
            if key.trim() == "margin" {
                declarations.extend(margin_shorthand(value.split_ascii_whitespace().map(margin_value))?);
            } else {
                declarations.push(property_value(key.trim(), value.trim())?);
            }
        }
        rules.push(Rule { selector, declarations });
        rest = next.trim();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn el() -> Kind { Kind::Element { tag: "p".into(), attributes: vec![("id".into(),"one".into()),("class".into(),"a b".into())] } }
    #[test] fn specificity_per_property() {
        let s = Sheet::parse("#one{color:#ff0000} .b{color:#00ff00;padding:8px} p{color:#0000ff;margin:2px}").unwrap().compute(&el(),Color::rgb(0,0,0));
        assert_eq!(s.color,Color::rgb(255,0,0)); assert_eq!(s.padding,8);
        assert_eq!(s.margin, Margins { top: Some(2), right: Some(2), bottom: Some(2), left: Some(2) });
    }
    #[test] fn source_order_and_duplicate_property() {
        let s = Sheet::parse(".a{width:4px;width:8px}.b{width:9px}").unwrap().compute(&el(),Color::rgb(0,0,0));
        assert_eq!(s.width,Some(9));
    }
    #[test] fn inherits_color_only() {
        let color = Color::rgb(1,2,3);
        let s = Sheet::parse("div{padding:8px}").unwrap().compute(&el(),color);
        assert_eq!(s.color,color); assert_eq!(s.padding,0); assert_eq!(s.background,None);
    }
    #[test] fn class_matching_uses_tokens() {
        let s = Sheet::parse(".ab{display:none}.b{background-color:#ffffff}").unwrap().compute(&el(),Color::rgb(0,0,0));
        assert_ne!(s.display, Display::None); assert_eq!(s.background,Some(Color::rgb(255,255,255)));
    }
    #[test] fn reset_and_hide() {
        let s = Sheet::parse("p{width:12px;background-color:#ffffff}p{width:auto;background-color:transparent;display:none}").unwrap().compute(&el(),Color::rgb(0,0,0));
        assert_eq!(s.display, Display::None); assert_eq!(s.width,None); assert_eq!(s.background,None);
    }
    #[test] fn rejects_unsupported_syntax() {
        for source in ["p a{color:#ffffff}","p{width:50%}","p{width:-1px}","p{color:#ééé}","p{position:absolute}","p{width:4097px}","p{color:#ffffff"] {
            assert!(Sheet::parse(source).is_err(),"{source}");
        }
    }
    #[test] fn bounds_stylesheets() {
        assert_eq!(Sheet::parse(&" ".repeat(MAX_CSS+1)).unwrap_err(),CssError::Limit);
        assert_eq!(Sheet::parse(&"p{}".repeat(MAX_RULES+1)).unwrap_err(),CssError::Limit);
    }

    #[test] fn font_size_inheritance_and_override() {
        let sheet = Sheet::parse("p{font-size:14px}").unwrap();
        assert_eq!(sheet.compute_inherited(&el(),Color::rgb(0,0,0),3).font_scale,2);
        assert_eq!(Sheet::parse("").unwrap().compute_inherited(&el(),Color::rgb(0,0,0),3).font_scale,3);
        assert!(Sheet::parse("p{font-size:13px}").is_err());
    }
}
