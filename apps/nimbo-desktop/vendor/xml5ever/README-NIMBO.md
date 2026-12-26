# Nimbo's xml5ever 0.40.0 compatibility patch

Source: the published crate at https://static.crates.io/crates/xml5ever/xml5ever-0.40.0.crate
SHA-256: `73290529dc9bc6c6155bf77fdd70ce0061f98ad387586aa3104cddab29206961`.
Upstream licensing is preserved (MIT OR Apache-2.0, see both license files).

This patch addresses the inline SVG serialization defect tracked in
https://github.com/servo/servo/issues/50993. Windows desktop run 51877683672
proved equal DOM geometry but blank pixels for an explicit SVG xmlns and
correct pixels without it. The isolated serializer test reproduced duplicate
identical default xmlns attributes; the patch omits the redundant attribute
only if the very same unprefixed SVG element has already emitted that exact
mapping in its start tag. It does not rewrite page markup, change parsing,
strip other namespace declarations, or change Nimbo's web security gate.

Five added serializer regression cases cover explicit/default SVG declarations,
ordinary escaping, inherited nested declarations, prefixed declarations,
and preserving unrelated/conflicting upstream behavior. The isolated
baseline reproduced two failures; all fourteen library tests passed after
the fix. Windows engine rendering and full desktop acceptance are still
required before claiming compatibility.
