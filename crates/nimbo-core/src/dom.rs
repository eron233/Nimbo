//! Laboratory DOM, with a restricted fixture parser and an inert HTML5 projection.
use crate::{style::NodeStyles, Page};

mod html5;
mod images;
pub(crate) use images::EmbeddedImage;
pub use html5::{parse_static_html5, parse_styled_html5, StyledHtmlError};

// Omitted end tags and an unquoted attribute exercise the HTML5 tree builder.
pub const TRANSPORT_FIXTURE: &str = concat!(
    "<!doctype html>",
    "<style>p{color:#0000ff;background-color:#000000}main > p.note[data-lab]{color:rgb(255 0 0)!important}em.accent{color:lime}</style>",
    "<style>/* screen */ p,#unused{color:#00ff00!important;unknown:value;background-color:#00ffff;padding:0}</style>",
    "<main><p id=status class=note data-lab style='padding:2px'>",
    "<img alt='' src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAYAAACzzX7wAAAAF0lEQVR4nGP4z/D/PzJmYGBoQMG0VwAAj4030QDEPosAAAAASUVORK5CYII='>",
    "Nimbo <em class=accent>transmissão</em> local",
    "<section style='display:flex;gap:4px'>",
    "<div style='width:12px;min-height:5px;background-color:#ed8000'></div>",
    "<div style='width:12px;min-height:5px;background-color:#7733dd'></div></section>",
    "<div style='margin:2px auto;max-width:40px;min-height:3px;background-color:#6655aa'></div>",
    "<div style='min-height:80px'></div>",
    "<a href='nimbo://about' style='display:block;min-height:12px;background-color:#117744;color:#ffffff'>Sobre</a>",
);

