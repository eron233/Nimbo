//! Inert rendering projection of a bounded HTML5 document.
//! Only the worker's fixed transport fixture uses this path at runtime.
use super::{
    images::ImageBudget, Document, Kind, NodeId, ParseError, MAX_ATTRIBUTES, MAX_DEPTH, MAX_NODES,
    MAX_SOURCE,
};
use crate::style::{author, CssBudget, CssError};
use scraper::{ElementRef, Html, Node};

/// Parse a UTF-8 HTML document using the HTML5 tree builder and project the
/// nodes supported by the local renderer. This does not sanitize markup for
/// subsequent serialization or execution. No script, resource or CSS loader
/// is attached to this code path.
pub fn parse_static_html5(source: &str) -> Result<Document, ParseError> {
    project_document(&parse_tree(source)?, |_, _| {})
}

#[derive(Debug)]
pub enum StyledHtmlError {
    Html(ParseError),
    Css(CssError),
}

/// Interpret supported CSS from the document head and style attributes.
/// External resources are outside this rendering path.
pub fn parse_styled_html5(source: &str) -> Result<Document, StyledHtmlError> {
    let html = parse_tree(source).map_err(StyledHtmlError::Html)?;
    let stylesheet_blocks = html
        .root_element()
        .child_elements()
        .find(|element| element.value().name() == "head")
        .into_iter()
        .flat_map(|head| head.child_elements())
        .filter(|element| {
            let value = element.value();
            value.name() == "style"
                && value
                    .attr("type")
                    .is_none_or(|kind| kind.trim().eq_ignore_ascii_case("text/css"))
                && value.attr("media").is_none_or(|media| {
                    let media = media.trim();
                    media.is_empty()
                        || media.eq_ignore_ascii_case("all")
                        || media.eq_ignore_ascii_case("screen")
                })
        })
        .flat_map(|element| element.children())
        .filter_map(|child| child.value().as_text().map(|text| &*text.text));
    let mut budget = CssBudget::default();
    let author_sheet =
        author::parse_sources(stylesheet_blocks, &mut budget).map_err(StyledHtmlError::Css)?;
    let mut elements = Vec::new();
    let mut document = project_document(&html, |id, element| elements.push((id, element)))
        .map_err(StyledHtmlError::Html)?;
    // Projection visits parent before children and allocates increasing IDs.
    let mut images = ImageBudget::default();
    for (id, element) in elements {
        if element.value().name() == "img" {
            if let Some(image) = element
                .value()
                .attr("src")
                .and_then(|src| images.decode(src))
            {
                document.images.push((id, image));
            }
        }
        if let Some(styles) = author_sheet
            .resolve(element, &mut budget)
            .map_err(StyledHtmlError::Css)?
        {
            document.node_styles.push((id, styles));
        }
    }
    Ok(document)
}

fn parse_tree(source: &str) -> Result<Html, ParseError> {
    if source.len() > MAX_SOURCE {
        return Err(ParseError::SourceLimit);
    }
    let html = Html::parse_document(source);
    if html.tree.nodes().take(MAX_NODES + 1).count() > MAX_NODES {
        return Err(ParseError::NodeLimit);
    }

    Ok(html)
}

fn project_document<'a>(
    html: &'a Html,
    mut projected: impl FnMut(NodeId, ElementRef<'a>),
) -> Result<Document, ParseError> {
    let mut document = Document::new();
    let root = document.root();
    project(&mut document, root, html.root_element(), 1, &mut projected)?;
    Ok(document)
}

