//! Turn keep/drop decisions into the text the voice reads, and into the chapter preview.
//!
//! Export uses the same `cleaned_body`, so the preview's character count can't drift from the file.

use std::collections::HashMap;
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::model::{Book, Chapter};
use crate::presets::{Overrides, Preset, block_drop, chapter_drop, is_included};
use crate::text::{char_len, collapse, is_space, strip, strip_invisible_chars};
use crate::tree::{NodeId, Tree};
use crate::xmlutil::{find_body, strip_invisible};

const LEAF_BLOCKS: [&str; 13] = [
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "blockquote",
    "pre",
    "figcaption",
    "td",
    "th",
];
const NESTED_EXTRA: [&str; 7] = ["div", "section", "ul", "ol", "aside", "figure", "table"];

static DROP_CAP_CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)drop[-_]?cap|first[-_]?letter").unwrap());
static JOIN_HYPHEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([A-Za-z])-\s+([a-z])").unwrap());
static KEEP_HYPHEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([A-Za-z])-\s+([A-Z])").unwrap());
static RAISED_AFTER_PUNCT: LazyLock<FancyRegex> =
    LazyLock::new(|| FancyRegex::new(r#"(?<=[.,;:!?"'”’)\]}])[⁰¹²³⁴⁵⁶⁷⁸⁹]+"#).unwrap());
static RAISED_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[⁰¹²³⁴⁵⁶⁷⁸⁹]{2,}").unwrap());
static QUOTE_NUMBER: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r#"(?<=[A-Za-z0-9.!?])([”"’»])\s*\[?\d{1,3}\]?(?!\d)"#).unwrap()
});
static STOP_NUMBER: LazyLock<FancyRegex> =
    LazyLock::new(|| FancyRegex::new(r"(?<=[A-Za-z])([.!?])\[?\d{1,3}\]?(?!\d)").unwrap());

/// The spoken text of the whole book, and how many characters each chapter contributes.
pub fn spoken_document(
    book: &Book,
    preset: Preset,
    overrides: &Overrides,
) -> (String, Vec<(String, usize)>) {
    let mut parts = Vec::new();
    let mut counts = Vec::with_capacity(book.chapters.len());
    for chapter in &book.chapters {
        let text = cleaned_body(chapter, preset, overrides)
            .map(|(tree, body)| blocks_to_text(&tree, body))
            .unwrap_or_default();
        counts.push((chapter.id.clone(), char_len(&text)));
        if !text.is_empty() {
            parts.push(text);
        }
    }
    (strip(&parts.join("\n\n")).to_string(), counts)
}

pub fn spoken_text(book: &Book, preset: Preset, overrides: &Overrides) -> String {
    spoken_document(book, preset, overrides).0
}

/// A copy of the chapter body with dropped blocks removed and prose normalized, or None when
/// nothing of the chapter is read.
pub fn cleaned_body(
    chapter: &Chapter,
    preset: Preset,
    overrides: &Overrides,
) -> Option<(Tree, NodeId)> {
    if !is_included(&chapter.id, chapter_drop(&chapter.role, preset), overrides) {
        return None;
    }
    let mut tree = chapter.tree.clone();
    let body = find_body(&tree);
    tree.detach(body);
    let kinds: HashMap<&str, &str> = chapter
        .marks
        .iter()
        .map(|mark| (mark.id.as_str(), mark.kind.as_str()))
        .collect();
    for id in tree.iter(body) {
        let Some(mark) = tree.node(id).mark.clone() else {
            continue;
        };
        let Some(kind) = kinds.get(mark.as_str()) else {
            continue;
        };
        if !is_included(&mark, block_drop(kind, preset), overrides) {
            tree.replace_with_text(id, "");
        }
    }
    for id in tree.iter(body) {
        if matches!(tree.tag(id), "script" | "style") {
            tree.replace_with_text(id, "");
        }
    }
    for id in tree.iter(body) {
        if LEAF_BLOCKS.contains(&tree.tag(id)) && !has_nested_block(&tree, id) {
            normalize_leaf(&mut tree, id);
        }
    }
    for id in tree.iter(body) {
        if tree.tag(id) == "img" {
            image_to_paragraph(&mut tree, id);
        }
    }
    drop_empty(&mut tree, body);
    if collapse(&tree.visible_text(body)).is_empty() {
        return None;
    }
    Some((tree, body))
}

