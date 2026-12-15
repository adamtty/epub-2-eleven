//! Decide what each chapter is, and which blocks inside it are furniture.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::model::{Book, Chapter, Mark};
use crate::text::{casefold, char_len, collapse, rstrip, strip, take_chars, words};
use crate::tree::{NodeId, Tree};
use crate::xmlutil::{HEADING_TAGS, epub_types, find_body};

fn type_to_role(token: &str) -> Option<&'static str> {
    Some(match token {
        "cover" => "cover",
        "titlepage" | "title-page" => "titlepage",
        "copyright-page" | "copyright" => "copyright",
        "colophon" => "colophon",
        "toc" | "landmarks" | "page-list" | "loi" | "lot" => "toc",
        "dedication" => "dedication",
        "preface" => "preface",
        "foreword" => "foreword",
        "introduction" | "intro" => "introduction",
        "acknowledgments" | "acknowledgements" => "acknowledgments",
        "index" => "index",
        "glossary" => "glossary",
        "bibliography" | "biblio" => "bibliography",
        "afterword" => "afterword",
        "prologue" => "prologue",
        "epilogue" => "epilogue",
        "endnotes" | "footnotes" | "rearnotes" => "notes",
        "bodymatter" | "chapter" => "body",
        _ => return None,
    })
}

const ROLE_PRIORITY: [&str; 20] = [
    "cover",
    "titlepage",
    "copyright",
    "colophon",
    "toc",
    "dedication",
    "preface",
    "foreword",
    "introduction",
    "acknowledgments",
    "also-by",
    "about-author",
    "index",
    "glossary",
    "bibliography",
    "afterword",
    "notes",
    "prologue",
    "epilogue",
    "body",
];

fn guide_to_role(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "cover" => "cover",
        "title-page" => "titlepage",
        "copyright-page" => "copyright",
        "toc" | "loi" | "lot" => "toc",
        "dedication" => "dedication",
        "preface" => "preface",
        "foreword" => "foreword",
        "introduction" => "introduction",
        "acknowledgments" | "acknowledgements" => "acknowledgments",
        "bibliography" => "bibliography",
        "index" => "index",
        "glossary" => "glossary",
        "epilogue" => "epilogue",
        "prologue" => "prologue",
        "notes" => "notes",
        "colophon" => "colophon",
        _ => return None,
    })
}

fn rules(list: &[(&str, &'static str)]) -> Vec<(Regex, &'static str)> {
    list.iter()
        .map(|(pattern, role)| (Regex::new(pattern).unwrap(), *role))
        .collect()
}

static HEADING_RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    rules(&[
        (r"^(the )?(table of )?contents$", "toc"),
        (r"^copyrights?( page)?$", "copyright"),
        (r"^title pages?$", "titlepage"),
        (r"^dedications?$", "dedication"),
        (r"^prefaces?$", "preface"),
        (r"^forewords?$", "foreword"),
        (r"^introductions?$", "introduction"),
        (r"^acknowledge?ments$", "acknowledgments"),
        (r"^also by\b", "also-by"),
        (r"^about the authors?$", "about-author"),
        (r"^index$", "index"),
        (r"^glossary$", "glossary"),
        (r"^bibliograph(y|ies)$", "bibliography"),
        (r"^afterwords?$", "afterword"),
        (r"^prologues?$", "prologue"),
        (r"^epilogues?$", "epilogue"),
        (r"^colophons?$", "colophon"),
        (r"^(end ?)?notes$", "notes"),
        (r"^footnotes$", "notes"),
    ])
});

static FILENAME_RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    rules(&[
        (r"(^|[^a-z])cover([^a-z]|$)", "cover"),
        (r"titlepage|title-page|title_page", "titlepage"),
        (r"(^|[^a-z])copyright", "copyright"),
        (r"(^|[^a-z])(toc|contents)([^a-z]|$)", "toc"),
        (r"dedicat", "dedication"),
        (r"preface", "preface"),
        (r"foreword", "foreword"),
        (r"(^|[^a-z])intro(duction)?([^a-z]|$)", "introduction"),
        (r"acknowledg", "acknowledgments"),
        (r"also-?by|other-?books", "also-by"),
        (r"about-?the-?author|about-?author", "about-author"),
        (r"(^|[^a-z])index([^a-z]|$)", "index"),
        (r"glossar", "glossary"),
        (r"biblio", "bibliography"),
        (r"afterword", "afterword"),
        (r"prologue", "prologue"),
        (r"epilogue", "epilogue"),
        (r"colophon", "colophon"),
        (r"footnote|endnote", "notes"),
    ])
});

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

