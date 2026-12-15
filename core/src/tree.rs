//! A small mutable document tree with lxml's text/tail model.
//!
//! The cleaning rules were written against lxml: an element holds the text before its first child, and
//! each child holds the text after it (its tail). Keeping that model lets the rules port line for line.
//! Nodes live in one arena and link to their siblings, so moving to the next sibling, inserting after
//! a node and removing one are all constant time; every walk is iterative, so deep nesting can't
//! overflow the stack.

use std::collections::HashMap;

pub type NodeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Element,
    /// A comment or processing instruction: no name, no children, but it can have a tail.
    Other,
}

#[derive(Clone, Debug)]
pub struct Attr {
    /// The name as lxml reports it: `{namespace}local` for a namespaced attribute, otherwise as written.
    pub key: String,
    /// The name as written in the file, for writing it back out.
    pub raw: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    /// The element name as written (`dc:title`, `p`); empty for other nodes.
    pub raw: String,
    /// The local name, lower-cased, with any namespace or prefix removed; empty for other nodes.
    pub local: String,
    /// Namespace declarations made on this element, as (prefix, uri); the default namespace has prefix "".
    pub ns_decls: Vec<(String, String)>,
    pub attrs: Vec<Attr>,
    pub text: String,
    pub tail: String,
    /// The cleaner's own mark on this element: its id, and what kind of block it is.
    pub mark: Option<String>,
    pub mark_kind: Option<String>,
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    prev: Option<NodeId>,
    next: Option<NodeId>,
}