/// Leaf blocks in reading order, as (tag, text). Export and the spoken text both use this.
pub fn iter_blocks(tree: &Tree, body: NodeId) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    for id in tree.iter(body) {
        let name = tree.tag(id);
        if !LEAF_BLOCKS.contains(&name) || has_nested_block(tree, id) {
            continue;
        }
        let own = &tree.node(id).text;
        let text = if own.is_empty() {
            collapse(&tree.visible_text(id))
        } else {
            collapse(own)
        };
        if !text.is_empty() {
            blocks.push((name.to_string(), text));
        }
    }
    blocks
}

pub fn blocks_to_text(tree: &Tree, body: NodeId) -> String {
    let texts: Vec<String> = iter_blocks(tree, body)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    strip(&texts.join("\n\n")).to_string()
}

fn has_nested_block(tree: &Tree, id: NodeId) -> bool {
    tree.children(id).into_iter().any(|child| {
        let tag = tree.tag(child);
        LEAF_BLOCKS.contains(&tag) || NESTED_EXTRA.contains(&tag)
    })
}

fn normalize_leaf(tree: &mut Tree, id: NodeId) {
    unwrap_drop_caps(tree, id);
    for img in tree.iter(id) {
        if tree.tag(img) == "img" {
            let alt = collapse(tree.attr(img, "alt"));
            tree.replace_with_text(img, &alt);
        }
    }
    for br in tree.iter(id) {
        if tree.tag(br) == "br" {
            tree.replace_with_text(br, "\n");
        }
    }
    strip_invisible(tree, id);
    let text = strip_invisible_chars(&tree.visible_text(id));
    let text = JOIN_HYPHEN.replace_all(&text, "${1}${2}");
    let text = KEEP_HYPHEN.replace_all(&text, "${1}-${2}");
    let text = strip_superscript_refs(&text);
    let text = collapse(&text);
    tree.clear_children(id);
    tree.node_mut(id).text = text;
}

/// Citation numbers after a closing quote, whether raised or typed as 13.
pub fn strip_superscript_refs(text: &str) -> String {
    let text = RAISED_AFTER_PUNCT.replace_all(text, "");
    let text = RAISED_RUN.replace_all(&text, "");
    let text = QUOTE_NUMBER.replace_all(&text, "$1");
    STOP_NUMBER.replace_all(&text, "$1").into_owned()
}

fn unwrap_drop_caps(tree: &mut Tree, id: NodeId) {
    for child in tree.children(id) {
        let name = tree.tag(child).to_string();
        let drop_cap_class = DROP_CAP_CLASS.is_match(tree.attr(child, "class"));
        if name == "span" && (drop_cap_class || single_letter_span(tree, id, child)) {
            let text = collapse(&tree.visible_text(child));
            tree.replace_with_text(child, &text);
        } else if name == "img" {
            let alt = strip(tree.attr(child, "alt")).to_string();
            if char_len(&alt) == 1 && (drop_cap_class || tree.first_child(id) == Some(child)) {
                tree.replace_with_text(child, &alt);
            }
        }
    }
}

fn single_letter_span(tree: &Tree, parent: NodeId, span: NodeId) -> bool {
    if tree.first_child(parent) != Some(span) {
        return false;
    }
    let text = collapse(&tree.visible_text(span));
    let mut chars = text.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return false;
    };
    if !letter.is_alphabetic() {
        return false;
    }
    let tail = &tree.node(span).tail;
    tail.trim_start_matches(is_space)
        .chars()
        .next()
        .is_some_and(char::is_lowercase)
}