static FURNITURE_CLASS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?i)(?:^|[^a-z0-9])(?:",
        r"running[-_ ]?heads?|running[-_ ]?headers?|running[-_ ]?footers?|",
        r"page[-_ ]?numbers?|page[-_ ]?nums?|pagenumbers?|pagenums?|",
        r"headers?|footers?|pagetops?|pagebottoms?",
        r")(?:[^a-z0-9]|$)",
    ))
});
static PAGE_NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:page\s+)?\d{1,4}$"));
static ROMAN_PAGE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^[ivxlcdm]{1,8}$"));
static NOTE_HREF: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)(?:footnote|endnote|rearnote|(?:^|[#/_.-])(?:fn|note|n)[-_]?\d)"));
static LABEL_JUNK: LazyLock<Regex> = LazyLock::new(|| re(r"[^a-z0-9'\s]"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));
static RIGHTS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)all rights reserved|\bisbn\b"));
static FOOTER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)footer"));
static DROP_CAP: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)drop[-_]?cap|first[-_]?letter"));
static REFERENCE_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?i)^(?:[\[\(])?(?:\d{1,4}|[ivxlcdm]{1,6}|\*+|†+|‡+|§+|¶+)",
        r"(?:\s*[,;–—-]\s*(?:[\[\(])?(?:\d{1,4}|[ivxlcdm]{1,6})(?:[\]\)])?)*",
        r"(?:[\]\)])?$",
    ))
});
static SUPERSCRIPT_CLASS: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:^|[^a-z])(?:sup|superscript|super|noteref|footnote(?:-?ref)?|endnote(?:-?ref)?)(?:[^a-z]|$)",
    )
});
static VERTICAL_SUPER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)vertical-align\s*:\s*super"));
static NOTE_SIGNAL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)footnote|endnote|noteref"));
static STRONG_REFERENCE: LazyLock<Regex> = LazyLock::new(|| re(r"\d{2,}|[\[\(]|[*†‡§¶]"));
static EXPONENT_BASE: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\s)(?:[A-Za-z]|\d+)$"));
static ONE_DIGIT: LazyLock<Regex> = LazyLock::new(|| re(r"^\d$"));

// beliefs.”13, or a note glued to the stop: significance.2
static GLUED_CITATION: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r"(?<=[A-Za-z0-9.!?])([”\x22’»])(\s*)(\[?\d{1,3}\]?)(?!\d)").unwrap()
});
static GLUED_STOP: LazyLock<FancyRegex> =
    LazyLock::new(|| FancyRegex::new(r"(?<=[A-Za-z])[.!?](\[?\d{1,3}\]?)(?!\d)").unwrap());

const LEAF_TAGS: [&str; 13] = [
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "p",
    "pre",
    "figcaption",
    "li",
    "blockquote",
    "td",
    "th",
];
const WRAP_TAGS: [&str; 11] = [
    "div", "section", "article", "ul", "ol", "aside", "figure", "table", "header", "footer", "nav",
];

fn is_blockish(tag: &str) -> bool {
    LEAF_TAGS.contains(&tag) || WRAP_TAGS.contains(&tag)
}

pub fn classify_book(book: &mut Book) {
    let title = book.title.clone();
    for index in 0..book.chapters.len() {
        if book.chapters[index].spine_kind == "image" {
            let chapter = &mut book.chapters[index];
            chapter.role = "cover".into();
            chapter.reason = "The spine item is an image.".into();
        } else {
            let (role, reason) = classify_role(book, &book.chapters[index], index, &title);
            let chapter = &mut book.chapters[index];
            chapter.role = role;
            chapter.reason = reason;
        }
        let chapter = &mut book.chapters[index];
        mark_blocks(chapter);
        let body = find_body(&chapter.tree);
        chapter.original_chars = char_len(&collapse(&chapter.tree.visible_text(body)));
    }
    mark_repeated(book);
    let nav_labels = book.nav_labels.clone();
    for chapter in &mut book.chapters {
        refresh_heading(&nav_labels, chapter);
    }
}

