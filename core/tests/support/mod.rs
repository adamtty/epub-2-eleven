//! Builds tiny EPUB files for the tests.
#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;
use zip::write::SimpleFileOptions;

const OPF: &str = "http://www.idpf.org/2007/opf";
const DC: &str = "http://purl.org/dc/elements/1.1/";

pub fn xhtml(body: &str, body_type: Option<&str>) -> String {
    let attr = body_type
        .map(|t| format!(" epub:type=\"{t}\""))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en">
<head><title>t</title></head>
<body{attr}>
{body}
</body>
</html>
"#
    )
}

#[derive(Default)]
pub struct Options {
    pub title: Option<String>,
    pub encrypted: bool,
    pub pre_paginated: bool,
    pub extra_files: Vec<(String, Vec<u8>)>,
    pub cover_image: Option<String>,
}

pub fn make_epub(path: &Path, documents: &[(&str, String)], options: Options) -> PathBuf {
    let title = options.title.as_deref().unwrap_or("Sample");
    let ids: Vec<String> = (0..documents.len()).map(|i| format!("doc{i}")).collect();
    let mut items: Vec<String> = documents
        .iter()
        .zip(&ids)
        .map(|((href, _), id)| {
            format!(r#"<item id="{id}" href="{href}" media-type="application/xhtml+xml"/>"#)
        })
        .collect();
    items.push(
        r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#
            .into(),
    );
    if let Some(cover) = &options.cover_image {
        items.push(format!(
            r#"<item id="cover-image" href="{cover}" media-type="image/png" properties="cover-image"/>"#
        ));
    }
    let refs: String = ids
        .iter()
        .map(|id| format!(r#"<itemref idref="{id}"/>"#))
        .collect();
    let layout = if options.pre_paginated {
        r#"<meta property="rendition:layout">pre-paginated</meta>"#
    } else {
        ""
    };
    let cover_meta = if options.cover_image.is_some() {
        r#"<meta name="cover" content="cover-image"/>"#
    } else {
        ""
    };
    let opf = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="{OPF}" unique-identifier="uid" version="3.0" xml:lang="en">
  <metadata xmlns:dc="{DC}">
    <dc:identifier id="uid">urn:uuid:test</dc:identifier>
    <dc:title>{title}</dc:title>
    <dc:creator>Ada Writer</dc:creator>
    <dc:language>en</dc:language>
    <dc:publisher>Test House</dc:publisher>
    <dc:description>A road.</dc:description>
    {cover_meta}
    {layout}
  </metadata>
  <manifest>
    {}
  </manifest>
  <spine>{refs}</spine>
</package>
"#,
        items.join("")
    );
    let heading = Regex::new(r"(?s)<h1[^>]*>(.*?)</h1>").unwrap();
    let tags = Regex::new(r"<[^>]+>").unwrap();
    let toc: String = documents
        .iter()
        .map(|(href, content)| {
            let label = heading
                .captures(content)
                .map(|c| tags.replace_all(&c[1], "").trim().to_string())
                .unwrap_or_else(|| href.to_string());
            format!(r#"<li><a href="{href}">{label}</a></li>"#)
        })
        .collect();
    let nav = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Contents</title></head>
<body>
  <nav epub:type="toc"><ol>{toc}</ol></nav>
</body>
</html>
"#
    );
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("mimetype".into(), b"application/epub+zip".to_vec()),
        (
            "META-INF/container.xml".into(),
            br#"<?xml version="1.0" encoding="utf-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"#
            .to_vec(),
        ),
    ];
    if options.encrypted {
        files.push(("META-INF/encryption.xml".into(), b"<encryption/>".to_vec()));
    }
    files.push(("OEBPS/content.opf".into(), opf.into_bytes()));
    files.push(("OEBPS/nav.xhtml".into(), nav.into_bytes()));
    for (href, content) in documents {
        files.push((format!("OEBPS/{href}"), content.clone().into_bytes()));
    }
    for (href, content) in &options.extra_files {
        files.push((format!("OEBPS/{href}"), content.clone()));
    }
    write_zip(path, &files);
    path.to_path_buf()
}

pub fn write_zip(path: &Path, files: &[(String, Vec<u8>)]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in files {
        zip.start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

/// Replaces one file inside an EPUB.
pub fn rewrite_member(path: &Path, name: &str, change: impl Fn(Vec<u8>) -> Vec<u8>) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut data).unwrap();
        let file_name = file.name().unwrap().to_string();
        let data = if file_name == name {
            change(data)
        } else {
            data
        };
        files.push((file_name, data));
    }
    write_zip(path, &files);
}