pub const MAX_SOURCE: usize = 64 * 1024;
pub const MAX_NODES: usize = 4096;
pub const MAX_DEPTH: usize = 64;
pub const MAX_ATTRIBUTES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeId(usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Document,
    Element { tag: String, attributes: Vec<(String, String)> },
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: Kind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

impl Node {
    pub(crate) fn link_target(&self) -> Option<&str> {
        let Kind::Element { tag, attributes } = &self.kind else { return None };
        if tag != "a" { return None; }
        attributes.iter().find_map(|(name, value)| (name == "href").then_some(value.as_str()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    nodes: Vec<Node>,
    node_styles: Vec<(NodeId, NodeStyles)>,
    images: Vec<(NodeId, EmbeddedImage)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    SourceLimit,
    NodeLimit,
    DepthLimit,
    AttributeLimit,
    Syntax,
    UnsupportedTag,
    UnsupportedAttribute,
    DuplicateAttribute,
    InvalidEntity,
    MismatchedTag,
    UnclosedTag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationError { Missing, Ambiguous, NotSimpleText, Limit }

impl Document {
    fn new() -> Self {
        Self { nodes: vec![Node { kind: Kind::Document, parent: None, children: Vec::new() }], node_styles: Vec::new(), images: Vec::new() }
    }

    pub fn root(&self) -> NodeId { NodeId(0) }
    pub fn node(&self, id: NodeId) -> Option<&Node> { self.nodes.get(id.0) }
    pub(crate) fn node_style(&self, id: NodeId) -> Option<&NodeStyles> {
        let index = self.node_styles.binary_search_by_key(&id, |entry| entry.0).ok()?;
        Some(&self.node_styles[index].1)
    }
    pub(crate) fn image(&self, id: NodeId) -> Option<&EmbeddedImage> {
        let index = self.images.binary_search_by_key(&id, |entry| entry.0).ok()?;
        Some(&self.images[index].1)
    }
    pub fn len(&self) -> usize { self.nodes.len() }
    pub fn is_empty(&self) -> bool { self.nodes.len() == 1 }

    fn append(&mut self, parent: NodeId, kind: Kind) -> Result<NodeId, ParseError> {
        if self.nodes.len() >= MAX_NODES { return Err(ParseError::NodeLimit); }
        let id = NodeId(self.nodes.len());
        self.nodes.push(Node { kind, parent: Some(parent), children: Vec::new() });
        self.nodes[parent.0].children.push(id);
        Ok(id)
    }

    fn simple_text_child(&self, id: &str) -> Result<NodeId, MutationError> {
        let mut matches = self.nodes.iter().filter(|n| matches!(&n.kind,
            Kind::Element { attributes, .. } if attributes.iter().any(|(k,v)| k == "id" && v == id)));
        let node = matches.next().ok_or(MutationError::Missing)?;
        if matches.next().is_some() { return Err(MutationError::Ambiguous); }
        if node.children.len() != 1 { return Err(MutationError::NotSimpleText); }
        let child = node.children[0];
        if !matches!(&self.nodes[child.0].kind, Kind::Text(_)) { return Err(MutationError::NotSimpleText); }
        Ok(child)
    }

    pub fn simple_text(&self, id: &str) -> Result<&str, MutationError> {
        let child = self.simple_text_child(id)?;
        match &self.nodes[child.0].kind {
            Kind::Text(text) => Ok(text),
            _ => Err(MutationError::NotSimpleText),
        }
    }

    /// Replace the single existing text child of a uniquely identified element.
    /// Literal text only; never reparse the result as markup.
    pub fn replace_simple_text(&mut self, id: &str, value: &str) -> Result<(), MutationError> {
        if value.len() > 4096 || value.contains('\0') { return Err(MutationError::Limit); }
        let child = self.simple_text_child(id)?;
        let Kind::Text(old) = &self.nodes[child.0].kind else { return Err(MutationError::NotSimpleText); };
        let total: usize = self.nodes.iter().map(|n| match &n.kind { Kind::Text(t) => t.len(), _ => 0 }).sum();
        if total - old.len() + value.len() > MAX_SOURCE { return Err(MutationError::Limit); }
        self.nodes[child.0].kind = Kind::Text(value.into());
        Ok(())
    }

    /// Read the first title from a document head. This is metadata, never markup.
    pub fn document_title(&self) -> Option<String> {
        let node = self.nodes.iter().find(|n| matches!(&n.kind, Kind::Element { tag, .. } if tag == "title") && n.parent.is_some_and(|p| matches!(&self.nodes[p.0].kind, Kind::Element { tag, .. } if tag == "head")))?;
        let mut text = String::new();
        for &child in &node.children {
            if let Kind::Text(value) = &self.nodes[child.0].kind { text.push_str(value); }
        }
        Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// A plain-text projection for the native lab, not HTML innerText.
    pub fn display_text(&self) -> String {
        fn visit(doc: &Document, id: NodeId, text: &mut String) {
            let node = &doc.nodes[id.0];
            match &node.kind {
                Kind::Text(s) => text.push_str(s),
                Kind::Element { tag, .. } if matches!(tag.as_str(), "head" | "title" | "meta") => {},
                Kind::Element { tag, .. } if tag == "br" => text.push('\n'),
                _ => {
                    for &child in &node.children { visit(doc, child, text); }
                    if let Kind::Element { tag, .. } = &node.kind {
                        if matches!(tag.as_str(), "h1" | "h2" | "p" | "div" | "li") && !text.ends_with('\n') {
                            text.push('\n');
                        }
                    }
                }
            }
        }
        let mut text = String::new();
        visit(self, self.root(), &mut text);
        text.trim_end_matches('\n').replace('\n', "\r\n")
    }

    pub fn block_count(&self) -> usize {
        self.nodes.iter().filter(|node| matches!(&node.kind,
            Kind::Element { tag, .. } if matches!(tag.as_str(), "h1" | "h2" | "p" | "li")
        )).count()
    }
}

fn allowed_tag(tag: &str) -> bool {
    matches!(tag, "html" | "head" | "title" | "meta" | "body" | "main" | "section" | "div" | "h1" | "h2" |
        "p" | "span" | "strong" | "em" | "ul" | "ol" | "li" | "br")
}

fn decode(text: &str) -> Result<String, ParseError> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        rest = &rest[index + 1..];
        let end = rest.find(';').ok_or(ParseError::InvalidEntity)?;
        let value = match &rest[..end] {
            "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'',
            "nbsp" => '\u{00a0}',
            entity if entity.starts_with('#') => {
                let digits = &entity[1..];
                let (radix, digits) = if let Some(hex) = digits.strip_prefix('x').or_else(|| digits.strip_prefix('X')) {
                    (16, hex)
                } else { (10, digits) };
                if digits.is_empty() || digits.len() > 8 ||
                    !digits.bytes().all(|b| if radix == 16 { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }) {
                    return Err(ParseError::InvalidEntity);
                }
                let value = u32::from_str_radix(digits, radix).map_err(|_| ParseError::InvalidEntity)?;
                char::from_u32(value).filter(|ch| !ch.is_control() || matches!(*ch, '\t' | '\n' | '\r'))
                    .ok_or(ParseError::InvalidEntity)?
            }
            _ => return Err(ParseError::InvalidEntity),
        };
        out.push(value);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

struct Cursor<'a> { source: &'a str, pos: usize }
impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str { &self.source[self.pos..] }
    fn byte(&self) -> Option<u8> { self.source.as_bytes().get(self.pos).copied() }
    fn eat(&mut self, byte: u8) -> bool {
        if self.byte() == Some(byte) { self.pos += 1; true } else { false }
    }
    fn space(&mut self) {
        while self.byte().is_some_and(|b| b.is_ascii_whitespace()) { self.pos += 1; }
    }
    fn name(&mut self) -> Result<String, ParseError> {
        let start = self.pos;
        if !self.byte().is_some_and(|b| b.is_ascii_alphabetic()) { return Err(ParseError::Syntax); }
        while self.byte().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'-') { self.pos += 1; }
        Ok(self.source[start..self.pos].to_ascii_lowercase())
    }
    fn quoted(&mut self) -> Result<String, ParseError> {
        let quote = self.byte().filter(|b| *b == b'\'' || *b == b'"').ok_or(ParseError::Syntax)?;
        self.pos += 1;
        let end = self.rest().find(char::from(quote)).ok_or(ParseError::Syntax)?;
        let value = decode(&self.rest()[..end])?;
        self.pos += end + 1;
        Ok(value)
    }
}

/// Parses a deliberately narrow, balanced subset with quoted id/class/title attributes.
/// No script, style, URL attributes, event handlers, external resources or error recovery.
pub fn parse(source: &str) -> Result<Document, ParseError> {
    if source.len() > MAX_SOURCE { return Err(ParseError::SourceLimit); }
    if source.contains('\0') { return Err(ParseError::Syntax); }
    let mut c = Cursor { source, pos: 0 };
    let mut doc = Document::new();
    let mut stack = vec![doc.root()];
    let mut doctype_seen = false;
    while !c.rest().is_empty() {
        let parent = *stack.last().ok_or(ParseError::Syntax)?;
        if !c.eat(b'<') {
            let end = c.rest().find('<').unwrap_or(c.rest().len());
            let text = decode(&c.rest()[..end])?;
            c.pos += end;
            if !text.trim().is_empty() { doc.append(parent, Kind::Text(text))?; }
            continue;
        }
        if c.rest().starts_with("!--") {
            let end = c.rest()[3..].find("-->").ok_or(ParseError::Syntax)?;
            c.pos += 3 + end + 3;
            continue;
        }
        // Laboratory subset: exactly the modern HTML declaration, before any nodes.
        // No external DTD, public/system identifiers, or entity declarations.
        if c.rest().as_bytes().get(..14).is_some_and(|s| s.eq_ignore_ascii_case(b"!doctype html>")) {
            if doctype_seen || !doc.is_empty() || stack.len() != 1 { return Err(ParseError::Syntax); }
            doctype_seen = true;
            c.pos += 14;
            continue;
        }
        if c.eat(b'/') {
            let tag = c.name()?;
            c.space();
            if !c.eat(b'>') { return Err(ParseError::Syntax); }
            if !matches!(&doc.nodes[parent.0].kind, Kind::Element { tag: current, .. } if current == &tag) {
                return Err(ParseError::MismatchedTag);
            }
            stack.pop();
            continue;
        }
        let tag = c.name()?;
        if !allowed_tag(&tag) { return Err(ParseError::UnsupportedTag); }
        let parent_tag = match &doc.nodes[parent.0].kind {
            Kind::Element { tag, .. } => Some(tag.as_str()),
            _ => None,
        };
        if parent_tag == Some("title") ||
            (parent_tag == Some("head") && !matches!(tag.as_str(), "title" | "meta")) ||
            (matches!(tag.as_str(), "title" | "meta") && parent_tag != Some("head")) ||
            (tag == "head" && parent_tag != Some("html")) {
            return Err(ParseError::Syntax);
        }
        let mut attributes = Vec::<(String, String)>::new();
        let self_closed;
        loop {
            let before = c.pos;
            c.space();
            if c.eat(b'>') { self_closed = false; break; }
            if c.eat(b'/') {
                if !c.eat(b'>') { return Err(ParseError::Syntax); }
                self_closed = true; break;
            }
            if c.pos == before { return Err(ParseError::Syntax); }
            if attributes.len() >= MAX_ATTRIBUTES { return Err(ParseError::AttributeLimit); }
            let name = c.name()?;
            if !(matches!(name.as_str(), "id" | "class" | "title") ||
                (tag == "html" && name == "lang") ||
                (tag == "meta" && matches!(name.as_str(), "charset" | "name" | "content"))) {
                return Err(ParseError::UnsupportedAttribute);
            }
            if attributes.iter().any(|(n, _)| n == &name) { return Err(ParseError::DuplicateAttribute); }
            c.space();
            if !c.eat(b'=') { return Err(ParseError::Syntax); }
            c.space();
            let value = c.quoted()?;
            attributes.push((name, value));
        }
        let leaf = matches!(tag.as_str(), "br" | "meta");
        if self_closed && !leaf { return Err(ParseError::Syntax); }
        if !leaf && stack.len() > MAX_DEPTH { return Err(ParseError::DepthLimit); }
        let id = doc.append(parent, Kind::Element { tag, attributes })?;
        if !leaf { stack.push(id); }
    }
    if stack.len() != 1 { return Err(ParseError::UnclosedTag); }
    Ok(doc)
}

pub fn fixture_markup(page: &Page) -> &'static str {
    match page {
        Page::NewTab => "<main><h1>Welcome to Nimbo.</h1><p>This offline laboratory demonstrates native tabs and local navigation.</p><p>Choose Documents or About to explore a synthetic page.</p></main>",
        Page::Fixture(name) if name == "documents" => "<main><h1>Documents</h1><p>Synthetic local page. No files or websites are opened.</p><p>Try Back, Forward, or opening another tab.</p></main>",
        Page::Fixture(name) if name == "about" => "<main><h1>About Nimbo</h1><p>Independent Rust browser project.</p><p>Pre-alpha laboratory: no full web engine, network, ads or accounts.</p></main>",
        _ => "<main><h1>Local fixture.</h1></main>",
    }
}

pub fn fixture_document(page: &Page) -> Result<Document, ParseError> { parse(fixture_markup(page)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_parent_child_tree_in_order() {
        let d = parse("<main><p>Hello <strong>world</strong></p><p>Next</p></main>").unwrap();
        let main = d.node(d.root()).unwrap().children[0];
        let main_node = d.node(main).unwrap();
        assert_eq!(main_node.parent, Some(d.root()));
        assert_eq!(main_node.children.len(), 2);
        let p = d.node(main_node.children[0]).unwrap();
        assert_eq!(p.children.len(), 2);
        assert_eq!(d.node(p.children[1]).unwrap().parent, Some(main_node.children[0]));
        assert_eq!(d.display_text(), "Hello world\r\nNext");
    }

    #[test]
    fn attributes_case_and_quoted_delimiters() {
        let d = parse("<P ID='a' title=\"x > y\">ok</p>").unwrap();
        let n = d.node(d.node(d.root()).unwrap().children[0]).unwrap();
        assert_eq!(n.kind, Kind::Element { tag: "p".into(), attributes: vec![("id".into(), "a".into()), ("title".into(), "x > y".into())] });
    }

    #[test]
    fn decodes_entities_and_unicode() {
        assert_eq!(parse("<p>ação &amp; &lt; &gt; &quot; &apos;</p>").unwrap().display_text(), "ação & < > \" '");
    }

    #[test]
    fn modern_doctype_and_full_fixture() {
        let d = parse("<!DOCTYPE html><html><body><main><p>Example</p></main></body></html>").unwrap();
        assert_eq!(d.display_text(), "Example");
        assert_eq!(parse(" <!-- lab --> <!doctype html><p>x</p>").unwrap().display_text(), "x");
        for input in ["<!doctype html><!doctype html>", "<p>x</p><!doctype html>",
            "<div><!doctype html></div>", "<!DOCTYPE html SYSTEM 'other'><p>x</p>"] {
            assert_eq!(parse(input), Err(ParseError::Syntax));
        }
    }

    #[test]
    fn reads_title_and_keeps_metadata_out_of_visible_text() {
        let doc = parse("<!DOCTYPE html><html lang='pt-BR'><head><meta charset='utf-8'><title> Nimbo &amp; Web </title><meta name='viewport' content='width=device-width'/></head><body><p>Visible content</p></body></html>").unwrap();
        assert_eq!(doc.document_title().as_deref(), Some("Nimbo & Web"));
        assert_eq!(doc.display_text(), "Visible content");
        assert_eq!(parse("<p>Untitled</p>").unwrap().document_title(), None);
        assert!(parse("<html><head><title><p>x</p></title></head></html>").is_err());
        assert!(parse("<html><head><meta http-equiv='refresh' content='1'></head></html>").is_err());
        assert!(parse("<body><title>x</title></body>").is_err());
    }

    #[test]
    fn numeric_entities_are_decoded_as_literal_unicode() {
        assert_eq!(parse("<p>&#65;&#x42;&#X43; &#x1F600; &nbsp; &#60;</p>").unwrap().display_text(),
            "ABC 😀 \u{00a0} <");
        for input in ["&#;", "&#x;", "&#0;", "&#xD800;", "&#x110000;", "&#-1;", "&#x+1;", "&#999999999;"] {
            assert_eq!(parse(input), Err(ParseError::InvalidEntity));
        }
    }

    #[test]
    fn comments_and_void_breaks() {
        let d = parse("<p>one<!-- ignore --> <br/>two<br>three</p>").unwrap();
        assert_eq!(d.display_text(), "one\r\ntwo\r\nthree");
    }

    #[test]
    fn rejects_incorrect_nesting_and_unclosed_elements() {
        assert_eq!(parse("<p><strong>x</p></strong>"), Err(ParseError::MismatchedTag));
        assert_eq!(parse("<p>x"), Err(ParseError::UnclosedTag));
        assert_eq!(parse("</p>"), Err(ParseError::MismatchedTag));
    }

    #[test]
    fn rejects_unsupported_markup() {
        for source in ["<script>x</script>", "<img>", "<style>x</style>", "<iframe></iframe>"] {
            assert_eq!(parse(source), Err(ParseError::UnsupportedTag));
        }
        assert_eq!(parse("<p onclick='x'>x</p>"), Err(ParseError::UnsupportedAttribute));
        assert_eq!(parse("<p id='a' ID='b'>x</p>"), Err(ParseError::DuplicateAttribute));
    }

    #[test]
    fn rejects_bad_syntax_and_entities() {
        for source in ["<p id=x>x</p>", "<p id='x' class='y'x='z'>x</p>", "<p/>", "<!-- unfinished", "<p>\0</p>"] {
            assert_eq!(parse(source), Err(ParseError::Syntax));
        }
        assert_eq!(parse("<p>&bogus;</p>"), Err(ParseError::InvalidEntity));
    }

    #[test]
    fn source_depth_and_node_limits() {
        assert_eq!(parse(&"x".repeat(MAX_SOURCE + 1)), Err(ParseError::SourceLimit));
        let deep = "<div>".repeat(MAX_DEPTH + 1) + &"</div>".repeat(MAX_DEPTH + 1);
        assert_eq!(parse(&deep), Err(ParseError::DepthLimit));
        assert_eq!(parse(&"<br>".repeat(MAX_NODES)), Err(ParseError::NodeLimit));
    }

    #[test]
    fn all_embedded_documents_parse() {
        for page in [Page::NewTab, Page::Fixture("documents".into()), Page::Fixture("about".into()), Page::Fixture("unknown".into())] {
            let d = fixture_document(&page).unwrap();
            assert!(!d.is_empty());
            assert!(!d.display_text().is_empty());
            assert!(d.block_count() >= 1);
        }
    }

    #[test]
    fn empty_document_is_root_only() {
        let d = parse(" \n<!-- empty -->").unwrap();
        assert!(d.is_empty());
        assert_eq!(d.len(), 1);
        assert_eq!(d.display_text(), "");
    }

    #[test]
    fn mutation_preserves_tree_and_treats_markup_as_literal() {
        let mut d = parse("<p id='status'>old</p>").unwrap();
        let len = d.len();
        d.replace_simple_text("status", "<b>new</b>").unwrap();
        assert_eq!(d.len(), len);
        assert_eq!(d.display_text(), "<b>new</b>");
    }

    #[test]
    fn mutation_rejects_missing_ambiguous_and_complex_targets() {
        let mut d = parse("<p id='x'>one</p><p id='x'>two</p><p id='y'><strong>three</strong></p>").unwrap();
        let original = d.clone();
        assert_eq!(d.replace_simple_text("z","new"), Err(MutationError::Missing));
        assert_eq!(d.replace_simple_text("x","new"), Err(MutationError::Ambiguous));
        assert_eq!(d.replace_simple_text("y","new"), Err(MutationError::NotSimpleText));
        assert_eq!(d, original);
    }

    #[test]
    fn mutation_enforces_size_without_changing_document() {
        let mut d = parse("<p id='x'>old</p>").unwrap();
        assert_eq!(d.replace_simple_text("x", &"x".repeat(4097)), Err(MutationError::Limit));
        assert_eq!(d.display_text(), "old");
    }

    #[test]
    fn simple_text_reads_unique_target_and_updated_value() {
        let mut d = parse("<p id='x'>old</p>").unwrap();
        assert_eq!(d.simple_text("x"),Ok("old"));
        d.replace_simple_text("x","new").unwrap();
        assert_eq!(d.simple_text("x"),Ok("new"));
        assert_eq!(d.simple_text("missing"),Err(MutationError::Missing));
    }

    #[test]
    fn simple_text_rejects_ambiguous_and_complex_targets() {
        let d = parse("<p id='x'>one</p><p id='x'>two</p><p id='y'><strong>three</strong></p>").unwrap();
        assert_eq!(d.simple_text("x"),Err(MutationError::Ambiguous));
        assert_eq!(d.simple_text("y"),Err(MutationError::NotSimpleText));
    }
}