fn classify_role(book: &Book, chapter: &Chapter, index: usize, title: &str) -> (String, String) {
    let tree = &chapter.tree;
    if let Some(role) = role_from_types(&document_types(tree)) {
        return (
            role.into(),
            format!("Marked as {} in the book.", role.replace('-', " ")),
        );
    }
    if let Some(landmark) = book.landmarks.get(&chapter.href)
        && let Some(role) = role_from_types(std::slice::from_ref(landmark))
        && role != "body"
    {
        return (role.into(), "Listed in the landmarks nav.".into());
    }
    if let Some(guide) = book.guide.get(&chapter.href)
        && let Some(role) = guide_to_role(guide)
    {
        return (role.into(), format!("Guide type is {guide}."));
    }
    let nav_label = book
        .nav_labels
        .get(&chapter.href)
        .cloned()
        .unwrap_or_default();
    for label in [nav_label, first_heading(tree)] {
        if let Some(role) = match_heading(&label) {
            return (role.into(), format!("Heading is “{}”.", strip(&label)));
        }
    }
    if let Some(role) = match_filename(&chapter.href) {
        return (role.into(), "The filename says what this file is.".into());
    }
    if is_link_toc(tree) {
        return (
            "toc".into(),
            "Mostly links, like a table of contents.".into(),
        );
    }
    if looks_like_copyright(tree) {
        return (
            "copyright".into(),
            "A short page that mentions rights or an ISBN.".into(),
        );
    }
    if looks_like_titlepage(title, tree, index) {
        return (
            "titlepage".into(),
            "A short opening page containing the book title.".into(),
        );
    }
    ("body".into(), "Chapter prose.".into())
}

fn document_types(tree: &Tree) -> Vec<String> {
    let mut tokens = Vec::new();
    for id in tree.iter(tree.root) {
        match tree.tag(id) {
            "html" | "body" => tokens.extend(epub_types(tree, id)),
            "section" | "article" => {
                if let Some(parent) = tree.parent(id)
                    && matches!(tree.tag(parent), "body" | "html")
                {
                    tokens.extend(epub_types(tree, id));
                }
            }
            _ => {}
        }
    }
    tokens
}

fn role_from_types(tokens: &[String]) -> Option<&'static str> {
    let roles: HashSet<&str> = tokens.iter().filter_map(|t| type_to_role(t)).collect();
    ROLE_PRIORITY.into_iter().find(|role| roles.contains(role))
}

fn match_heading(text: &str) -> Option<&'static str> {
    let label = norm_label(text);
    if label.is_empty() {
        return None;
    }
    HEADING_RULES
        .iter()
        .find(|(pattern, _)| pattern.is_match(&label))
        .map(|(_, role)| *role)
}

fn norm_label(text: &str) -> String {
    let folded = casefold(text).replace('’', "'");
    let cleaned = LABEL_JUNK.replace_all(&folded, " ");
    strip(&SPACES.replace_all(&cleaned, " ")).to_string()
}

fn match_filename(href: &str) -> Option<&'static str> {
    let name = href.rsplit('/').next().unwrap_or(href);
    let stem = casefold(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    FILENAME_RULES
        .iter()
        .find(|(pattern, _)| pattern.is_match(&stem))
        .map(|(_, role)| *role)
}

fn first_heading(tree: &Tree) -> String {
    crate::xmlutil::first_heading(tree)
}

fn is_link_toc(tree: &Tree) -> bool {
    let body = find_body(tree);
    let anchors: Vec<NodeId> = tree
        .iter(body)
        .into_iter()
        .filter(|&id| tree.tag(id) == "a" && !strip(tree.attr(id, "href")).is_empty())
        .collect();
    if anchors.len() < 5 {
        return false;
    }
    let total = collapse(&tree.visible_text(body));
    let linked = collapse(
        &anchors
            .iter()
            .map(|&id| collapse(&tree.visible_text(id)))
            .collect::<Vec<_>>()
            .join(" "),
    );
    if total.is_empty() {
        return true;
    }
    char_len(&linked) as f64 / char_len(&total) as f64 > 0.6
}