fn image_to_paragraph(tree: &mut Tree, id: NodeId) {
    let alt = collapse(tree.attr(id, "alt"));
    if tree.parent(id).is_none() {
        return;
    }
    if alt.is_empty() {
        tree.replace_with_text(id, "");
        return;
    }
    let paragraph = tree.new_element("p");
    tree.node_mut(paragraph).text = alt;
    tree.node_mut(paragraph).tail = tree.node(id).tail.clone();
    tree.replace(id, paragraph);
}

fn drop_empty(tree: &mut Tree, body: NodeId) {
    for id in tree.iter(body).into_iter().rev() {
        if id == body {
            continue;
        }
        match tree.tag(id) {
            "img" => tree.replace_with_text(id, ""),
            "br" | "hr" => {}
            _ => {
                if collapse(&tree.visible_text(id)).is_empty() {
                    tree.replace_with_text(id, "");
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The chapter preview: the book's own text, split into paragraphs, with every toggleable piece
// marked so the window can strike it out and put it back on a click.

/// How a preview paragraph is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaStyle {
    Body,
    Heading(u8),
    Pre,
    Quote,
    ListItem,
}

/// A stretch of text with the same marks and emphasis.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    /// The marks this text sits inside, as indexes into the chapter's marks, outermost first. A
    /// click toggles the innermost; the text is struck if any of them is left out.
    pub marks: Vec<usize>,
    pub italic: bool,
    pub bold: bool,
    pub raised: bool,
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    pub style: ParaStyle,
    pub runs: Vec<Run>,
}

const PREVIEW_BLOCKS: [&str; 33] = [
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "blockquote",
    "pre",
    "figcaption",
    "td",
    "th",
    "div",
    "section",
    "article",
    "ul",
    "ol",
    "aside",
    "figure",
    "table",
    "header",
    "footer",
    "nav",
    "dl",
    "dt",
    "dd",
    "tr",
    "caption",
    "main",
    "address",
    "center",
    "hr",
];

#[derive(Clone)]
struct Ctx {
    marks: Vec<usize>,
    italic: bool,
    bold: bool,
    raised: bool,
    pre: bool,
    style: ParaStyle,
}

struct PreviewBuilder {
    paragraphs: Vec<Paragraph>,
    runs: Vec<Run>,
    style: ParaStyle,
    /// Whitespace was seen and not yet written (it collapses into one space before the next word).
    space: bool,
}

impl PreviewBuilder {
    fn push(&mut self, text: &str, ctx: &Ctx) {
        let mut out = String::new();
        if ctx.pre {
            out.push_str(text);
        } else {
            for c in text.chars() {
                if is_space(c) {
                    self.space = true;
                } else {
                    if self.space && !(self.runs.is_empty() && out.is_empty()) {
                        out.push(' ');
                    }
                    self.space = false;
                    out.push(c);
                }
            }
        }
        if out.is_empty() {
            return;
        }
        if let Some(last) = self.runs.last_mut()
            && last.marks == ctx.marks
            && (last.italic, last.bold, last.raised) == (ctx.italic, ctx.bold, ctx.raised)
        {
            last.text.push_str(&out);
            return;
        }
        self.runs.push(Run {
            text: out,
            marks: ctx.marks.clone(),
            italic: ctx.italic,
            bold: ctx.bold,
            raised: ctx.raised,
        });
    }

    fn line_break(&mut self, ctx: &Ctx) {
        self.space = false;
        if !self.runs.is_empty() {
            self.push_raw("\n", ctx);
        }
    }

    fn push_raw(&mut self, text: &str, ctx: &Ctx) {
        let pre = Ctx {
            pre: true,
            ..ctx.clone()
        };
        self.push(text, &pre);
    }

    fn flush(&mut self) {
        self.space = false;
        if let Some(last) = self.runs.last_mut() {
            let trimmed = last.text.trim_end_matches(is_space).len();
            last.text.truncate(trimmed);
        }
        self.runs.retain(|run| !run.text.is_empty());
        if self.runs.iter().any(|run| !strip(&run.text).is_empty()) {
            self.paragraphs.push(Paragraph {
                style: self.style,
                runs: std::mem::take(&mut self.runs),
            });
        }
        self.runs.clear();
    }
}

/// The chapter as it reads in the book, paragraph by paragraph, with every mark it has.
pub fn chapter_preview(chapter: &Chapter) -> Vec<Paragraph> {
    enum Step {
        Open(NodeId, Ctx),
        Text(NodeId, Ctx),
        Close(ParaStyle, bool),
    }
    let index: HashMap<&str, usize> = chapter
        .marks
        .iter()
        .enumerate()
        .map(|(i, mark)| (mark.id.as_str(), i))
        .collect();
    let tree = &chapter.tree;
    let body = find_body(tree);
    let mut builder = PreviewBuilder {
        paragraphs: Vec::new(),
        runs: Vec::new(),
        style: ParaStyle::Body,
        space: false,
    };
    let root = Ctx {
        marks: Vec::new(),
        italic: false,
        bold: false,
        raised: false,
        pre: false,
        style: ParaStyle::Body,
    };
    let mut stack = vec![Step::Open(body, root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Text(id, ctx) => {
                let tail = &tree.node(id).tail;
                if !tail.is_empty() {
                    builder.push(tail, &ctx);
                }
            }
            Step::Close(outer, block) => {
                if block {
                    builder.flush();
                    builder.style = outer;
                }
            }
            Step::Open(id, parent) => {
                if !tree.is_element(id) {
                    continue;
                }
                let name = tree.tag(id);
                if matches!(name, "script" | "style" | "head" | "title") {
                    continue;
                }
                let mut ctx = parent.clone();
                if let Some(&i) = tree.node(id).mark.as_deref().and_then(|m| index.get(m)) {
                    ctx.marks.push(i);
                }
                match name {
                    "em" | "i" | "cite" | "dfn" | "var" => ctx.italic = true,
                    "strong" | "b" => ctx.bold = true,
                    "sup" => ctx.raised = true,
                    "pre" => ctx.pre = true,
                    _ => {}
                }
                if name == "img" {
                    let alt = collapse(tree.attr(id, "alt"));
                    let label = if alt.is_empty() {
                        "[image]".to_string()
                    } else {
                        format!("[image: {alt}]")
                    };
                    builder.push(&label, &ctx);
                    continue;
                }
                if name == "br" {
                    builder.line_break(&ctx);
                    continue;
                }
                let block = PREVIEW_BLOCKS.contains(&name);
                let outer = builder.style;
                if block {
                    builder.flush();
                    ctx.style = match name {
                        "h1" => ParaStyle::Heading(1),
                        "h2" => ParaStyle::Heading(2),
                        "h3" => ParaStyle::Heading(3),
                        "h4" | "h5" | "h6" => ParaStyle::Heading(4),
                        "pre" => ParaStyle::Pre,
                        "blockquote" => ParaStyle::Quote,
                        "li" => ParaStyle::ListItem,
                        _ => parent.style,
                    };
                    builder.style = ctx.style;
                }
                stack.push(Step::Close(outer, block));
                let children = tree.children(id);
                for &child in children.iter().rev() {
                    stack.push(Step::Text(child, ctx.clone()));
                    stack.push(Step::Open(child, ctx.clone()));
                }
                let text = &tree.node(id).text;
                if !text.is_empty() {
                    builder.push(text, &ctx);
                }
            }
        }
    }
    builder.flush();
    builder.paragraphs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superscript_refs_match_python() {
        assert_eq!(
            strip_superscript_refs("He called it a weapon.”11 I agreed."),
            "He called it a weapon.” I agreed."
        );
        assert_eq!(
            strip_superscript_refs("Plain unicode.”¹¹ Next."),
            "Plain unicode.” Next."
        );
        assert_eq!(strip_superscript_refs("significance.2"), "significance.");
        assert_eq!(
            strip_superscript_refs("Pi is 3.14 in 2013."),
            "Pi is 3.14 in 2013."
        );
        assert_eq!(strip_superscript_refs("year ”2013 x"), "year ”2013 x");
    }
}
