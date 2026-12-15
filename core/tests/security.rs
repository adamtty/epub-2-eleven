//! Hostile EPUBs: what a crafted file must not be able to do. Ported from the Python version's tests.

mod support;

use std::path::Path;

use epubclean::{
    Limits, Overrides, Preset, chapter_preview, export_epub, open_book, parse_epub,
    parse_epub_with, spoken_text,
};
use support::{Options, make_epub, rewrite_member, semantic_book, write_zip, xhtml};

fn none() -> Overrides {
    Overrides::new()
}

fn one_chapter(dir: &Path, doc: String) -> std::path::PathBuf {
    make_epub(
        &dir.join("x.epub"),
        &[("text/c.xhtml", doc)],
        Options::default(),
    )
}

const HOSTILE: [&str; 18] = [
    r#"<base href="https://evil.example/"/>"#,
    r#"<p><a href="javascript:alert(1)">x</a></p>"#,
    r#"<p><a href=" JaVaScRiPt:alert(1)">x</a></p>"#,
    r#"<p><a href="https://evil.example/">x</a></p>"#,
    r#"<p><img src="x" onerror="alert(1)" alt="pic"/></p>"#,
    r#"<p onclick="alert(1)" onmouseover="alert(1)">hi</p>"#,
    r#"<iframe src="https://evil.example/"></iframe>"#,
    r#"<object data="x.swf"></object>"#,
    r#"<form action="https://evil.example/"><button formaction="x">go</button></form>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg"><a href="javascript:alert(1)"><text>t</text></a></svg>"#,
    r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><mi xlink:href="javascript:1" xmlns:xlink="http://www.w3.org/1999/xlink">x</mi></math>"#,
    r#"<meta http-equiv="refresh" content="0;url=https://evil.example/"/>"#,
    r#"<link rel="stylesheet" href="https://evil.example/x.css"/>"#,
    r#"<p style="background:url(https://evil.example/)">styled</p>"#,
    r#"<p id="error">clobber</p>"#,
    "<script>alert(1)</script><style>*{}</style>",
    "<noscript><p>&lt;img src=x onerror=alert(1)&gt;</p></noscript>",
    r#"<p xmlns:x="urn:x" x:onclick="alert(1)">ns</p>"#,
];

/// The preview is plain text in the window, so markup can't run; it must still read without panics,
/// and scripts and styles never show.
#[test]
fn hostile_markup_previews_as_text() {
    let dir = tempfile::tempdir().unwrap();
    for body in HOSTILE {
        let book = open_book(&one_chapter(
            dir.path(),
            xhtml(&format!("<h1>One</h1>{body}"), None),
        ))
        .unwrap();
        let text: String = chapter_preview(&book.chapters[0])
            .iter()
            .flat_map(|p| p.runs.iter().map(|r| r.text.as_str()))
            .collect();
        assert!(text.starts_with("One"), "{body}: {text}");
        assert!(
            !text.contains("alert(1)</") && !text.contains("*{}"),
            "{body}: {text}"
        );
        spoken_text(&book, Preset::Conservative, &none());
    }
}

#[test]
fn entities_are_not_expanded() {
    // billion laughs: if the parser expanded these the chapter would be gigabytes
    let mut lol = String::from(r#"<!ENTITY l0 "lol">"#);
    for i in 1..10 {
        lol.push_str(&format!(
            r#"<!ENTITY l{i} "{}">"#,
            format!("&l{};", i - 1).repeat(10)
        ));
    }
    let doc = format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE html [{lol}]>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Laughs</h1><p>&l9;</p><p>Plain words.</p></body></html>"
    );
    let dir = tempfile::tempdir().unwrap();
    let book = open_book(&one_chapter(dir.path(), doc)).unwrap();
    let text = spoken_text(&book, Preset::Conservative, &none());
    assert!(text.contains("Plain words."));
    assert!(text.len() < 1000);
}