fn looks_like_copyright(tree: &Tree) -> bool {
    let text = collapse(&tree.visible_text(find_body(tree)));
    char_len(&text) <= 2500 && RIGHTS.is_match(&text)
}

/// A short opening file whose heading is the book title, not a chapter of sentences.
fn looks_like_titlepage(title: &str, tree: &Tree, index: usize) -> bool {
    if index > 2 || title.is_empty() {
        return false;
    }
    let heading = first_heading(tree);
    if heading.is_empty() || !norm_label(&heading).contains(&norm_label(title)) {
        return false;
    }
    let text = collapse(&tree.visible_text(find_body(tree)));
    let remainder = collapse(&casefold(&text).replacen(&casefold(&heading), "", 1));
    if text.is_empty() || char_len(&remainder) > 180 || words(&remainder).count() > 12 {
        return false;
    }
    // Two sentence endings means this is prose that happens to share the book's name.
    remainder
        .chars()
        .filter(|c| matches!(c, '.' | '!' | '?'))
        .count()
        < 2
}

fn mark_blocks(chapter: &mut Chapter) {
    let body = find_body(&chapter.tree);
    chapter.marks.clear();
    let mut counter = 0;
    let chapter_id = chapter.id.clone();
    let tree = &mut chapter.tree;
    let marks = &mut chapter.marks;
    let mut mark = |tree: &mut Tree, id: NodeId, kind: &str, reason: &str| {
        let mark_id = format!("{chapter_id}-b{counter}");
        counter += 1;
        let node = tree.node_mut(id);
        node.mark = Some(mark_id.clone());
        node.mark_kind = Some(kind.to_string());
        let text = take_chars(&collapse(&tree.visible_text(id)), 160);
        marks.push(Mark {
            id: mark_id,
            kind: kind.to_string(),
            reason: reason.to_string(),
            text,
        });
    };

    for id in tree.iter(body) {
        if !tree.is_element(id) || id == body {
            continue;
        }
        if inside_junk(tree, id) {
            continue;
        }
        let name = tree.tag(id).to_string();
        if matches!(name.as_str(), "script" | "style") {
            continue;
        }
        if let Some((kind, reason)) = classify_element(tree, id, &name) {
            mark(tree, id, kind, reason);
            continue;
        }
        if (LEAF_TAGS.contains(&name.as_str())
            || matches!(name.as_str(), "div" | "section" | "article"))
            && !has_block_child(tree, id)
            && !collapse(&tree.visible_text(id)).is_empty()
        {
            mark(tree, id, "prose", "");
        }
    }
    lift_glued_citations(tree, body, &mut mark);
}

fn inside_junk(tree: &Tree, id: NodeId) -> bool {
    let mut parent = tree.parent(id);
    while let Some(p) = parent {
        if let Some(kind) = &tree.node(p).mark_kind
            && kind != "prose"
        {
            return true;
        }
        parent = tree.parent(p);
    }
    false
}

/// Start and end of a citation number, leaving the punctuation in front of it.
fn citation_bounds(text: &str) -> Option<(usize, usize)> {
    let quote = GLUED_CITATION.captures(text).ok().flatten();
    let stop = GLUED_STOP.captures(text).ok().flatten();
    let quote_start = quote.as_ref().map(|c| c.get(0).unwrap().start());
    let stop_start = stop.as_ref().map(|c| c.get(0).unwrap().start());
    match (quote_start, stop_start) {
        (Some(q), Some(s)) if q <= s => quote.unwrap().get(3).map(|m| (m.start(), m.end())),
        (Some(_), None) => quote.unwrap().get(3).map(|m| (m.start(), m.end())),
        (_, Some(_)) => stop.unwrap().get(1).map(|m| (m.start(), m.end())),
        (None, None) => None,
    }
}

