//! Restricted CSS-like stylesheet for embedded laboratory documents only.
use crate::{dom::Kind, raster::Color};

pub const MAX_CSS: usize = 16 * 1024;
pub const MAX_RULES: usize = 128;
pub const MAX_LENGTH: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssError { Limit, Syntax, UnsupportedSelector, UnsupportedProperty, InvalidValue }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub color: Color,
    pub background: Option<Color>,
    pub width: Option<u32>,
    pub min_height: u32,
    pub margin: u32,
    pub padding: u32,
    pub hidden: bool,
    pub font_scale: u8,
}
impl Default for Style {
    fn default() -> Self {
        Self { color: Color::rgb(51, 65, 85), background: None, width: None,
            min_height: 0, margin: 0, padding: 0, hidden: false, font_scale: 1 }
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
    fn specificity(&self) -> u8 { match self { Self::Tag(_) => 1, Self::Class(_) => 2, Self::Id(_) => 3 } }
    fn matches(&self, kind: &Kind) -> bool {
        let Kind::Element { tag, attributes } = kind else { return false; };
        match self {
            Self::Tag(s) => tag == s,
            Self::Id(s) => attributes.iter().any(|(k,v)| k == "id" && v == s),
            Self::Class(s) => attributes.iter().any(|(k,v)| k == "class" && v.split_ascii_whitespace().any(|c| c == s)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Declaration {
    Color(Color), Background(Option<Color>), Width(Option<u32>),
    MinHeight(u32), Margin(u32), Padding(u32), Hidden(bool), FontScale(u8),
}
impl Declaration {
    fn property(self) -> usize {
        match self { Self::Color(_) => 0, Self::Background(_) => 1, Self::Width(_) => 2,
            Self::MinHeight(_) => 3, Self::Margin(_) => 4, Self::Padding(_) => 5, Self::Hidden(_) => 6, Self::FontScale(_) => 7 }
    }
    fn apply(self, s: &mut Style) {
        match self { Self::Color(v) => s.color = v, Self::Background(v) => s.background = v,
            Self::Width(v) => s.width = v, Self::MinHeight(v) => s.min_height = v,
            Self::Margin(v) => s.margin = v, Self::Padding(v) => s.padding = v, Self::Hidden(v) => s.hidden = v, Self::FontScale(v) => s.font_scale = v }
    }
}
fn color(s: &str) -> Result<Color, CssError> {
    let v = s.strip_prefix('#').ok_or(CssError::InvalidValue)?;
    if v.len() != 6 || !v.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(CssError::InvalidValue); }
    let n = u32::from_str_radix(v,16).map_err(|_| CssError::InvalidValue)?;
    Ok(Color::rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}
fn length(s: &str) -> Result<u32, CssError> {
    if s == "0" { return Ok(0); }
    let n = s.strip_suffix("px").ok_or(CssError::InvalidValue)?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) { return Err(CssError::InvalidValue); }
    let n: u32 = n.parse().map_err(|_| CssError::InvalidValue)?;
    if n > MAX_LENGTH { return Err(CssError::InvalidValue); }
    Ok(n)
}
fn declaration(s: &str) -> Result<Declaration, CssError> {
    let (key, value) = s.split_once(':').ok_or(CssError::Syntax)?;
    let value = value.trim();
    Ok(match key.trim() {
        "color" => Declaration::Color(color(value)?),
        "background-color" => Declaration::Background(if value == "transparent" { None } else { Some(color(value)?) }),
        "width" => Declaration::Width(if value == "auto" { None } else { Some(length(value)?) }),
        "min-height" => Declaration::MinHeight(length(value)?),
        "margin" => Declaration::Margin(length(value)?),
        "padding" => Declaration::Padding(length(value)?),
        "font-size" => Declaration::FontScale(match length(value)? { 7 => 1, 14 => 2, 21 => 3, 28 => 4, _ => return Err(CssError::InvalidValue) }),
        "display" => Declaration::Hidden(match value { "none" => true, "block" => false, _ => return Err(CssError::InvalidValue) }),
        _ => return Err(CssError::UnsupportedProperty),
    })
}
#[derive(Debug, Clone)]
struct Rule { selector: Selector, declarations: Vec<Declaration> }
#[derive(Debug, Clone)]
pub struct Sheet { rules: Vec<Rule> }

impl Sheet {
    pub fn parse(source: &str) -> Result<Self, CssError> {
        if source.len() > MAX_CSS { return Err(CssError::Limit); }
        let mut rules = Vec::new();
        let mut rest = source.trim();
        while !rest.is_empty() {
            if rules.len() >= MAX_RULES { return Err(CssError::Limit); }
            let (selector, tail) = rest.split_once('{').ok_or(CssError::Syntax)?;
            let (body, next) = tail.split_once('}').ok_or(CssError::Syntax)?;
            let selector = Selector::parse(selector.trim())?;
            let mut declarations = Vec::new();
            for d in body.split(';').map(str::trim).filter(|d| !d.is_empty()) {
                if declarations.len() >= 32 { return Err(CssError::Limit); }
                declarations.push(declaration(d)?);
            }
            rules.push(Rule { selector, declarations });
            rest = next.trim();
        }
        Ok(Self { rules })
    }
    /// Author rules only. Color and bitmap font scale inherit.
    pub fn compute(&self, kind: &Kind, inherited: Color) -> Style {
        self.compute_inherited(kind, inherited, 1)
    }

    pub fn compute_inherited(&self, kind: &Kind, inherited: Color, font_scale: u8) -> Style {
        let mut style = Style { color: inherited, font_scale: font_scale.clamp(1,4), ..Style::default() };
        let mut ranks = [0; 8];
        for rule in &self.rules {
            if !rule.selector.matches(kind) { continue; }
            let rank = rule.selector.specificity();
            for &d in &rule.declarations {
                let index = d.property();
                if rank >= ranks[index] { d.apply(&mut style); ranks[index] = rank; }
            }
        }
        style
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn el() -> Kind { Kind::Element { tag: "p".into(), attributes: vec![("id".into(),"one".into()),("class".into(),"a b".into())] } }
    #[test] fn specificity_per_property() {
        let s = Sheet::parse("#one{color:#ff0000} .b{color:#00ff00;padding:8px} p{color:#0000ff;margin:2px}").unwrap().compute(&el(),Color::rgb(0,0,0));
        assert_eq!(s.color,Color::rgb(255,0,0)); assert_eq!(s.padding,8); assert_eq!(s.margin,2);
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
        assert!(!s.hidden); assert_eq!(s.background,Some(Color::rgb(255,255,255)));
    }
    #[test] fn reset_and_hide() {
        let s = Sheet::parse("p{width:12px;background-color:#ffffff}p{width:auto;background-color:transparent;display:none}").unwrap().compute(&el(),Color::rgb(0,0,0));
        assert!(s.hidden); assert_eq!(s.width,None); assert_eq!(s.background,None);
    }
    #[test] fn rejects_unsupported_syntax() {
        for source in ["p a{color:#ffffff}","p{width:50%}","p{width:-1px}","p{color:#ééé}","p{position:absolute}","p{display:flex}","p{width:4097px}","p{color:#ffffff"] {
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
