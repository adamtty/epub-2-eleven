//! What the cleaner keeps and cuts, ported from the Python version's tests.

mod support;

use std::path::Path;

use epubclean::{
    Book, ErrorKind, Overrides, Preset, export_epub, open_book, parse_epub, spoken_text,
};
use support::{Options, hyphen_book, make_epub, pdf_book, semantic_book, xhtml};

fn load(path: &Path) -> Book {
    open_book(path).unwrap()
}

fn chapter<'a>(book: &'a Book, role: &str) -> &'a epubclean::Chapter {
    book.chapters.iter().find(|c| c.role == role).unwrap()
}

fn none() -> Overrides {
    Overrides::new()
}

fn with(id: &str, keep: bool) -> Overrides {
    Overrides::from([(id.to_string(), keep)])
}

#[test]
fn narration_keeps_the_story_and_drops_furniture() {
    let dir = tempfile::tempdir().unwrap();
    let book = load(&semantic_book(&dir.path().join("Sample.epub")));
    let text = spoken_text(&book, Preset::Narration, &none());
    for kept in ["Before the road.", "She walked in.", "The Road"] {
        assert!(text.contains(kept), "{kept}");
    }
    for leftover in [
        "All rights reserved.",
        "For you.",
        "Read this first.",
        "Context matters.",
        "Later on.",
        "A note.",
        "The valley.",
        "A map of the road",
        "RUNNING",
        "47",
        "Cover",
    ] {
        assert!(!text.contains(leftover), "{leftover}");
    }
    assert!(!text.contains('1'));
    assert_eq!(chapter(&book, "prologue").role, "prologue");
    assert!(chapter(&book, "preface").reason.starts_with("Heading is"));
}

#[test]
fn conservative_keeps_notes_and_front_matter() {
    let dir = tempfile::tempdir().unwrap();
    let book = load(&semantic_book(&dir.path().join("Sample.epub")));
    let text = spoken_text(&book, Preset::Conservative, &none());
    for kept in [
        "For you.",
        "Read this first.",
        "Context matters.",
        "Before the road.",
        "She walked in.",
        "A note.",
        "The valley.",
        "A map of the road",
        "Later on.",
    ] {
        assert!(text.contains(kept), "{kept}");
    }
    for dropped in ["All rights reserved.", "RUNNING", "47", "Cover"] {
        assert!(!text.contains(dropped), "{dropped}");
    }
    assert!(!text.contains('1'));
}

#[test]
fn repeated_headers_and_page_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let book = load(&pdf_book(&dir.path().join("Gazette.epub")));
    let text = spoken_text(&book, Preset::Narration, &none());
    assert!(!text.contains("BOOK TITLE"));
    for page in ["14", "15", "16"] {
        assert!(!text.contains(page));
    }
    for kept in ["Alpha text here.", "Beta text here.", "Gamma text here."] {
        assert!(text.contains(kept));
    }
    let (one, two, three) = (
        text.find("Chapter One").unwrap(),
        text.find("Chapter Two").unwrap(),
        text.find("Chapter Three").unwrap(),
    );
    assert!(one < two && two < three);
    let header = book.chapters[0]
        .marks
        .iter()
        .find(|m| m.text == "BOOK TITLE")
        .unwrap();
    assert_eq!(header.kind, "header");
}

#[test]
fn drop_caps_and_hyphens() {
    let dir = tempfile::tempdir().unwrap();
    let book = load(&hyphen_book(&dir.path().join("Words.epub")));
    let text = spoken_text(&book, Preset::Narration, &none());
    for kept in [
        "The night.",
        "Say hello now.",
        "A hello there.",
        "Meet Jean-Luc today.",
    ] {
        assert!(text.contains(kept), "{kept} in {text:?}");
    }
    assert!(!text.contains("hel-"));
    assert!(!text.contains('\u{ad}'));
}

#[test]
fn override_puts_a_cut_back() {
    let dir = tempfile::tempdir().unwrap();
    let book = load(&semantic_book(&dir.path().join("Sample.epub")));
    let copyright = chapter(&book, "copyright");
    let page = chapter(&book, "body")
        .marks
        .iter()
        .find(|m| m.text == "47")
        .unwrap();
    assert!(
        spoken_text(&book, Preset::Narration, &with(&copyright.id, true))
            .contains("All rights reserved.")
    );
    assert!(spoken_text(&book, Preset::Narration, &with(&page.id, true)).contains("47"));
    let intro = chapter(&book, "introduction");
    assert!(
        !spoken_text(&book, Preset::Conservative, &with(&intro.id, false))
            .contains("Context matters.")
    );
}