#[test]
fn external_entities_are_not_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret.txt");
    std::fs::write(&secret, "TOP-SECRET-VALUE").unwrap();
    let doc = format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE html [<!ENTITY xxe SYSTEM \"file://{}\">]>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>X</h1><p>&xxe;</p><p>Words.</p></body></html>",
        secret.display()
    );
    let book = open_book(&one_chapter(dir.path(), doc)).unwrap();
    assert!(!spoken_text(&book, Preset::Conservative, &none()).contains("TOP-SECRET-VALUE"));
}

#[test]
fn external_entity_in_package_document_is_not_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret.txt");
    std::fs::write(&secret, "TOP-SECRET-VALUE").unwrap();
    let path = make_epub(
        &dir.path().join("x.epub"),
        &[("text/c.xhtml", xhtml("<h1>X</h1><p>Words.</p>", None))],
        Options {
            title: Some("&xxe;".into()),
            ..Default::default()
        },
    );
    let doctype = format!(
        "?>\n<!DOCTYPE package [<!ENTITY xxe SYSTEM \"file://{}\">]>",
        secret.display()
    );
    rewrite_member(&path, "OEBPS/content.opf", |data| {
        String::from_utf8(data)
            .unwrap()
            .replacen("?>", &doctype, 1)
            .into_bytes()
    });
    if let Ok(book) = open_book(&path) {
        assert!(!book.title.contains("TOP-SECRET-VALUE"));
    }
}

fn small(max_member: u64) -> Limits {
    Limits {
        max_member,
        ..Limits::default()
    }
}

#[test]
fn zip_bomb_member_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let big = format!("<p>{}</p>", "a".repeat(5000));
    let path = one_chapter(dir.path(), xhtml(&format!("<h1>Big</h1>{big}"), None));
    let error = parse_epub_with(&path, &small(1024)).unwrap_err();
    assert!(error.message.contains("too large"), "{error}");
}

#[test]
fn lying_zip_size_header_is_still_capped() {
    let dir = tempfile::tempdir().unwrap();
    let big = format!("<p>{}</p>", "a".repeat(5000));
    let path = one_chapter(dir.path(), xhtml(&format!("<h1>Big</h1>{big}"), None));
    shrink_declared_size(&path, "OEBPS/text/c.xhtml", 10);
    assert!(parse_epub_with(&path, &small(1024)).is_err());
}

#[test]
fn total_unpacked_size_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let docs: Vec<(String, String)> = (0..5)
        .map(|i| {
            (
                format!("text/c{i}.xhtml"),
                xhtml(&format!("<h1>C{i}</h1><p>{}</p>", "b".repeat(1500)), None),
            )
        })
        .collect();
    let docs: Vec<(&str, String)> = docs.iter().map(|(h, c)| (h.as_str(), c.clone())).collect();
    let path = make_epub(&dir.path().join("x.epub"), &docs, Options::default());
    let limits = Limits {
        max_total: 4096,
        ..Limits::default()
    };
    let error = parse_epub_with(&path, &limits).unwrap_err();
    assert!(error.message.contains("unpacks"), "{error}");
}

#[test]
fn document_node_count_is_capped() {
    let doc = xhtml(&format!("<h1>Many</h1>{}", "<p>x</p>".repeat(20)), None);
    let limits = Limits {
        max_document_nodes: 10,
        ..Limits::default()
    };
    let error = epubclean::epub::parse_markup(doc.as_bytes(), &limits).unwrap_err();
    assert!(error.message.contains("too much markup"));
}

#[test]
fn total_retained_node_count_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let docs: Vec<(String, String)> = (0..3)
        .map(|i| {
            (
                format!("text/c{i}.xhtml"),
                xhtml(&format!("<h1>C{i}</h1>{}", "<p>x</p>".repeat(8)), None),
            )
        })
        .collect();
    let docs: Vec<(&str, String)> = docs.iter().map(|(h, c)| (h.as_str(), c.clone())).collect();
    let path = make_epub(&dir.path().join("x.epub"), &docs, Options::default());
    let limits = Limits {
        max_document_nodes: 100,
        max_book_nodes: 20,
        ..Limits::default()
    };
    let error = parse_epub_with(&path, &limits).unwrap_err();
    assert!(error.message.contains("too much markup"));
}