impl Node {
    fn new(kind: Kind) -> Self {
        Node {
            kind,
            raw: String::new(),
            local: String::new(),
            ns_decls: Vec::new(),
            attrs: Vec::new(),
            text: String::new(),
            tail: String::new(),
            mark: None,
            mark_kind: None,
            parent: None,
            first_child: None,
            last_child: None,
            prev: None,
            next: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Tree {
    nodes: Vec<Node>,
    pub root: NodeId,
}

/// The local part of a name: after any `{namespace}` and any `prefix:`.
pub fn local_part(name: &str) -> &str {
    let name = name.rsplit_once('}').map_or(name, |(_, local)| local);
    name.split_once(':').map_or(name, |(_, local)| local)
}

impl Tree {
    /// A tree holding one element, which is its root.
    pub fn with_root(raw: &str) -> Self {
        let mut tree = Tree {
            nodes: Vec::new(),
            root: 0,
        };
        tree.root = tree.new_element(raw);
        tree
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id]
    }

    /// A new element, not yet in the tree.
    pub fn new_element(&mut self, raw: &str) -> NodeId {
        let mut node = Node::new(Kind::Element);
        node.raw = raw.to_string();
        node.local = local_part(raw).to_lowercase();
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// A new comment or processing instruction, not yet in the tree.
    pub fn new_other(&mut self) -> NodeId {
        self.nodes.push(Node::new(Kind::Other));
        self.nodes.len() - 1
    }

    pub fn is_element(&self, id: NodeId) -> bool {
        self.nodes[id].kind == Kind::Element
    }

    /// lxml's tag name, lower-cased with the namespace removed; empty for comments.
    pub fn tag(&self, id: NodeId) -> &str {
        &self.nodes[id].local
    }

    pub fn get(&self, id: NodeId, key: &str) -> Option<&str> {
        self.nodes[id]
            .attrs
            .iter()
            .find(|attr| attr.key == key)
            .map(|attr| attr.value.as_str())
    }

    /// The attribute's value, or "" when it isn't set.
    pub fn attr(&self, id: NodeId, key: &str) -> &str {
        self.get(id, key).unwrap_or("")
    }

    pub fn set(&mut self, id: NodeId, key: &str, value: &str) {
        let attrs = &mut self.nodes[id].attrs;
        match attrs.iter_mut().find(|attr| attr.key == key) {
            Some(attr) => attr.value = value.to_string(),
            None => attrs.push(Attr {
                key: key.to_string(),
                raw: key.to_string(),
                value: value.to_string(),
            }),
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn previous(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].prev
    }

    pub fn next(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].next
    }

    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].first_child
    }

    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].last_child
    }

    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut child = self.nodes[id].first_child;
        while let Some(c) = child {
            out.push(c);
            child = self.nodes[c].next;
        }
        out
    }

    pub fn has_children(&self, id: NodeId) -> bool {
        self.nodes[id].first_child.is_some()
    }

    /// The node and everything under it, in document order (lxml's `iter()`).
    pub fn iter(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            out.push(node);
            let mut child = self.nodes[node].last_child;
            while let Some(c) = child {
                stack.push(c);
                child = self.nodes[c].prev;
            }
        }
        out
    }

    /// How many nodes `iter` would visit, without collecting them.
    pub fn count(&self, id: NodeId, stop_after: usize) -> usize {
        let mut count = 0;
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            count += 1;
            if count > stop_after {
                break;
            }
            let mut child = self.nodes[node].first_child;
            while let Some(c) = child {
                stack.push(c);
                child = self.nodes[c].next;
            }
        }
        count
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        let last = self.nodes[parent].last_child;
        self.nodes[child].parent = Some(parent);
        self.nodes[child].prev = last;
        self.nodes[child].next = None;
        match last {
            Some(last) => self.nodes[last].next = Some(child),
            None => self.nodes[parent].first_child = Some(child),
        }
        self.nodes[parent].last_child = Some(child);
    }

    /// Puts `child` first under `parent` (lxml's `insert(0, child)`).
    pub fn prepend(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        let first = self.nodes[parent].first_child;
        self.nodes[child].parent = Some(parent);
        self.nodes[child].prev = None;
        self.nodes[child].next = first;
        match first {
            Some(first) => self.nodes[first].prev = Some(child),
            None => self.nodes[parent].last_child = Some(child),
        }
        self.nodes[parent].first_child = Some(child);
    }

    /// Puts `new` right after `node` (lxml's `addnext`); each keeps its own tail.
    pub fn add_next(&mut self, node: NodeId, new: NodeId) {
        let Some(parent) = self.nodes[node].parent else {
            return;
        };
        self.detach(new);
        let next = self.nodes[node].next;
        self.nodes[new].parent = Some(parent);
        self.nodes[new].prev = Some(node);
        self.nodes[new].next = next;
        self.nodes[node].next = Some(new);
        match next {
            Some(next) => self.nodes[next].prev = Some(new),
            None => self.nodes[parent].last_child = Some(new),
        }
    }

    /// Takes the node out of its parent, with everything under it. Its tail goes with it.
    pub fn detach(&mut self, id: NodeId) {
        let Some(parent) = self.nodes[id].parent else {
            return;
        };
        let (prev, next) = (self.nodes[id].prev, self.nodes[id].next);
        match prev {
            Some(prev) => self.nodes[prev].next = next,
            None => self.nodes[parent].first_child = next,
        }
        match next {
            Some(next) => self.nodes[next].prev = prev,
            None => self.nodes[parent].last_child = prev,
        }
        let node = &mut self.nodes[id];
        node.parent = None;
        node.prev = None;
        node.next = None;
    }

    /// Puts `new` where `old` was and takes `old` out.
    pub fn replace(&mut self, old: NodeId, new: NodeId) {
        if self.nodes[old].parent.is_none() {
            return;
        }
        self.add_next(old, new);
        self.detach(old);
    }

    /// Removes every child of the node.
    pub fn clear_children(&mut self, id: NodeId) {
        for child in self.children(id) {
            self.detach(child);
        }
    }

    /// Text a reader would see: the text of every element under this one, skipping scripts and
    /// styles, and the tails of everything (lxml's `visible_text`).
    pub fn visible_text(&self, id: NodeId) -> String {
        self.collect_text(id, true)
    }

    /// All the text under the node, with tails, like lxml's `itertext()`.
    pub fn itertext(&self, id: NodeId) -> String {
        self.collect_text(id, false)
    }

    fn collect_text(&self, id: NodeId, skip_scripts: bool) -> String {
        enum Step {
            Visit(NodeId),
            Tail(NodeId),
        }
        let mut out = String::new();
        let mut stack = vec![Step::Visit(id)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Visit(node) => {
                    if !self.is_element(node) {
                        continue;
                    }
                    if skip_scripts && matches!(self.tag(node), "script" | "style") {
                        continue;
                    }
                    out.push_str(&self.nodes[node].text);
                    let mut child = self.nodes[node].last_child;
                    while let Some(c) = child {
                        stack.push(Step::Tail(c));
                        stack.push(Step::Visit(c));
                        child = self.nodes[c].prev;
                    }
                }
                Step::Tail(node) => out.push_str(&self.nodes[node].tail),
            }
        }
        out
    }

    /// Removes an element and leaves `text` in its place, followed by the words that came after it.
    pub fn replace_with_text(&mut self, id: NodeId, text: &str) {
        let Some(parent) = self.nodes[id].parent else {
            return;
        };
        let tail = std::mem::take(&mut self.nodes[id].tail);
        match self.nodes[id].prev {
            Some(prev) => {
                let prev_tail = &mut self.nodes[prev].tail;
                prev_tail.push_str(text);
                prev_tail.push_str(&tail);
            }
            None => {
                let parent_text = &mut self.nodes[parent].text;
                parent_text.push_str(text);
                parent_text.push_str(&tail);
            }
        }
        self.nodes[id].tail = tail;
        self.detach(id);
    }

    /// The namespaces in scope at a node, from its ancestors' declarations and its own.
    pub fn namespaces_in_scope(&self, id: NodeId) -> HashMap<String, String> {
        let mut chain = vec![id];
        let mut node = id;
        while let Some(parent) = self.nodes[node].parent {
            chain.push(parent);
            node = parent;
        }
        let mut scope = HashMap::new();
        for node in chain.into_iter().rev() {
            for (prefix, uri) in &self.nodes[node].ns_decls {
                scope.insert(prefix.clone(), uri.clone());
            }
        }
        scope
    }

    /// The element as XML, with the namespaces it inherits declared on it so it stands alone.
    pub fn to_xml(&self, id: NodeId) -> String {
        let mut out = String::new();
        let inherited = self.namespaces_in_scope(id);
        self.write_xml(id, &mut out, Some(&inherited));
        out
    }

    fn write_xml(&self, id: NodeId, out: &mut String, inherited: Option<&HashMap<String, String>>) {
        enum Step {
            Open(NodeId, bool),
            Close(NodeId, bool),
        }
        let mut stack = vec![Step::Open(id, true)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Open(node, top) => {
                    let n = &self.nodes[node];
                    if n.kind == Kind::Other {
                        // comments and processing instructions aren't kept; their tails are
                        if !top {
                            out.push_str(&escape_text(&n.tail));
                        }
                        continue;
                    }
                    out.push('<');
                    out.push_str(&n.raw);
                    let mut declared: Vec<&(String, String)> = n.ns_decls.iter().collect();
                    let mut extra = Vec::new();
                    if top && let Some(inherited) = inherited {
                        let mut names: Vec<_> = inherited.iter().collect();
                        names.sort();
                        for (prefix, uri) in names {
                            if !n.ns_decls.iter().any(|(p, _)| p == prefix) {
                                extra.push((prefix.clone(), uri.clone()));
                            }
                        }
                    }
                    declared.extend(extra.iter());
                    for (prefix, uri) in declared {
                        if prefix.is_empty() {
                            out.push_str(" xmlns=\"");
                        } else {
                            out.push_str(" xmlns:");
                            out.push_str(prefix);
                            out.push_str("=\"");
                        }
                        out.push_str(&escape_attr(uri));
                        out.push('"');
                    }
                    for attr in &n.attrs {
                        out.push(' ');
                        out.push_str(&attr.raw);
                        out.push_str("=\"");
                        out.push_str(&escape_attr(&attr.value));
                        out.push('"');
                    }
                    if n.first_child.is_none() && n.text.is_empty() {
                        out.push_str("/>");
                        if !top {
                            out.push_str(&escape_text(&n.tail));
                        }
                        continue;
                    }
                    out.push('>');
                    out.push_str(&escape_text(&n.text));
                    stack.push(Step::Close(node, top));
                    let mut child = n.last_child;
                    while let Some(c) = child {
                        stack.push(Step::Open(c, false));
                        child = self.nodes[c].prev;
                    }
                }
                Step::Close(node, top) => {
                    out.push_str("</");
                    out.push_str(&self.nodes[node].raw);
                    out.push('>');
                    if !top {
                        out.push_str(&escape_text(&self.nodes[node].tail));
                    }
                }
            }
        }
    }
}

