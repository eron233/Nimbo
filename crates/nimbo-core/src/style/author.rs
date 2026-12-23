use super::{
    margin_shorthand, margin_value, property_value, CssBudget, CssError, Declaration, NodeStyles,
    MAX_RULES, PROPERTY_COUNT,
};
use cssparser::{
    color::{clamp_floor_256_f32, clamp_unit_f32}, parse_important, AtRuleParser, CowRcStr, DeclarationParser, ParseError, ParseErrorKind, Parser,
    ParserInput, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
    StyleSheetParser, Token,
};

use scraper::{
    selector::{Parser as SelectorParser, Simple},
    ElementRef,
};
use selectors::{
    matching::{
        matches_selector, MatchingContext, MatchingForInvalidation, MatchingMode,
        NeedsSelectorFlags, QuirksMode, SelectorCaches,
    },
    parser::{Combinator, Component, ParseRelative, Selector, SelectorList},
};

struct AuthorRule {
    selectors: SelectorList<Simple>,
    declarations: Vec<(Declaration, bool)>,
}

pub(crate) struct AuthorSheet {
    rules: Vec<AuthorRule>,
}

impl AuthorSheet {
    pub(crate) fn resolve(
        &self,
        element: ElementRef<'_>,
        budget: &mut CssBudget,
    ) -> Result<Option<NodeStyles>, CssError> {
        let mut winners = [None; PROPERTY_COUNT];
        let mut caches = SelectorCaches::default();
        let mut context = MatchingContext::new(
            MatchingMode::Normal,
            None,
            &mut caches,
            QuirksMode::NoQuirks,
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );

        for rule in &self.rules {
            let Some(specificity) = rule
                .selectors
                .slice()
                .iter()
                .filter(|selector| matches_selector(selector, 0, None, &element, &mut context))
                .map(Selector::specificity)
                .max()
            else {
                continue;
            };
            for &(declaration, important) in &rule.declarations {
                apply(&mut winners, declaration, (important, specificity));
            }
        }
        if let Some(source) = element.value().attr("style") {
            budget.spend(source.len())?;
            for (declaration, important) in parse_inline(source)? {
                apply(&mut winners, declaration, (important, u32::MAX));
            }
        }
        let mut declarations = winners.into_iter().flatten().peekable();
        Ok(declarations
            .peek()
            .is_some()
            .then(|| NodeStyles(declarations.collect())))
    }
}

type RankedDeclaration = ((bool, u32), Declaration);

fn apply(
    winners: &mut [Option<RankedDeclaration>; PROPERTY_COUNT],
    declaration: Declaration,
    rank: (bool, u32),
) {
    let winner = &mut winners[declaration.property()];
    if winner.is_none_or(|(previous, _)| rank >= previous) {
        *winner = Some((rank, declaration));
    }
}

pub(crate) fn parse_sources<'a>(
    sources: impl IntoIterator<Item = &'a str>,
    budget: &mut CssBudget,
) -> Result<AuthorSheet, CssError> {
    let mut attempts = 0usize;
    let mut rules = Vec::new();
    for source in sources {
        budget.spend(source.len())?;
        let mut source = ParserInput::new(source);
        for entry in StyleSheetParser::new(&mut Parser::new(&mut source), &mut Rules) {
            attempts += 1;
            if attempts > MAX_RULES {
                return Err(CssError::Limit);
            }
            match entry {
                Ok(rule) => rules.push(rule),
                Err((error, _)) if error.kind == ParseErrorKind::Custom(CssError::Limit) => {
                    return Err(CssError::Limit);
                }
                Err(_) => {}
            }
        }
    }
    Ok(AuthorSheet { rules })
}

struct Rules;

impl<'i> AtRuleParser<'i> for Rules {
    type Prelude = ();
    type AtRule = AuthorRule;
    type Error = CssError;
}

impl<'i> QualifiedRuleParser<'i> for Rules {
    type Prelude = SelectorList<Simple>;
    type QualifiedRule = AuthorRule;
    type Error = CssError;

