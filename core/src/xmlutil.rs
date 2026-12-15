//! Namespace-tolerant helpers for EPUB XML and XHTML.

use crate::text::{collapse, strip_invisible_chars};
use crate::tree::{NodeId, Tree, local_part};

pub const HEADING_TAGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];

/// The element's `epub:type` tokens, lower-cased, whatever prefix the book bound to the namespace.
pub fn epub_types(tree: &Tree, id: NodeId) -> Vec<String> {
    let mut tokens = Vec::new();
    for attr in &tree.node(id).attrs {
        if local_part(&attr.key).to_lowercase() != "type" {
            continue;
        }
        let key = attr.key.to_lowercase();
        if key.contains("epub") || key.contains("idpf.org/2007/ops") {
            tokens.extend(crate::text::words(&attr.value).map(str::to_lowercase));
        }
    }
    tokens
}

pub fn find_body(tree: &Tree) -> NodeId {
    tree.iter(tree.root)
        .into_iter()
        .find(|&id| tree.tag(id) == "body")
        .unwrap_or(tree.root)
}

/// The text of the first heading with any, collapsed.
pub fn first_heading(tree: &Tree) -> String {
    for id in tree.iter(find_body(tree)) {
        if HEADING_TAGS.contains(&tree.tag(id)) {
            let text = collapse(&tree.visible_text(id));
            if !text.is_empty() {
                return text;
            }
        }
    }
    String::new()
}

/// Takes soft hyphens and other invisible characters out of all the text under an element.
pub fn strip_invisible(tree: &mut Tree, id: NodeId) {
    for node in tree.iter(id) {
        let is_element = tree.is_element(node);
        let n = tree.node_mut(node);
        if is_element && !n.text.is_empty() {
            n.text = strip_invisible_chars(&n.text);
        }
        if node != id && !n.tail.is_empty() {
            n.tail = strip_invisible_chars(&n.tail);
        }
    }
}