fn project<'a>(
    document: &mut Document,
    parent: NodeId,
    element: ElementRef<'a>,
    depth: usize,
    projected: &mut impl FnMut(NodeId, ElementRef<'a>),
) -> Result<(), ParseError> {
    if depth > MAX_DEPTH {
        return Err(ParseError::DepthLimit);
    }
    let value = element.value();
    let tag = value.name();
    if &*value.name.ns != "http://www.w3.org/1999/xhtml"
        || value.attr("hidden").is_some()
        || matches!(
            tag,
            "script" | "style" | "template" | "noscript" | "iframe" | "object" | "embed"
        )
    {
        return Ok(());
    }
    if value.attrs().take(MAX_ATTRIBUTES + 1).count() > MAX_ATTRIBUTES {
        return Err(ParseError::AttributeLimit);
    }

    let names: &[&str] = match tag {
        "img" => &["id", "class", "alt"],
        "a" => &["id", "class", "href"],
        _ => &["id", "class"],
    };
    let attributes = names
        .iter()
        .copied()
        .filter_map(|name| {
            value
                .attr(name)
                .filter(|value| name != "href" || value.len() <= 2048)
                .map(|value| (name.to_owned(), value.to_owned()))
        })
        .collect();
    let id = document.append(
        parent,
        Kind::Element {
            tag: tag.to_owned(),
            attributes,
        },
    )?;
    projected(id, element);
    for child in element.children() {
        if let Node::Text(text) = child.value() {
            document.append(id, Kind::Text(text.text.to_string()))?;
        } else if let Some(child) = ElementRef::wrap(child) {
            project(document, id, child, depth + 1, projected)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_styles_outrank_selectors_at_the_same_importance() {
        let document = parse_styled_html5(concat!(
            "<style>#note{color:#00ff00!important;background-color:#112233!important;",
            "padding:0;min-height:16px}</style>",
            "<p id=note style='color:#ff0000!important;background-color:#000000;",
            "padding:2px;unsupported:foo'>x",
            "<p id=second style='color:#0000ff'>y"
        ))
        .unwrap();
        let surface =
            crate::raster::document_scene(&document, &crate::style::Sheet::default(), 64, 32)
                .unwrap();
        assert_eq!(surface.pixels()[0], 0x112233);
        assert!(surface.pixels().contains(&0xff0000));
        assert!(surface.pixels().contains(&0x0000ff));
        assert!(!surface.pixels().contains(&0x00ff00));
        let first_ink = surface
            .pixels()
            .iter()
            .position(|&pixel| pixel == 0xff0000)
            .unwrap();
        assert!(first_ink / 64 >= 2 && first_ink % 64 >= 2);
    }

    #[test]
    fn inline_styles_share_the_stylesheet_budget_and_keep_a_declaration_limit() {
        let whitespace = " ".repeat(crate::style::MAX_CSS / 2);
        let page = format!("<style>{whitespace}</style><p style='{whitespace}color:#000000'>x");
        assert!(matches!(
            parse_styled_html5(&page),
            Err(StyledHtmlError::Css(CssError::Limit))
        ));

        let declarations = "padding:0;".repeat(33);
        let page = format!("<p style='{declarations}'>x");
        assert!(matches!(
            parse_styled_html5(&page),
            Err(StyledHtmlError::Css(CssError::Limit))
        ));
    }

    #[test]
    fn cascades_head_sheets_in_document_order_without_fetching_resources() {
        let document = parse_styled_html5(concat!(
            "<style>#note{color:#ff0000} p{background-color:#000000}</style>",
            "<link rel=stylesheet href=never-loaded.css>",
            "<style media=screen>p{color:#0000ff;background-color:#00ffff}</style>",
            "<style media=print>#note{display:none}</style>",
            "<style type=text/plain>This is not CSS</style>",
            "<p id=note>x"
        ))
        .unwrap();
        let surface =
            crate::raster::document_scene(&document, &crate::style::Sheet::default(), 64, 32)
                .unwrap();
        assert_eq!(document.display_text(), "x");
        assert_eq!(surface.pixels()[63], 0x00ffff);
        assert!(surface.pixels().contains(&0xff0000));
        assert!(!surface.pixels().contains(&0x0000ff));
    }

    #[test]
    fn rejects_shared_sheet_overflow_and_does_not_join_malformed_blocks() {
        let repeats = crate::style::MAX_RULES / 2 + 1;
        let partial_sheet = "p{}".repeat(repeats);
        let oversized = format!("<style>{partial_sheet}</style><style>{partial_sheet}</style>");
        assert!(matches!(
            parse_styled_html5(&oversized),
            Err(StyledHtmlError::Css(CssError::Limit))
        ));
        let document =
            parse_styled_html5("<style>p{color:</style><style>#ff0000}</style><p>x").unwrap();
        let surface =
            crate::raster::document_scene(&document, &crate::style::Sheet::default(), 64, 32)
                .unwrap();
        assert!(!surface.pixels().contains(&0xff0000));
    }

    #[test]
    fn builds_implied_elements_and_repairs_optional_end_tags() {
        let document = parse_static_html5(
            "<!doctype html><title>Example &copy;</title><ul><li id=one>A<li id=two>B</ul>",
        )
        .unwrap();
        assert_eq!(document.document_title().as_deref(), Some("Example ©"));
        assert_eq!(document.simple_text("one").unwrap(), "A");
        assert_eq!(document.simple_text("two").unwrap(), "B");
        assert_eq!(document.display_text(), "A\r\nB");
    }

    #[test]
    fn projects_visible_text_without_active_subtrees_or_attributes() {
        let document = parse_static_html5(concat!(
            "<p id=status class=ok onclick=alert(1)>Visible</p>",
            "<script>script</script><style>style</style><template>template</template>",
            "<svg><text>foreign</text></svg><section hidden>hidden</section>",
            "<iframe>frame</iframe><noscript>raw text</noscript>"
        ))
        .unwrap();
        assert_eq!(document.display_text(), "Visible");
        let html = document.node(document.root()).unwrap().children[0];
        let body = document.node(html).unwrap().children[1];
        let paragraph = document.node(body).unwrap().children[0];
        assert_eq!(
            document.node(paragraph).unwrap().kind,
            Kind::Element {
                tag: "p".into(),
                attributes: vec![
                    ("id".into(), "status".into()),
                    ("class".into(), "ok".into())
                ],
            }
        );
    }

    #[test]
    fn enforces_projection_limits() {
        assert_eq!(
            parse_static_html5(&"x".repeat(MAX_SOURCE + 1)),
            Err(ParseError::SourceLimit)
        );
        assert_eq!(
            parse_static_html5(&"<br>".repeat(MAX_NODES)),
            Err(ParseError::NodeLimit)
        );
        assert_eq!(
            parse_static_html5(&"<div>".repeat(MAX_DEPTH)),
            Err(ParseError::DepthLimit)
        );
        let attributes = (0..=MAX_ATTRIBUTES)
            .map(|i| format!(" data-{i}=x"))
            .collect::<String>();
        assert_eq!(
            parse_static_html5(&format!("<p{attributes}>text")),
            Err(ParseError::AttributeLimit)
        );
    }
}