#[test]
fn deep_nesting_is_a_clean_error_or_reads() {
    let dir = tempfile::tempdir().unwrap();
    let deep = format!(
        "{}<p>Deep.</p>{}",
        "<div>".repeat(5000),
        "</div>".repeat(5000)
    );
    let path = one_chapter(dir.path(), xhtml(&format!("<h1>Deep</h1>{deep}"), None));
    if let Ok(book) = open_book(&path) {
        assert!(spoken_text(&book, Preset::Narration, &none()).contains("Deep."));
        chapter_preview(&book.chapters[0]);
        export_epub(
            &book,
            &dir.path().join("out.epub"),
            Preset::Narration,
            &none(),
        )
        .unwrap();
    }
    // and the same through the HTML parser, which a stray tag sends it to
    let deep = format!(
        "<html><body><h1>Deep</h1>{}<p>Deep.<br></p>",
        "<div>".repeat(5000)
    );
    let path = one_chapter(dir.path(), deep);
    if let Ok(book) = open_book(&path) {
        spoken_text(&book, Preset::Narration, &none());
    }
}

#[test]
fn junk_files_are_clean_errors() {
    let dir = tempfile::tempdir().unwrap();
    for data in [&b""[..], b"PK\x03\x04garbage", b"not a zip at all"] {
        let path = dir.path().join("x.epub");
        std::fs::write(&path, data).unwrap();
        assert!(parse_epub(&path).is_err());
    }
}

#[test]
fn missing_package_document_is_a_clean_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.epub");
    write_zip(
        &path,
        &[
            ("mimetype".into(), b"application/epub+zip".to_vec()),
            (
                "META-INF/container.xml".into(),
                br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="nope.opf"/></rootfiles></container>"#.to_vec(),
            ),
        ],
    );
    assert!(parse_epub(&path).is_err());
}

#[cfg(unix)]
#[test]
fn export_replaces_a_symlink_instead_of_writing_through_it() {
    let dir = tempfile::tempdir().unwrap();
    let book = open_book(&semantic_book(&dir.path().join("Sample.epub"))).unwrap();
    let victim = dir.path().join("victim.txt");
    std::fs::write(&victim, "keep me").unwrap();
    let dest = dir.path().join("out.epub");
    std::os::unix::fs::symlink(&victim, &dest).unwrap();
    export_epub(&book, &dest, Preset::Narration, &none()).unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
    assert!(
        !std::fs::symlink_metadata(&dest)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).is_ok());
}

#[test]
fn failed_export_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let book = open_book(&semantic_book(&dir.path().join("Sample.epub"))).unwrap();
    let out = dir.path().join("out");
    // a folder that isn't empty can't be renamed over, so the final step fails
    std::fs::create_dir_all(out.join("book.epub").join("inside")).unwrap();
    assert!(export_epub(&book, &out.join("book.epub"), Preset::Narration, &none()).is_err());
    let left: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["book.epub"]);
}

// Found by fuzzing the Python version; the crashing inputs are in tests/fuzz-corpus/.

#[test]
fn control_characters_in_a_chapter_are_dropped() {
    // not well-formed, so it goes through the HTML parser, which keeps &#1; as a raw U+0001
    let dir = tempfile::tempdir().unwrap();
    let doc = "<html><body><h1>Ctl</h1><p>Be&#1;fore 1. After&#8;.</p><p x\u{1}y='a\u{2}b'>z</p>";
    let book = open_book(&one_chapter(dir.path(), doc.into())).unwrap();
    let text = spoken_text(&book, Preset::Conservative, &none());
    assert!(text.contains("Before"));
    assert!(!text.contains('\u{1}') && !text.contains('\u{8}'));
    export_epub(
        &book,
        &dir.path().join("out.epub"),
        Preset::Conservative,
        &none(),
    )
    .unwrap();
}