    fn parse_prelude<'t>(
        &mut self,
        input: &mut Parser<'i, 't>,
    ) -> Result<Self::Prelude, ParseError<'i, CssError>> {
        // Reject pseudo syntax before invoking the selector parser, which also
        // supports nested functional pseudo-classes outside this subset.
        let start = input.state();
        while let Ok(token) = input.next() {
            if matches!(token, Token::Colon | Token::Function(_)) {
                return Err(input.new_custom_error(CssError::UnsupportedSelector));
            }
        }
        input.reset(&start);

        let list =
            SelectorList::parse(&SelectorParser, input, ParseRelative::No).map_err(|error| {
                error
                    .location
                    .new_custom_error(CssError::UnsupportedSelector)
            })?;
        if list.slice().len() > 16 {
            return Err(input.new_custom_error(CssError::Limit));
        }
        for selector in list.slice() {
            let components = selector.iter_raw_match_order();
            if components.len() > 12 {
                return Err(input.new_custom_error(CssError::Limit));
            }
            // Bound the number of ancestor searches for a single selector.
            // Child steps do not introduce another ancestor search.
            if components
                .clone()
                .filter(|component| {
                    matches!(component, Component::Combinator(Combinator::Descendant))
                })
                .count()
                > 2
            {
                return Err(input.new_custom_error(CssError::Limit));
            }
            for component in components {
                if !matches!(
                    component,
                    Component::LocalName(_)
                        | Component::ID(_)
                        | Component::Class(_)
                        | Component::AttributeInNoNamespaceExists { .. }
                        | Component::AttributeInNoNamespace { .. }
                        | Component::AttributeOther(_)
                        | Component::ExplicitUniversalType
                        | Component::Combinator(Combinator::Descendant | Combinator::Child)
                ) {
                    return Err(input.new_custom_error(CssError::UnsupportedSelector));
                }
            }
        }
        Ok(list)
    }

    fn parse_block<'t>(
        &mut self,
        selectors: Self::Prelude,
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> Result<AuthorRule, ParseError<'i, CssError>> {
        let declarations =
            parse_declarations(input).map_err(|error| input.new_custom_error(error))?;
        Ok(AuthorRule {
            selectors,
            declarations,
        })
    }
}

pub(super) fn parse_inline(source: &str) -> Result<Vec<(Declaration, bool)>, CssError> {
    let mut input = ParserInput::new(source);
    parse_declarations(&mut Parser::new(&mut input))
}

fn parse_declarations(input: &mut Parser<'_, '_>) -> Result<Vec<(Declaration, bool)>, CssError> {
    let mut declarations = Vec::new();
    for (index, entry) in RuleBodyParser::new(input, &mut Declarations).enumerate() {
        if index >= 32 {
            return Err(CssError::Limit);
        }
        if let Ok((values, important)) = entry {
            declarations.extend(values.into_iter().flatten().map(|value| (value, important)));
        }
    }
    Ok(declarations)
}

struct Declarations;
type ParsedDeclaration = ([Option<Declaration>; 4], bool);

impl<'i> DeclarationParser<'i> for Declarations {
    type Declaration = ParsedDeclaration;
    type Error = CssError;

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
        _: &ParserState,
    ) -> Result<Self::Declaration, ParseError<'i, CssError>> {
        let location = input.current_source_location();
        let values = if name.eq_ignore_ascii_case("margin") {
            let sides = std::iter::from_fn(|| {
                input.try_parse(|input| {
                    let value = value_token(input)?;
                    margin_value(&value).map_err(|error| location.new_custom_error(error))
                }).ok()
            });
            margin_shorthand(sides.map(Ok))
                .map_err(|error| location.new_custom_error(error))?
                .map(Some)
        } else {
            let value = value_token(input)?;
            let declaration = property_value(&name.to_ascii_lowercase(), &value)
                .map_err(|error| location.new_custom_error(error))?;
            [Some(declaration), None, None, None]
        };
        let important = input.try_parse(parse_important).is_ok();
        input.expect_exhausted()?;
        Ok((values, important))
    }
}

