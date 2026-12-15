//! Parsing a book's XML and XHTML into a [`Tree`], safely.
//!
//! Package documents are read as strict XML. Chapters are read as XML when they're well formed and
//! with an HTML parser when they aren't, the way browsers and e-readers cope with sloppy books. Entity
//! references are never expanded beyond the five XML ones and character references, so "billion
//! laughs" files and external entities (XXE) do nothing, and nothing is ever fetched.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use quick_xml::XmlVersion;
use quick_xml::events::Event;
use regex::Regex;

use crate::text::is_control;
use crate::tree::{Attr, Kind, NodeId, Tree};

const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Not well-formed XML; the caller decides what that means.
#[derive(Debug)]
pub struct Malformed;

/// Bytes as text: UTF-8 when they are, otherwise Latin-1, the way the Python version read them.
pub fn decode(data: &[u8]) -> String {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(text) => text.to_string(),
        Err(_) => data.iter().map(|&byte| byte as char).collect(),
    }
}

/// Strict XML, for the container and package documents.
pub fn parse_xml(data: &[u8]) -> Result<Tree, Malformed> {
    parse_xml_str(&decode(data))
}

/// A chapter or navigation document: XML if it's well formed, HTML otherwise. Characters XML can't
/// hold are dropped either way.
pub fn parse_markup(data: &[u8]) -> Tree {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut tree = match parse_xml_str(&expand_named_entities(&decode(data))) {
        Ok(tree) => tree,
        Err(Malformed) => parse_html(&decode(data)),
    };
    drop_control_chars(&mut tree);
    tree
}

static NAMED_ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&([A-Za-z][A-Za-z0-9]+);").unwrap());

/// HTML's named entities (`&nbsp;`, `&mdash;`) as the characters they stand for, so that XHTML
/// written with them still reads as XML. The five XML entities are left for the XML parser.
pub fn expand_named_entities(text: &str) -> String {
    NAMED_ENTITY
        .replace_all(text, |caps: &regex::Captures| {
            let whole = &caps[0];
            if matches!(&caps[1], "lt" | "gt" | "amp" | "quot" | "apos") {
                return whole.to_string();
            }
            htmlize::unescape(whole).into_owned()
        })
        .into_owned()
}

static ENTITY_DECL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<!ENTITY\s+([^\s%][^\s]*)").unwrap());

fn is_xml_char(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

struct Builder {
    tree: Option<Tree>,
    open: Vec<NodeId>,
    scopes: Vec<Vec<(String, String)>>,
    /// Entities the document's own DTD declares. References to them are left out, not expanded.
    declared: HashSet<String>,
}

impl Builder {
    fn lookup(&self, prefix: &str) -> Option<&str> {
        if prefix == "xml" {
            return Some(XML_NS);
        }
        self.scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find(|(p, _)| p == prefix)
            .map(|(_, uri)| uri.as_str())
    }

    fn push_text(&mut self, text: &str) -> Result<(), Malformed> {
        if !text.chars().all(is_xml_char) {
            return Err(Malformed);
        }
        let Some(&current) = self.open.last() else {
            // only whitespace may sit outside the root element
            return if text.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
                Ok(())
            } else {
                Err(Malformed)
            };
        };
        let tree = self.tree.as_mut().ok_or(Malformed)?;
        let target = match tree.last_child(current) {
            Some(last) => &mut tree.node_mut(last).tail,
            None => &mut tree.node_mut(current).text,
        };
        target.push_str(text);
        Ok(())
    }

    fn start(&mut self, element: &quick_xml::events::BytesStart) -> Result<(), Malformed> {
        let raw = element.name().as_ref().to_string();
        let mut decls = Vec::new();
        let mut plain = Vec::new();
        let declared = &self.declared;
        for attr in element.attributes() {
            let attr = attr.map_err(|_| Malformed)?;
            let key = attr.key.as_ref().to_string();
            let value = attr
                .normalized_value_with(XmlVersion::Implicit1_0, 1, |name| match name {
                    "lt" => Some("<"),
                    "gt" => Some(">"),
                    "amp" => Some("&"),
                    "apos" => Some("'"),
                    "quot" => Some("\""),
                    _ if declared.contains(name) => Some(""),
                    _ => None,
                })
                .map_err(|_| Malformed)?
                .into_owned();
            if !value.chars().all(is_xml_char) {
                return Err(Malformed);
            }
            if key == "xmlns" {
                decls.push((String::new(), value));
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                decls.push((prefix.to_string(), value));
            } else {
                plain.push((key, value));
            }
        }
        if self.open.is_empty() && self.tree.is_some() {
            return Err(Malformed); // a second root element
        }
        self.scopes.push(decls.clone());
        let mut attrs = Vec::with_capacity(plain.len());
        for (raw_key, value) in plain {
            let key = match raw_key.split_once(':') {
                Some((prefix, local)) => match self.lookup(prefix) {
                    Some(uri) => format!("{{{uri}}}{local}"),
                    None => raw_key.clone(),
                },
                None => raw_key.clone(),
            };
            attrs.push(Attr {
                key,
                raw: raw_key,
                value,
            });
        }
        let id = match (&mut self.tree, self.open.last()) {
            (None, _) => {
                let tree = Tree::with_root(&raw);
                let root = tree.root;
                self.tree = Some(tree);
                root
            }
            (Some(tree), Some(&parent)) => {
                let id = tree.new_element(&raw);
                tree.append(parent, id);
                id
            }
            (Some(_), None) => return Err(Malformed),
        };
        let tree = self.tree.as_mut().ok_or(Malformed)?;
        let node = tree.node_mut(id);
        node.ns_decls = decls;
        node.attrs = attrs;
        self.open.push(id);
        Ok(())
    }

    fn end(&mut self) {
        self.open.pop();
        self.scopes.pop();
    }

    fn other(&mut self) {
        if let (Some(tree), Some(&parent)) = (self.tree.as_mut(), self.open.last()) {
            let id = tree.new_other();
            tree.append(parent, id);
        }
    }
}