#[test]
fn fuzz_corpus_regressions_read_cleanly() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fuzz-corpus/chapter");
    let dir = tempfile::tempdir().unwrap();
    let mut seeds: Vec<_> = std::fs::read_dir(&corpus)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    seeds.sort();
    for seed in seeds {
        let raw = std::fs::read(&seed).unwrap();
        let path = make_epub(
            &dir.path().join("x.epub"),
            &[("text/c.xhtml", String::new())],
            Options::default(),
        );
        rewrite_member(&path, "OEBPS/text/c.xhtml", |_| raw.clone());
        let Ok(book) = open_book(&path) else {
            continue;
        };
        spoken_text(&book, Preset::Narration, &none());
        for chapter in &book.chapters {
            chapter_preview(chapter);
        }
        let _ = export_epub(
            &book,
            &dir.path().join("out.epub"),
            Preset::Conservative,
            &none(),
        );
    }
}

#[test]
fn text_after_metadata_does_not_break_export() {
    let dir = tempfile::tempdir().unwrap();
    let path = one_chapter(dir.path(), xhtml("<h1>One</h1><p>Words.</p>", None));
    rewrite_member(&path, "OEBPS/content.opf", |data| {
        String::from_utf8(data)
            .unwrap()
            .replacen("</metadata>", "</metadata>stray", 1)
            .into_bytes()
    });
    let book = open_book(&path).unwrap();
    let out = dir.path().join("out.epub");
    export_epub(&book, &out, Preset::Narration, &none()).unwrap();
    assert!(zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).is_ok());
}

#[test]
fn metadata_with_odd_prefixes_exports_as_valid_xml() {
    let dir = tempfile::tempdir().unwrap();
    let path = one_chapter(dir.path(), xhtml("<h1>One</h1><p>Words.</p>", None));
    // a package that binds the OPF namespace to a prefix and has no title or language
    rewrite_member(&path, "OEBPS/content.opf", |data| {
        let opf = String::from_utf8(data).unwrap();
        let opf = opf
            .replace("<package xmlns=", "<opf:package xmlns:opf=")
            .replace("</package>", "</opf:package>")
            .replace("<metadata ", "<opf:metadata ")
            .replace("</metadata>", "</opf:metadata>")
            .replace("<manifest>", "<opf:manifest>")
            .replace("</manifest>", "</opf:manifest>")
            .replace("<item ", "<opf:item ")
            .replace("<spine>", "<opf:spine>")
            .replace("</spine>", "</opf:spine>")
            .replace("<itemref ", "<opf:itemref ");
        let opf = regex::Regex::new(r"<dc:(title|language)>[^<]*</dc:(title|language)>")
            .unwrap()
            .replace_all(&opf, "");
        opf.into_owned().into_bytes()
    });
    let book = open_book(&path).unwrap();
    let out = dir.path().join("out.epub");
    export_epub(&book, &out, Preset::Narration, &none()).unwrap();
    let again = open_book(&out).unwrap();
    assert_eq!(again.title, "x");
    assert_eq!(again.language, "en");
    assert_eq!(
        spoken_text(&again, Preset::Narration, &none()),
        "One\n\nWords."
    );
}

/// Patches the central directory and local header so the member claims to be tiny.
fn shrink_declared_size(path: &Path, name: &str, size: u32) {
    let mut data = std::fs::read(path).unwrap();
    let encoded = name.as_bytes();
    let mut local_offset = None;
    let mut i = 0;
    while let Some(pos) = find(&data[i..], b"PK\x01\x02") {
        let central = i + pos;
        let name_len = u16::from_le_bytes([data[central + 28], data[central + 29]]) as usize;
        if &data[central + 46..central + 46 + name_len] == encoded {
            data[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
            local_offset = Some(u32::from_le_bytes(
                data[central + 42..central + 46].try_into().unwrap(),
            ) as usize);
            break;
        }
        i = central + 4;
    }
    let local = local_offset.unwrap();
    data[local + 22..local + 26].copy_from_slice(&size.to_le_bytes());
    std::fs::write(path, data).unwrap();
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