fn value_token<'i>(input: &mut Parser<'i, '_>) -> Result<String, ParseError<'i, CssError>> {
    let location = input.current_source_location();
    Ok(match input.next()?.clone() {
        Token::Ident(value) => value.to_ascii_lowercase(),
        Token::IDHash(value) | Token::Hash(value) => format!("#{value}"),
        Token::Number {
            int_value: Some(value),
            ..
        } => value.to_string(),
        Token::Number { value: 0.0, .. } => String::from("0"),
        Token::Dimension {
            int_value: Some(value),
            unit,
            ..
        } if unit.eq_ignore_ascii_case("px") => format!("{value}px"),
        Token::Function(name)
            if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") =>
        {
            input.parse_nested_block(rgb_arguments)?
        }
        _ => return Err(location.new_custom_error(CssError::InvalidValue)),
    })
}

/// Normalize rgb()/rgba() arguments, comma or space separated, to #rrggbbaa.
fn rgb_arguments<'i>(input: &mut Parser<'i, '_>) -> Result<String, ParseError<'i, CssError>> {
    let r = color_component(input, 255.0)?;
    let commas = input.try_parse(Parser::expect_comma).is_ok();
    let g = color_component(input, 255.0)?;
    if commas {
        input.expect_comma()?;
    }
    let b = color_component(input, 255.0)?;
    let alpha = if input.is_exhausted() {
        255
    } else {
        if commas {
            input.expect_comma()?;
        } else {
            input.expect_delim('/')?;
        }
        clamp_unit_f32(color_component(input, 1.0)?)
    };
    let [r, g, b] = [r, g, b].map(clamp_floor_256_f32);
    Ok(format!("#{r:02x}{g:02x}{b:02x}{alpha:02x}"))
}

fn color_component<'i>(
    input: &mut Parser<'i, '_>,
    full: f32,
) -> Result<f32, ParseError<'i, CssError>> {
    let location = input.current_source_location();
    match input.next()? {
        Token::Number { value, .. } => Ok(*value),
        Token::Percentage { unit_value, .. } => Ok(unit_value * full),
        _ => Err(location.new_custom_error(CssError::InvalidValue)),
    }
}

impl<'i> AtRuleParser<'i> for Declarations {
    type Prelude = ();
    type AtRule = ParsedDeclaration;
    type Error = CssError;
}

impl<'i> QualifiedRuleParser<'i> for Declarations {
    type Prelude = ();
    type QualifiedRule = ParsedDeclaration;
    type Error = CssError;
}

