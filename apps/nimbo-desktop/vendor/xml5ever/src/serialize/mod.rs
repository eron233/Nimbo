// Copyright 2014-2017 The html5ever Project Developers. See the
// COPYRIGHT file at the top-level directory of this distribution.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

use crate::tree_builder::NamespaceMap;
use crate::QualName;
pub use markup5ever::serialize::{AttrRef, Serialize, Serializer, TraversalScope};
use std::io::{self, Write};

#[derive(Clone)]
/// Struct for setting serializer options.
pub struct SerializeOpts {
    /// Serialize the root node? Default: ChildrenOnly
    pub traversal_scope: TraversalScope,
}

impl Default for SerializeOpts {
    fn default() -> SerializeOpts {
        SerializeOpts {
            traversal_scope: TraversalScope::ChildrenOnly(None),
        }
    }
}

/// Method for serializing generic node to a given writer.
pub fn serialize<Wr, T>(writer: Wr, node: &T, opts: SerializeOpts) -> io::Result<()>
where
    Wr: Write,
    T: Serialize,
{
    let mut ser = XmlSerializer::new(writer);
    node.serialize(&mut ser, opts.traversal_scope)
}

/// Struct used for serializing nodes into a text that other XML
/// parses can read.
///
/// Serializer contains a set of functions (start_elem, end_elem...)
/// that make parsing nodes easier.
pub struct XmlSerializer<Wr> {
    writer: Wr,
    namespace_stack: NamespaceMapStack,
}

#[derive(Debug)]
struct NamespaceMapStack(Vec<NamespaceMap>);

impl NamespaceMapStack {
    fn new() -> NamespaceMapStack {
        NamespaceMapStack(vec![])
    }

    fn push(&mut self, namespace: NamespaceMap) {
        self.0.push(namespace);
    }

    fn pop(&mut self) {
        self.0.pop();
    }
}

/// Writes given text into the Serializer, escaping it,
/// depending on where the text is written inside the tag or attribute value.
///
/// For example
///```text
///    <tag>'&-quotes'</tag>   becomes      <tag>'&amp;-quotes'</tag>
///    <tag = "'&-quotes'">    becomes      <tag = "&apos;&amp;-quotes&apos;"
///```
fn write_to_buf_escaped<W: Write>(writer: &mut W, text: &str, attr_mode: bool) -> io::Result<()> {
    for c in text.chars() {
        match c {
            '&' => writer.write_all(b"&amp;"),
            '\'' if attr_mode => writer.write_all(b"&apos;"),
            '"' if attr_mode => writer.write_all(b"&quot;"),
            '<' if !attr_mode => writer.write_all(b"&lt;"),
            '>' if !attr_mode => writer.write_all(b"&gt;"),
            c => writer.write_fmt(format_args!("{c}")),
        }?;
    }
    Ok(())
}

#[inline]
fn write_qual_name<W: Write>(writer: &mut W, name: &QualName) -> io::Result<()> {
    if let Some(ref prefix) = name.prefix {
        writer.write_all(prefix.as_bytes())?;
        writer.write_all(b":")?;
    }

    writer.write_all(name.local.as_bytes())?;
    Ok(())
}

impl<Wr: Write> XmlSerializer<Wr> {
    /// Creates a new Serializier from a writer and given serialization options.
    pub fn new(writer: Wr) -> Self {
        XmlSerializer {
            writer,
            namespace_stack: NamespaceMapStack::new(),
        }
    }

    #[inline(always)]
    fn qual_name(&mut self, name: &QualName) -> io::Result<()> {
        self.find_or_insert_ns(name);
        write_qual_name(&mut self.writer, name)
    }

    #[inline(always)]
    fn qual_attr_name(&mut self, name: &QualName) -> io::Result<()> {
        self.find_or_insert_ns(name);
        write_qual_name(&mut self.writer, name)
    }

    fn find_uri(&self, name: &QualName) -> bool {
        let mut found = false;
        for stack in self.namespace_stack.0.iter().rev() {
            if let Some(Some(el)) = stack.get(&name.prefix) {
                found = *el == name.ns;
                break;
            }
        }
        found
    }