/// Turns a trailing 13 after a closing quote into a reference that can be dropped.
fn lift_glued_citations(
    tree: &mut Tree,
    body: NodeId,
    mark: &mut impl FnMut(&mut Tree, NodeId, &str, &str),
) {
    for id in tree.iter(body) {
        if !tree.is_element(id) {
            continue;
        }
        if let Some(kind) = &tree.node(id).mark_kind
            && kind != "prose"
        {
            continue;
        }
        let text = tree.node(id).text.clone();
        if !text.is_empty()
            && let Some((start, end)) = citation_bounds(&text)
        {
            let span = tree.new_element("span");
            tree.node_mut(span).text = text[start..end].to_string();
            tree.node_mut(span).tail = text[end..].to_string();
            mark(tree, span, "reference", "Reference number.");
            tree.prepend(id, span);
            tree.node_mut(id).text = text[..start].to_string();
        }
        // follow sibling links, which also visits the spans added along the way, so several
        // citations in one tail are all found
        let mut child = tree.first_child(id);
        while let Some(c) = child {
            let tail = tree.node(c).tail.clone();
            if !tail.is_empty()
                && let Some((start, end)) = citation_bounds(&tail)
            {
                let span = tree.new_element("span");
                tree.node_mut(span).text = tail[start..end].to_string();
                tree.node_mut(span).tail = tail[end..].to_string();
                mark(tree, span, "reference", "Reference number.");
                tree.add_next(c, span);
                tree.node_mut(c).tail = tail[..start].to_string();
            }
            child = tree.next(c);
        }
    }
}

fn has_block_child(tree: &Tree, id: NodeId) -> bool {
    tree.children(id)
        .into_iter()
        .any(|c| is_blockish(tree.tag(c)))
}

fn blob(tree: &Tree, id: NodeId) -> String {
    format!("{} {}", tree.attr(id, "class"), tree.attr(id, "id"))
}

fn classify_element(tree: &Tree, id: NodeId, name: &str) -> Option<(&'static str, &'static str)> {
    let types: HashSet<String> = epub_types(tree, id).into_iter().collect();
    let text = collapse(&tree.visible_text(id));
    let short = char_len(&text) <= 80;
    let blob = blob(tree, id);
    let classed = FURNITURE_CLASS.is_match(&blob);
    let heading = HEADING_TAGS.contains(&name);

    if types.contains("pagebreak") || types.contains("page-break") {
        return Some(("pagebreak", "Page break."));
    }
    if ["footnote", "rearnote", "endnote"]
        .iter()
        .any(|t| types.contains(*t))
        && !heading
    {
        return Some(("footnote", "Footnote."));
    }
    if types.contains("noteref") || types.contains("rearnoteref") {
        return Some(("noteref", "Footnote marker."));
    }
    if name == "figcaption" {
        return Some(("caption", "Image caption."));
    }
    if name == "img" {
        let alt = strip(tree.attr(id, "alt"));
        if char_len(alt) == 1 && leading_drop_cap(tree, id) {
            return None;
        }
        return Some(("image", "Image."));
    }
    if is_superscript_reference(tree, id, name, &text) {
        return Some(("reference", "Reference number."));
    }
    if is_noteref_anchor(tree, id, name) {
        return Some(("noteref", "Footnote marker."));
    }
    if classed && short && !heading && !has_block_child(tree, id) {
        if PAGE_NUMBER.is_match(&text)
            || ROMAN_PAGE.is_match(&text)
            || casefold(&blob).contains("page")
        {
            return Some(("page-number", "Page number."));
        }
        if FOOTER.is_match(&blob) {
            return Some(("footer", "Running footer."));
        }
        return Some(("header", "Running header."));
    }
    if matches!(name, "p" | "div" | "span" | "li")
        && !text.is_empty()
        && PAGE_NUMBER.is_match(&text)
    {
        return Some(("page-number", "Page number."));
    }
    if name == "footer" && short && !text.is_empty() && !has_block_child(tree, id) {
        return Some(("footer", "Footer."));
    }
    None
}

fn leading_drop_cap(tree: &Tree, id: NodeId) -> bool {
    let Some(parent) = tree.parent(id) else {
        return false;
    };
    if tree.tag(parent) != "p" {
        return false;
    }
    if DROP_CAP.is_match(tree.attr(id, "class")) {
        return true;
    }
    tree.first_child(parent) == Some(id)
}