pub fn semantic_book(path: &Path) -> PathBuf {
    let chapter = r##"
<h1>The Road</h1>
<p class="header">RUNNING</p>
<p>She walked in.<a epub:type="noteref" href="#n1">1</a></p>
<aside epub:type="footnote" id="n1"><p>A note.</p></aside>
<figure>
  <img alt="A map of the road" src="map.jpg"/>
  <figcaption>The valley.</figcaption>
</figure>
<p class="pagenum">47</p>
"##;
    let documents = [
        (
            "text/cover.xhtml",
            xhtml(
                "<h1>Sample</h1><img alt='Cover' src='../images/cover.png'/>",
                Some("cover"),
            ),
        ),
        (
            "text/title.xhtml",
            xhtml("<h1>Sample</h1><p>Ada Writer</p>", Some("titlepage")),
        ),
        (
            "text/copyright.xhtml",
            xhtml("<p>All rights reserved.</p>", Some("copyright-page")),
        ),
        (
            "text/toc.xhtml",
            xhtml(
                "<h1>Contents</h1><nav><ol><li><a href='prologue.xhtml'>Prologue</a></li><li><a href='chapter.xhtml'>The Road</a></li><li><a href='after.xhtml'>Afterword</a></li><li><a href='preface.xhtml'>Preface</a></li><li><a href='intro.xhtml'>Introduction</a></li></ol></nav>",
                Some("toc"),
            ),
        ),
        (
            "text/dedication.xhtml",
            xhtml("<h1>Dedication</h1><p>For you.</p>", Some("dedication")),
        ),
        (
            "text/preface.xhtml",
            xhtml("<h1>Preface</h1><p>Read this first.</p>", None),
        ),
        (
            "text/intro.xhtml",
            xhtml(
                "<h1>Introduction</h1><p>Context matters.</p>",
                Some("introduction"),
            ),
        ),
        (
            "text/prologue.xhtml",
            xhtml("<h1>Prologue</h1><p>Before the road.</p>", Some("prologue")),
        ),
        ("text/chapter.xhtml", xhtml(chapter, Some("bodymatter"))),
        (
            "text/after.xhtml",
            xhtml("<h1>Afterword</h1><p>Later on.</p>", Some("afterword")),
        ),
    ];
    make_epub(
        path,
        &documents,
        Options {
            extra_files: vec![("images/cover.png".into(), b"png-cover-bytes".to_vec())],
            cover_image: Some("images/cover.png".into()),
            ..Default::default()
        },
    )
}

pub fn pdf_book(path: &Path) -> PathBuf {
    let chapter = |heading: &str, sentence: &str, page: &str| {
        xhtml(
            &format!("<p>BOOK TITLE</p><h1>{heading}</h1><p>{sentence}</p><p>{page}</p>"),
            None,
        )
    };
    let documents = [
        (
            "text/c1.xhtml",
            chapter("Chapter One", "Alpha text here.", "14"),
        ),
        (
            "text/c2.xhtml",
            chapter("Chapter Two", "Beta text here.", "15"),
        ),
        (
            "text/c3.xhtml",
            chapter("Chapter Three", "Gamma text here.", "16"),
        ),
    ];
    make_epub(
        path,
        &documents,
        Options {
            title: Some("Gazette".into()),
            ..Default::default()
        },
    )
}

pub fn hyphen_book(path: &Path) -> PathBuf {
    let body = "<h1>Words</h1><p><span class=\"dropcap\">T</span>he night.</p><p>Say hel\u{ad}lo now.</p><p>A hel-\nlo there.</p><p>Meet Jean-\nLuc today.</p>";
    make_epub(
        path,
        &[("text/words.xhtml", xhtml(body, None))],
        Options {
            title: Some("Words".into()),
            ..Default::default()
        },
    )
}