    fn find_or_insert_ns(&mut self, name: &QualName) {
        if (name.prefix.is_some() || !name.ns.is_empty()) && !self.find_uri(name) {
            if let Some(last_ns) = self.namespace_stack.0.last_mut() {
                last_ns.insert(name);
            }
        }
    }
}

impl<Wr: Write> Serializer for XmlSerializer<Wr> {
    /// Serializes given start element into text. Start element contains
    /// qualified name and an attributes iterator.
    fn start_elem<'a, AttrIter>(&mut self, name: QualName, attrs: AttrIter) -> io::Result<()>
    where
        AttrIter: Iterator<Item = AttrRef<'a>>,
    {
        self.namespace_stack.push(NamespaceMap::empty());

        self.writer.write_all(b"<")?;
        self.qual_name(&name)?;
        if let Some(current_namespace) = self.namespace_stack.0.last() {
            for (prefix, url_opt) in current_namespace.get_scope_iter() {
                self.writer.write_all(b" xmlns")?;
                if let Some(ref prefix) = *prefix {
                    self.writer.write_all(b":")?;
                    self.writer.write_all(prefix.as_bytes())?;
                }

                self.writer.write_all(b"=\"")?;
                let url = if let Some(ref a) = *url_opt {
                    a.as_bytes()
                } else {
                    b""
                };
                self.writer.write_all(url)?;
                self.writer.write_all(b"\"")?;
            }
        }
        // Servo serializes inline SVG before rasterizing it. The namespace
        // derived from the element QName may already have been emitted above.
        // Avoid writing an identical explicit default declaration on that
        // same SVG element a second time; preserve every other attribute and
        // never alter inherited-only, prefixed or differently valued mappings.
        let emitted_svg_default = name.prefix.is_none()
            && &*name.ns == "http://www.w3.org/2000/svg"
            && self
                .namespace_stack
                .0
                .last()
                .and_then(|scope| scope.get(&None))
                .and_then(Option::as_ref)
                .is_some_and(|uri| &**uri == "http://www.w3.org/2000/svg");
        for (name, value) in attrs {
            if emitted_svg_default
                && name.prefix.is_none()
                && &*name.ns == "http://www.w3.org/2000/xmlns/"
                && &*name.local == "xmlns"
                && value == "http://www.w3.org/2000/svg"
            {
                continue;
            }
            self.writer.write_all(b" ")?;
            self.qual_attr_name(name)?;
            self.writer.write_all(b"=\"")?;
            write_to_buf_escaped(&mut self.writer, value, true)?;
            self.writer.write_all(b"\"")?;
        }
        self.writer.write_all(b">")?;
        Ok(())
    }

    /// Serializes given end element into text.
    fn end_elem(&mut self, name: QualName) -> io::Result<()> {
        self.namespace_stack.pop();
        self.writer.write_all(b"</")?;
        self.qual_name(&name)?;
        self.writer.write_all(b">")
    }

    /// Serializes comment into text.
    fn write_comment(&mut self, text: &str) -> io::Result<()> {
        self.writer.write_all(b"<!--")?;
        self.writer.write_all(text.as_bytes())?;
        self.writer.write_all(b"-->")
    }

    /// Serializes given doctype
    fn write_doctype(&mut self, name: &str) -> io::Result<()> {
        self.writer.write_all(b"<!DOCTYPE ")?;
        self.writer.write_all(name.as_bytes())?;
        self.writer.write_all(b">")
    }

    /// Serializes text for a node or an attributes.
    fn write_text(&mut self, text: &str) -> io::Result<()> {
        write_to_buf_escaped(&mut self.writer, text, false)
    }

    /// Serializes given processing instruction.
    fn write_processing_instruction(&mut self, target: &str, data: &str) -> io::Result<()> {
        self.writer.write_all(b"<?")?;
        self.writer.write_all(target.as_bytes())?;
        self.writer.write_all(b" ")?;
        self.writer.write_all(data.as_bytes())?;
        self.writer.write_all(b"?>")
    }
}