fn parse_xml_str(text: &str) -> Result<Tree, Malformed> {
    let mut reader = quick_xml::Reader::from_str(text);
    let config = reader.config_mut();
    config.check_end_names = true;
    config.check_comments = true;
    config.expand_empty_elements = false;
    config.trim_text(false);
    let mut builder = Builder {
        tree: None,
        open: Vec::new(),
        scopes: Vec::new(),
        declared: HashSet::new(),
    };
    loop {
        match reader.read_event().map_err(|_| Malformed)? {
            Event::Start(element) => builder.start(&element)?,
            Event::Empty(element) => {
                builder.start(&element)?;
                builder.end();
            }
            Event::End(_) => builder.end(),
            Event::Text(text) => builder.push_text(&text.xml10_content())?,
            Event::CData(data) => {
                let data: &str = data.as_ref();
                if builder.open.is_empty() {
                    return Err(Malformed);
                }
                builder.push_text(&data.replace("\r\n", "\n"))?;
            }
            Event::GeneralRef(reference) => {
                if reference.is_char_ref() {
                    let c = reference
                        .resolve_char_ref()
                        .map_err(|_| Malformed)?
                        .ok_or(Malformed)?;
                    if builder.open.is_empty() {
                        return Err(Malformed);
                    }
                    builder.push_text(c.encode_utf8(&mut [0; 4]))?;
                } else {
                    let name: &str = &reference;
                    let replacement = match name {
                        "lt" => "<",
                        "gt" => ">",
                        "amp" => "&",
                        "apos" => "'",
                        "quot" => "\"",
                        _ if builder.declared.contains(name) => "",
                        _ => return Err(Malformed),
                    };
                    if builder.open.is_empty() {
                        return Err(Malformed);
                    }
                    builder.push_text(replacement)?;
                }
            }
            Event::Comment(_) | Event::PI(_) => builder.other(),
            Event::DocType(doctype) => {
                for caps in ENTITY_DECL.captures_iter(&doctype) {
                    builder.declared.insert(caps[1].to_string());
                }
            }
            Event::Decl(_) => {}
            Event::Eof => break,
        }
    }
    if !builder.open.is_empty() {
        return Err(Malformed);
    }
    builder.tree.ok_or(Malformed)
}

/// A document the XML parser refused, read the way a browser would.
fn parse_html(text: &str) -> Tree {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(text);
    let html = dom
        .document
        .children
        .borrow()
        .iter()
        .find(|child| matches!(child.data, NodeData::Element { .. }))
        .cloned();
    let mut tree = Tree::with_root("html");
    if let Some(html) = html {
        let root = tree.root;
        copy_attrs(&mut tree, root, &html);
        let mut stack: Vec<(Handle, NodeId)> = vec![(html, tree.root)];
        while let Some((handle, parent)) = stack.pop() {
            let children = handle.children.borrow().clone();
            let mut pending = Vec::new();
            for child in children {
                match &child.data {
                    NodeData::Text { contents } => {
                        let text = contents.borrow();
                        let target = match tree.last_child(parent) {
                            Some(last) => &mut tree.node_mut(last).tail,
                            None => &mut tree.node_mut(parent).text,
                        };
                        target.push_str(&text);
                    }
                    NodeData::Element { name, .. } => {
                        let id = tree.new_element(&name.local);
                        tree.append(parent, id);
                        copy_attrs(&mut tree, id, &child);
                        pending.push((child.clone(), id));
                    }
                    NodeData::Comment { .. } | NodeData::ProcessingInstruction { .. } => {
                        let id = tree.new_other();
                        tree.append(parent, id);
                    }
                    NodeData::Document | NodeData::Doctype { .. } => {}
                }
            }
            // children are visited after this node's own list is complete; order doesn't matter
            // for correctness because each child only appends under itself
            stack.extend(pending.into_iter().rev());
        }
    }
    // the rcdom drops recursively; keep it from overflowing on deep nesting
    drop_iteratively(dom.document);
    tree
}