#[test]
fn superscript_references_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let body = "<h1>The Quote</h1>\
        <p>He called it a weapon.\u{201d}<sup>11</sup> I agreed.</p>\
        <p>Plain unicode.\u{201d}\u{b9}\u{b9} Next.</p>\
        <p>Area is 4 m<sup>2</sup> today.</p>\
        <p>The 1<sup>st</sup> day.</p>\
        <p>demanding documentary proof for popularly-held beliefs.\u{201d}13</p>\
        <p>Her book had taken on a broader significance.2</p>\
        <p>Pi is about 3.14 and the year was 2013.</p>";
    let path = make_epub(
        &dir.path().join("refs.epub"),
        &[("text/c.xhtml", xhtml(body, None))],
        Options::default(),
    );
    let book = load(&path);
    for preset in [Preset::Narration, Preset::Conservative] {
        let text = spoken_text(&book, preset, &none());
        assert!(text.contains("He called it a weapon.\u{201d} I agreed."));
        assert!(text.contains("Plain unicode.\u{201d} Next."));
        assert!(!text.contains("11"));
        assert!(!text.contains("\u{b9}\u{b9}"));
        assert!(text.contains("Area is 4 m2 today."));
        assert!(text.contains("The 1st day."));
        assert!(text.contains("popularly-held beliefs.\u{201d}"));
        assert!(!text.contains("beliefs.\u{201d}13"));
        assert!(text.contains("broader significance."));
        assert!(!text.contains("significance.2"));
        assert!(text.contains("3.14"));
        assert!(text.contains("2013"));
    }
}

#[test]
fn multiple_glued_references_in_one_tail_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let body = "<h1>References</h1><p><em>He said</em> beliefs.\u{201d}13 More.\u{201d}14</p>";
    let path = make_epub(
        &dir.path().join("refs.epub"),
        &[("text/c.xhtml", xhtml(body, None))],
        Options::default(),
    );
    let book = load(&path);
    assert_eq!(
        spoken_text(&book, Preset::Narration, &none()),
        "References\n\nHe said beliefs.\u{201d} More.\u{201d}"
    );
    let references: Vec<&str> = book.chapters[0]
        .marks
        .iter()
        .filter(|m| m.kind == "reference")
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(references, ["13", "14"]);
}

#[test]
fn preview_marks_the_page_number_and_keeps_the_running_head() {
    let dir = tempfile::tempdir().unwrap();
    let book = load(&semantic_book(&dir.path().join("Sample.epub")));
    let body = chapter(&book, "body");
    let preview = epubclean::chapter_preview(body);
    let runs: Vec<&epubclean::render::Run> = preview.iter().flat_map(|p| &p.runs).collect();
    let marked = |text: &str| {
        runs.iter()
            .find(|r| r.text.contains(text))
            .and_then(|r| r.marks.last())
            .map(|&i| body.marks[i].kind.as_str())
    };
    assert_eq!(marked("RUNNING"), Some("header"));
    assert_eq!(marked("47"), Some("page-number"));
    assert_eq!(marked("She walked in."), Some("prose"));
    assert_eq!(marked("[image: A map of the road]"), Some("image"));
    let note = runs.iter().find(|r| r.text == "1").unwrap();
    assert_eq!(body.marks[*note.marks.last().unwrap()].kind, "noteref");
}

#[test]
fn export_matches_the_spoken_text() {
    let dir = tempfile::tempdir().unwrap();
    let source = semantic_book(&dir.path().join("Sample.epub"));
    let book = load(&source);
    let expected = spoken_text(&book, Preset::Narration, &none());
    let dest = export_epub(
        &book,
        &dir.path().join("Sample-elevenlabs.epub"),
        Preset::Narration,
        &none(),
    )
    .unwrap();

    let mut archive = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
    {
        let first = archive.by_index(0).unwrap();
        assert_eq!(first.name().unwrap(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    }
    let read = |archive: &mut zip::ZipArchive<std::fs::File>, name: &str| {
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut archive.by_name(name).unwrap(), &mut data).unwrap();
        data
    };
    assert_eq!(read(&mut archive, "mimetype"), b"application/epub+zip");
    assert_eq!(read(&mut archive, "EPUB/cover.png"), b"png-cover-bytes");
    let opf = String::from_utf8(read(&mut archive, "EPUB/content.opf")).unwrap();
    assert!(archive.by_name("META-INF/encryption.xml").is_err());
    for needle in [
        "Test House",
        "A road.",
        "urn:uuid:test",
        "properties=\"cover-image\"",
    ] {
        assert!(opf.contains(needle), "{needle}");
    }

    let cleaned = load(&dest);
    assert_eq!(cleaned.title, "Sample");
    assert_eq!(cleaned.author, "Ada Writer");
    assert_eq!(cleaned.language, "en");
    assert_eq!(cleaned.chapters[0].role, "cover");
    assert_eq!(cleaned.chapters.len(), 3);
    assert_eq!(
        spoken_text(&cleaned, Preset::Conservative, &none()),
        expected
    );
    assert!(!expected.contains("Test House"));
}

#[test]
fn drm_and_fixed_layout_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let doc = || [("text/c.xhtml", xhtml("<h1>Secret</h1><p>Hidden.</p>", None))];
    let locked = make_epub(
        &dir.path().join("locked.epub"),
        &doc(),
        Options {
            encrypted: true,
            ..Default::default()
        },
    );
    let picture = make_epub(
        &dir.path().join("picture.epub"),
        &doc(),
        Options {
            pre_paginated: true,
            ..Default::default()
        },
    );
    let error = parse_epub(&locked).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Drm);
    assert!(error.message.contains("DRM"));
    let error = parse_epub(&picture).unwrap_err();
    assert_eq!(error.kind, ErrorKind::FixedLayout);
    assert!(error.message.contains("fixed-layout"));
}
