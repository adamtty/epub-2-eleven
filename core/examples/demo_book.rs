//! Writes a small demo EPUB, full of the furniture epub-2-eleven strips, for trying it out.
//!
//! The text is the opening of Pride and Prejudice (public domain). The copyright page, contents,
//! running heads, page numbers and notes are made up, the way a real ebook would have them.
//!
//!     cargo run -p epub-2-eleven-core --example demo_book -- demo.epub

use std::io::Write;

use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

const HEAD: &str = "PRIDE AND PREJUDICE";

const CHAPTER_ONE: &[&str] = &[
    "It is a truth universally acknowledged, that a single man in possession of a good fortune, must be in want of a wife.",
    "However little known the feelings or views of such a man may be on his first entering a neighbourhood, this truth is so well fixed in the minds of the surrounding families, that he is considered the rightful property of some one or other of their daughters.",
    "“My dear Mr. Bennet,” said his lady to him one day, “have you heard that Netherfield Park is let at last?”<a epub:type='noteref' href='notes.xhtml#n1'>1</a>",
    "Mr. Bennet replied that he had not.",
    "“But it is,” returned she; “for Mrs. Long has just been here, and she told me all about it.”",
    "Mr. Bennet made no answer.",
    "“Do you not want to know who has taken it?” cried his wife impatiently.",
    "“You want to tell me, and I have no objection to hearing it.”",
    "This was invitation enough.",
];

const CHAPTER_TWO: &[&str] = &[
    "Mr. Bennet was among the earliest of those who waited on Mr. Bingley. He had always intended to visit him, though to the last always assuring his wife that he should not go; and till the evening after the visit was paid she had no knowledge of it.",
    "It was then disclosed in the following manner. Observing his second daughter employed in trimming a hat, he suddenly addressed her with,",
    "“I hope Mr. Bingley will like it, Lizzy.”",
    "“We are not in a way to know what Mr. Bingley likes,” said her mother resentfully, “since we are not to visit.”",
];

fn page(body: &str, kind: &str, title: &str) -> String {
    let attr = if kind.is_empty() {
        String::new()
    } else {
        format!(r#" epub:type="{kind}""#)
    };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en">
<head><title>{title}</title></head>
<body{attr}>
{body}
</body>
</html>
"#
    )
}

fn book_page(body: &str, kind: &str) -> String {
    page(body, kind, "Pride and Prejudice")
}

fn chapter(heading: &str, paragraphs: &[&str], first_page: u32) -> String {
    let mut parts = vec![
        format!(r#"<p class="running-head">{HEAD}</p>"#),
        format!("<h1>{heading}</h1>"),
    ];
    for (index, text) in paragraphs.iter().enumerate() {
        if index == 0 {
            let mut chars = text.chars();
            let first = chars.next().unwrap_or_default();
            parts.push(format!(
                r#"<p><span class="dropcap">{first}</span>{}</p>"#,
                chars.as_str()
            ));
        } else {
            parts.push(format!("<p>{text}</p>"));
        }
        if index == paragraphs.len() / 2 {
            parts.push(format!(r#"<p class="pagenum">{first_page}</p>"#));
            parts.push(format!(r#"<p class="running-head">{HEAD}</p>"#));
        }
    }
    parts.push(format!(r#"<p class="pagenum">{}</p>"#, first_page + 1));
    book_page(&parts.join("\n"), "bodymatter chapter")
}

fn documents() -> Vec<(&'static str, String)> {
    vec![
        (
            "cover.xhtml",
            book_page("<h1>Pride and Prejudice</h1><p>Jane Austen</p>", "cover"),
        ),
        (
            "title.xhtml",
            book_page(
                "<h1>Pride and Prejudice</h1><p>Jane Austen</p><p>Demo Press</p>",
                "titlepage",
            ),
        ),
        (
            "copyright.xhtml",
            book_page(
                "<p>Demo edition. Text in the public domain.</p><p>All rights reserved in this made-up arrangement.</p><p>ISBN 000-0-00-000000-0</p>",
                "copyright-page",
            ),
        ),
        (
            "contents.xhtml",
            book_page(
                "<h1>Contents</h1><ol><li><a href='chapter-1.xhtml'>Chapter 1</a></li><li><a href='chapter-2.xhtml'>Chapter 2</a></li><li><a href='notes.xhtml'>Notes</a></li></ol>",
                "toc",
            ),
        ),
        (
            "dedication.xhtml",
            book_page("<h1>Dedication</h1><p>For every patient listener.</p>", ""),
        ),
        ("chapter-1.xhtml", chapter("Chapter 1", CHAPTER_ONE, 1)),
        ("chapter-2.xhtml", chapter("Chapter 2", CHAPTER_TWO, 3)),
        (
            "notes.xhtml",
            book_page(
                "<h1>Notes</h1><aside epub:type='endnote' id='n1'><p>1. Netherfield Park: the house nearest Longbourn, let to Mr. Bingley.</p></aside>",
                "backmatter endnotes",
            ),
        ),
        (
            "about.xhtml",
            book_page(
                "<h1>About the Author</h1><p>Jane Austen (1775–1817) wrote six novels.</p>",
                "",
            ),
        ),
    ]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "demo.epub".into());
    let documents = documents();
    let items: String = documents
        .iter()
        .enumerate()
        .map(|(i, (href, _))| {
            format!(r#"<item id="d{i}" href="{href}" media-type="application/xhtml+xml"/>"#)
        })
        .collect();
    let spine: String = (0..documents.len())
        .map(|i| format!(r#"<itemref idref="d{i}"/>"#))
        .collect();
    let toc: String = [
        ("chapter-1.xhtml", "Chapter 1"),
        ("chapter-2.xhtml", "Chapter 2"),
        ("notes.xhtml", "Notes"),
    ]
    .iter()
    .map(|(href, label)| format!(r#"<li><a href="{href}">{label}</a></li>"#))
    .collect();
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid" xml:lang="en">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="uid">urn:uuid:00000000-0000-4000-8000-000000000000</dc:identifier>
<dc:title>Pride and Prejudice</dc:title><dc:creator>Jane Austen</dc:creator>
<dc:language>en</dc:language><meta property="dcterms:modified">2020-01-01T00:00:00Z</meta>
</metadata>
<manifest>{items}<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml"
 properties="nav"/></manifest>
<spine>{spine}</spine>
</package>"#
    );
    let nav = page(
        &format!(r#"<nav epub:type="toc"><ol>{toc}</ol></nav>"#),
        "",
        "Contents",
    );

    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;
    zip.start_file("META-INF/container.xml", deflated)?;
    zip.write_all(br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    zip.start_file("OEBPS/content.opf", deflated)?;
    zip.write_all(opf.as_bytes())?;
    zip.start_file("OEBPS/nav.xhtml", deflated)?;
    zip.write_all(nav.as_bytes())?;
    for (href, body) in &documents {
        zip.start_file(format!("OEBPS/{href}"), deflated)?;
        zip.write_all(body.as_bytes())?;
    }
    zip.finish()?;
    println!("{path}");
    Ok(())
}