/// A raised citation number, like the 11 after a quotation.
fn is_superscript_reference(tree: &Tree, id: NodeId, name: &str, text: &str) -> bool {
    if text.is_empty() || char_len(text) > 20 || !REFERENCE_TEXT.is_match(text) {
        return false;
    }
    if !looks_raised(tree, id, name) {
        return false;
    }
    if note_signal(tree, id) {
        return true;
    }
    let before_text = text_before(tree, id);
    let before = rstrip(&before_text);
    if let Some(last) = before.chars().last()
        && ".,;:!?\"'”’)\\]}".contains(last)
    {
        return true;
    }
    if STRONG_REFERENCE.is_match(text) {
        return true;
    }
    // A single digit after one letter or a number is an exponent: m², 10⁶.
    if !before.is_empty() && EXPONENT_BASE.is_match(before) && ONE_DIGIT.is_match(text) {
        return false;
    }
    true
}

fn looks_raised(tree: &Tree, id: NodeId, name: &str) -> bool {
    if name == "sup" {
        return true;
    }
    if SUPERSCRIPT_CLASS.is_match(&blob(tree, id))
        || VERTICAL_SUPER.is_match(tree.attr(id, "style"))
    {
        return true;
    }
    if name == "a" {
        if tree.parent(id).is_some_and(|p| tree.tag(p) == "sup") {
            return true;
        }
        return tree.iter(id).into_iter().any(|c| tree.tag(c) == "sup");
    }
    false
}

fn is_noteref_type(tree: &Tree, id: NodeId) -> bool {
    epub_types(tree, id)
        .iter()
        .any(|t| t == "noteref" || t == "rearnoteref")
}

fn note_signal(tree: &Tree, id: NodeId) -> bool {
    let blob = format!(
        "{} {} {}",
        tree.attr(id, "class"),
        tree.attr(id, "id"),
        tree.attr(id, "href")
    );
    if NOTE_SIGNAL.is_match(&blob) || is_noteref_type(tree, id) {
        return true;
    }
    tree.iter(id)
        .into_iter()
        .skip(1)
        .any(|child| is_noteref_type(tree, child) || NOTE_SIGNAL.is_match(tree.attr(child, "href")))
}

fn text_before(tree: &Tree, id: NodeId) -> String {
    if let Some(previous) = tree.previous(id) {
        return tree.visible_text(previous) + &tree.node(previous).tail;
    }
    match tree.parent(id) {
        Some(parent) => tree.node(parent).text.clone(),
        None => String::new(),
    }
}

fn is_noteref_anchor(tree: &Tree, id: NodeId, name: &str) -> bool {
    if name != "a" {
        return false;
    }
    if is_noteref_type(tree, id) {
        return true;
    }
    let href = tree.attr(id, "href");
    let text = collapse(&tree.visible_text(id));
    if char_len(&text) > 6 {
        return false;
    }
    let parent_name = tree.parent(id).map_or("", |p| tree.tag(p));
    if parent_name == "sup" && href.starts_with('#') {
        return true;
    }
    !href.is_empty() && NOTE_HREF.is_match(href)
}

/// Marks in the order their elements appear in the chapter, with the element each is on.
fn ordered_marks(chapter: &Chapter) -> Vec<(NodeId, usize)> {
    let by_id: HashMap<&str, usize> = chapter
        .marks
        .iter()
        .enumerate()
        .map(|(i, mark)| (mark.id.as_str(), i))
        .collect();
    let tree = &chapter.tree;
    tree.iter(find_body(tree))
        .into_iter()
        .filter_map(|id| {
            let mark = tree.node(id).mark.as_deref()?;
            by_id.get(mark).map(|&i| (id, i))
        })
        .collect()
}

const NOT_REPEATED: [&str; 7] = [
    "footnote",
    "noteref",
    "reference",
    "caption",
    "image",
    "pagebreak",
    "page-number",
];