#[cfg(test)]
mod nimbo_svg_tests {
    use super::*;
    use markup5ever::{LocalName, Namespace, Prefix};
    const SVG: &str = "http://www.w3.org/2000/svg";
    const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
    const XLINK: &str = "http://www.w3.org/1999/xlink";

    fn q(prefix: Option<&str>, uri: &str, local: &str) -> QualName {
        QualName::new(
            prefix.map(Prefix::from),
            Namespace::from(uri),
            LocalName::from(local),
        )
    }

    #[test]
    fn duplicate_svg_default_and_regular_attribute() {
        let root = q(None, SVG, "svg");
        let xmlns = q(None, XMLNS, "xmlns");
        let id = q(None, "", "id");
        for explicit in [false, true] {
            let mut out = Vec::new();
            let mut attrs = vec![];
            if explicit {
                attrs.push((&xmlns, SVG));
            }
            attrs.push((&id, "a&b"));
            let mut serializer = XmlSerializer::new(&mut out);
            serializer
                .start_elem(root.clone(), attrs.into_iter())
                .unwrap();
            serializer.end_elem(root.clone()).unwrap();
            assert_eq!(
                String::from_utf8(out).unwrap(),
                "<svg xmlns=\"http://www.w3.org/2000/svg\" id=\"a&amp;b\"></svg>"
            );
        }
    }
    #[test]
    fn inherited_nested_svg_default_is_preserved() {
        let root = q(None, SVG, "svg");
        let nested = q(None, SVG, "g");
        let xmlns = q(None, XMLNS, "xmlns");
        let mut out = Vec::new();
        let mut serializer = XmlSerializer::new(&mut out);
        serializer
            .start_elem(root.clone(), std::iter::empty::<AttrRef<'_>>())
            .unwrap();
        serializer
            .start_elem(nested.clone(), [(&xmlns, SVG)].into_iter())
            .unwrap();
        serializer.end_elem(nested).unwrap();
        serializer.end_elem(root).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "<svg xmlns=\"http://www.w3.org/2000/svg\"><g xmlns=\"http://www.w3.org/2000/svg\"></g></svg>");
    }
    #[test]
    fn prefixed_svg_and_explicit_default_remain_distinct() {
        let root = q(Some("svg"), SVG, "svg");
        let xmlns = q(None, XMLNS, "xmlns");
        let mut out = Vec::new();
        let mut serializer = XmlSerializer::new(&mut out);
        serializer
            .start_elem(root.clone(), [(&xmlns, SVG)].into_iter())
            .unwrap();
        serializer.end_elem(root).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "<svg:svg xmlns:svg=\"http://www.w3.org/2000/svg\" xmlns=\"http://www.w3.org/2000/svg\"></svg:svg>");
    }
    #[test]
    fn different_default_value_is_not_silently_rewritten() {
        let root = q(None, SVG, "svg");
        let xmlns = q(None, XMLNS, "xmlns");
        let mut out = Vec::new();
        let mut serializer = XmlSerializer::new(&mut out);
        serializer
            .start_elem(root.clone(), [(&xmlns, "urn:other")].into_iter())
            .unwrap();
        serializer.end_elem(root).unwrap();
        // Existing upstream behavior for conflicting declarations is outside
        // this SVG compatibility fix. Do not silently alter the DOM's value.
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns=\"urn:other\"></svg>"
        );
    }
    #[test]
    fn prefixed_declaration_and_attribute_are_preserved() {
        let root = q(None, SVG, "svg");
        let xmlns = q(None, XMLNS, "xmlns");
        let decl = q(Some("xmlns"), XMLNS, "xlink");
        let href = q(Some("xlink"), XLINK, "href");
        let mut out = Vec::new();
        let mut serializer = XmlSerializer::new(&mut out);
        serializer
            .start_elem(
                root.clone(),
                [(&xmlns, SVG), (&decl, XLINK), (&href, "#shape")].into_iter(),
            )
            .unwrap();
        serializer.end_elem(root).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xlink:href=\"#shape\"></svg>");
    }
}