impl RuleBodyItemParser<'_, ParsedDeclaration, CssError> for Declarations {
    fn parse_declarations(&self) -> bool {
        true
    }
    fn parse_qualified(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dom::Kind, raster::Color, style::Sheet};
    use scraper::Html;

    fn paragraph(css: &str) -> super::super::Style {
        let html = Html::parse_document("<p class=note>x");
        let paragraph = html
            .root_element()
            .descendent_elements()
            .find(|element| element.value().name() == "p")
            .unwrap();
        let mut budget = CssBudget::default();
        let styles = parse_sources([css], &mut budget)
            .unwrap()
            .resolve(paragraph, &mut budget)
            .unwrap();
        let node = Kind::Element {
            tag: "p".into(),
            attributes: Vec::new(),
        };
        Sheet::default().compute_for_node(&node, Color::rgb(0, 0, 0), 1, styles.as_ref())
    }

    #[test]
    fn margin_shorthand_expands_before_the_per_side_cascade() {
        let style = paragraph(concat!(
            ".note{margin:1px 2px 3px 4px;max-width:20px}",
            "p{margin:6px auto 7px!important;margin-left:9px!important}",
            ".note{margin-top:20px;margin:1px 2px 3px 4px 5px!important;max-width:none}",
        ));
        assert_eq!(style.margin, super::super::Margins {
            top: Some(6), right: None, bottom: Some(7), left: Some(9),
        });
        assert_eq!(style.max_width, None);
    }

    #[test]
    fn colors_accept_names_short_hex_rgb_and_the_background_shorthand() {
        let red = Color::rgb(255, 0, 0);
        for value in ["red", "RED", "#f00", "#ff0000", "#f00f", "rgb(255, 0, 0)", "rgb(255 0 0)", "rgb(300,-5,0)", "rgb(100%, 0%, 0%)", "rgba(255,0,0,1)"] {
            assert_eq!(paragraph(&format!("p{{color:{value}}}")).color, red, "{value}");
            assert_eq!(paragraph(&format!("p{{background:{value}}}")).background, Some(red), "{value}");
        }
        assert_eq!(paragraph("p{background-color:red;background:none}").background, None);
        assert_eq!(paragraph("p{background-color:red;background:transparent}").background, None);
        for value in ["#ff000080", "rgba(255,0,0,.5)", "rgb(255 0 0 / 50%)"] {
            assert_eq!(paragraph(&format!("p{{color:{value}}}")).color, Color::rgba(255, 0, 0, 128), "{value}");
        }
        assert_eq!(paragraph("p{color:transparent}").color.a, 0);
        // Invalid values must not replace the earlier declaration.
        for value in ["nocolor", "#ff", "rgb(1,2)", "rgb(1,2 3)", "rgb(1 2 3, 1)", "rgb(1,2,3,1,1)", "rgb(1px,2,3)", "red blue", "url(x)"] {
            assert_eq!(paragraph(&format!("p{{color:red;color:{value}}}")).color, red, "{value}");
        }
    }

    #[test]
    fn compound_selectors_match_the_actual_ancestry_and_attributes() {
        let html = Html::parse_document(concat!(
            "<main><section class=card><p class=note data-lab>one",
            "<div><p class=note data-lab>two</div></section>",
            "<section><p class=note>three</section></main>"
        ));
        let mut budget = CssBudget::default();
        let sheet = parse_sources(
            [concat!(
                "main p.note{color:#0000ff}",
                "main .card p.note[data-lab]{color:#00ff00}",
                "main .card > p.note[data-lab]{color:#ff0000}"
            )],
            &mut budget,
        )
        .unwrap();
        let styles = html
            .root_element()
            .descendent_elements()
            .filter(|element| element.value().name() == "p")
            .map(|element| {
                let computed = sheet.resolve(element, &mut budget).unwrap();
                Sheet::default()
                    .compute_for_node(&Kind::Document, Color::rgb(0, 0, 0), 1, computed.as_ref())
                    .color
            })
            .collect::<Vec<_>>();
        assert_eq!(
            styles,
            [
                Color::rgb(255, 0, 0),
                Color::rgb(0, 255, 0),
                Color::rgb(0, 0, 255)
            ]
        );
    }

    #[test]
    fn limits_nested_ancestor_searches() {
        assert!(matches!(
            parse_sources(
                ["main div div div p{color:#ff0000}"],
                &mut CssBudget::default()
            ),
            Err(CssError::Limit)
        ));
    }

    #[test]
    fn invalid_declarations_and_unsupported_rules_do_not_discard_valid_css() {
        let style = paragraph(concat!(
            "@import url(not-fetched.css);",
            "@media print { p { display:none } }",
            r#"p { /**/ COLOR:#00FFFF; background-image:url("a;b:c"); margin:bogus; padding:2PX }"#,
            "p + span, .note { color:#ff0000 }",
            ". note { color:#ff0000 }"
        ));
        assert_eq!(style.color, Color::rgb(0, 255, 255));
        assert_eq!(style.padding, 2);
        assert_eq!(style.margin, super::super::Margins::default());
        assert_ne!(style.display, crate::style::Display::None);
    }

    #[test]
    fn groups_use_the_specificity_of_the_matching_selector_and_important_wins() {
        let style = paragraph(concat!(
            "#missing, p{color:#0000ff !important; background-color:#0000ff}",
            ".note{color:#00ff00 !important; background-color:#00ff00}",
            "p{color:#ffffff; background-color:#ffffff !important}",
            ".note{color:#ff0000 !important}"
        ));
        assert_eq!(style.color, Color::rgb(255, 0, 0));
        assert_eq!(style.background, Some(Color::rgb(255, 255, 255)));
    }
}