fn copy_attrs(tree: &mut Tree, id: NodeId, handle: &Handle) {
    if let NodeData::Element { attrs, .. } = &handle.data {
        let attrs = attrs.borrow();
        let node = tree.node_mut(id);
        for attr in attrs.iter() {
            let key = match &attr.name.prefix {
                Some(prefix) => format!("{prefix}:{}", attr.name.local),
                None => attr.name.local.to_string(),
            };
            if node.attrs.iter().any(|existing| existing.key == key) {
                continue;
            }
            node.attrs.push(Attr {
                raw: key.clone(),
                key,
                value: attr.value.to_string(),
            });
        }
    }
}

fn drop_iteratively(root: Handle) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        stack.extend(node.children.take());
    }
}

/// The HTML parser keeps characters XML forbids, and they couldn't be written back out.
fn drop_control_chars(tree: &mut Tree) {
    for id in tree.iter(tree.root) {
        let node = tree.node_mut(id);
        if node.text.chars().any(is_control) {
            node.text.retain(|c| !is_control(c));
        }
        if node.tail.chars().any(is_control) {
            node.tail.retain(|c| !is_control(c));
        }
        if node.kind != Kind::Element {
            continue;
        }
        let dirty = node
            .attrs
            .iter()
            .any(|attr| attr.key.chars().any(is_control) || attr.value.chars().any(is_control));
        if !dirty {
            continue;
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut kept: Vec<Attr> = Vec::new();
        for mut attr in std::mem::take(&mut node.attrs) {
            attr.key.retain(|c| !is_control(c));
            attr.raw.retain(|c| !is_control(c));
            attr.value.retain(|c| !is_control(c));
            if !is_name(&attr.raw) {
                continue; // a name no XML document could have
            }
            match seen.get(&attr.key) {
                Some(&index) => kept[index].value = attr.value,
                None => {
                    seen.insert(attr.key.clone(), kept.len());
                    kept.push(attr);
                }
            }
        }
        node.attrs = kept;
    }
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_' || first == ':')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{b7}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_formed_xhtml_reads_as_xml_with_namespaced_attributes() {
        let doc = br#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body epub:type="bodymatter"><p>a&nbsp;b &amp; c&#8217;</p></body></html>"#;
        let tree = parse_markup(doc);
        let body = tree.iter(tree.root)[1];
        assert_eq!(tree.tag(body), "body");
        assert_eq!(
            tree.get(body, "{http://www.idpf.org/2007/ops}type"),
            Some("bodymatter")
        );
        assert_eq!(tree.visible_text(body), "a\u{a0}b & c\u{2019}");
    }

    #[test]
    fn malformed_markup_falls_back_to_html() {
        let tree = parse_markup(b"<html><body><p>one<br>two</p><p epub:type=x>three");
        let text = tree.visible_text(tree.root);
        assert_eq!(text, "onetwothree");
        let p = tree
            .iter(tree.root)
            .into_iter()
            .filter(|&id| tree.tag(id) == "p")
            .nth(1)
            .unwrap();
        assert_eq!(tree.get(p, "epub:type"), Some("x"));
    }

    #[test]
    fn declared_entities_are_left_out_not_expanded() {
        let doc = b"<?xml version=\"1.0\"?><!DOCTYPE html [<!ENTITY a \"aaaa\"><!ENTITY x SYSTEM \"file:///etc/passwd\">]><html><body><p>&a;&x;ok</p></body></html>";
        let tree = parse_markup(doc);
        assert_eq!(tree.visible_text(tree.root), "ok");
    }

    #[test]
    fn strict_xml_refuses_html_entities_and_second_roots() {
        assert!(parse_xml(b"<a>&nbsp;</a>").is_err());
        assert!(parse_xml(b"<a/><b/>").is_err());
        assert!(parse_xml(b"<a><b></a>").is_err());
        assert!(parse_xml(b"<a>").is_err());
        assert!(parse_xml(b"<a>&#1;</a>").is_err());
        assert!(parse_xml(b"<a x='1' x='2'/>").is_err());
    }

    #[test]
    fn control_characters_are_dropped_from_html() {
        let tree = parse_markup(b"<html><body><p>Be&#1;fore</p><p x\x01y='a\x02b'>z</p>");
        assert_eq!(tree.visible_text(tree.root), "Beforez");
        let p = tree
            .iter(tree.root)
            .into_iter()
            .filter(|&id| tree.tag(id) == "p")
            .nth(1)
            .unwrap();
        assert_eq!(tree.get(p, "xy"), Some("ab"));
    }
}