pub fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn escape_attr(text: &str) -> String {
    escape_text(text)
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#9;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Tree, NodeId, NodeId, NodeId) {
        // <p>a<b>B</b>c<i>I</i>d</p>
        let mut tree = Tree::with_root("p");
        let p = tree.root;
        tree.node_mut(p).text = "a".into();
        let b = tree.new_element("b");
        tree.node_mut(b).text = "B".into();
        tree.node_mut(b).tail = "c".into();
        let i = tree.new_element("i");
        tree.node_mut(i).text = "I".into();
        tree.node_mut(i).tail = "d".into();
        tree.append(p, b);
        tree.append(p, i);
        (tree, p, b, i)
    }

    #[test]
    fn text_and_tails_read_in_order() {
        let (tree, p, _, _) = sample();
        assert_eq!(tree.visible_text(p), "aBcId");
    }

    #[test]
    fn replacing_with_text_keeps_the_words_after_it() {
        let (mut tree, p, b, i) = sample();
        tree.replace_with_text(b, "_");
        assert_eq!(tree.node(p).text, "a_c");
        tree.replace_with_text(i, "");
        assert_eq!(tree.visible_text(p), "a_cd");
        assert!(!tree.has_children(p));
    }

    #[test]
    fn add_next_keeps_each_tail_with_its_element() {
        let (mut tree, p, b, _) = sample();
        let span = tree.new_element("span");
        tree.node_mut(span).text = "S".into();
        tree.node_mut(span).tail = "t".into();
        tree.add_next(b, span);
        assert_eq!(tree.visible_text(p), "aBcStId");
    }

    #[test]
    fn deep_nesting_walks_without_recursion() {
        let mut tree = Tree::with_root("div");
        let mut parent = tree.root;
        for _ in 0..200_000 {
            let child = tree.new_element("div");
            tree.append(parent, child);
            parent = child;
        }
        tree.node_mut(parent).text = "deep".into();
        assert_eq!(tree.visible_text(tree.root), "deep");
        assert_eq!(tree.iter(tree.root).len(), 200_001);
        assert!(tree.to_xml(tree.root).contains("deep"));
    }
}