fn mark_repeated(book: &mut Book) {
    let total = book.chapters.len();
    if total < 2 {
        return;
    }
    // folded text -> (chapter index, mark index)
    let mut groups: Vec<(String, Vec<(usize, usize)>)> = Vec::new();
    let mut group_index: HashMap<String, usize> = HashMap::new();
    for (ci, chapter) in book.chapters.iter().enumerate() {
        let ordered = ordered_marks(chapter);
        let mut edge = HashSet::new();
        for &(_, mi) in ordered.iter().take(3) {
            edge.insert(mi);
        }
        for &(_, mi) in ordered.iter().skip(ordered.len().saturating_sub(3)) {
            edge.insert(mi);
        }
        let tree = &chapter.tree;
        for &(id, mi) in &ordered {
            let mark = &chapter.marks[mi];
            if NOT_REPEATED.contains(&mark.kind.as_str()) {
                continue;
            }
            let text = collapse(&tree.visible_text(id));
            let len = char_len(&text);
            if !(2..=80).contains(&len) {
                continue;
            }
            let classed = FURNITURE_CLASS.is_match(&blob(tree, id));
            if !edge.contains(&mi) && !classed && !matches!(tree.tag(id), "header" | "footer") {
                continue;
            }
            let key = casefold(&text);
            let gi = *group_index.entry(key.clone()).or_insert_with(|| {
                groups.push((key, Vec::new()));
                groups.len() - 1
            });
            groups[gi].1.push((ci, mi));
        }
    }
    for (_, hits) in groups {
        let chapter_ids: HashSet<usize> = hits.iter().map(|&(ci, _)| ci).collect();
        if chapter_ids.len() < 2 || chapter_ids.len() * 2 < total {
            continue;
        }
        let reason = format!("Repeated short line on {} chapters.", chapter_ids.len());
        for &(ci, mi) in &hits {
            let mark = &mut book.chapters[ci].marks[mi];
            if mark.kind == "prose" {
                mark.kind = "header".into();
                mark.reason = reason.clone();
            }
        }
        for ci in chapter_ids {
            sync_kind_attributes(&mut book.chapters[ci]);
        }
    }
}

fn sync_kind_attributes(chapter: &mut Chapter) {
    let kinds: HashMap<String, String> = chapter
        .marks
        .iter()
        .map(|mark| (mark.id.clone(), mark.kind.clone()))
        .collect();
    let body = find_body(&chapter.tree);
    for id in chapter.tree.iter(body) {
        let node = chapter.tree.node_mut(id);
        if let Some(kind) = node.mark.as_ref().and_then(|mark| kinds.get(mark)) {
            node.mark_kind = Some(kind.clone());
        }
    }
}

fn refresh_heading(nav_labels: &HashMap<String, String>, chapter: &mut Chapter) {
    let kinds: HashMap<&str, &str> = chapter
        .marks
        .iter()
        .map(|mark| (mark.id.as_str(), mark.kind.as_str()))
        .collect();
    let tree = &chapter.tree;
    for id in tree.iter(find_body(tree)) {
        if !HEADING_TAGS.contains(&tree.tag(id)) {
            continue;
        }
        let kind = tree
            .node(id)
            .mark
            .as_deref()
            .and_then(|mark| kinds.get(mark));
        if kind != Some(&"prose") {
            continue;
        }
        let text = collapse(&tree.visible_text(id));
        if !text.is_empty() {
            chapter.heading = text;
            return;
        }
    }
    if !chapter.heading.is_empty() && !heading_reclassified(chapter) {
        return;
    }
    if let Some(mark) = chapter
        .marks
        .iter()
        .find(|mark| mark.kind == "prose" && !mark.text.is_empty())
    {
        chapter.heading = take_chars(&mark.text, 120);
        return;
    }
    if let Some(label) = nav_labels
        .get(&chapter.href)
        .filter(|label| !label.is_empty())
    {
        chapter.heading = label.clone();
    } else if chapter.heading.is_empty() {
        chapter.heading = "Untitled".into();
    }
}

fn heading_reclassified(chapter: &Chapter) -> bool {
    let folded = casefold(&chapter.heading);
    chapter
        .marks
        .iter()
        .any(|mark| mark.kind != "prose" && casefold(&mark.text) == folded)
}
