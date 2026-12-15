// Shared by the fuzz targets: writing the input into an EPUB, and running everything on it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use epubclean::{PRESETS, chapter_preview, export_epub, open_book, spoken_document};
use zip::write::SimpleFileOptions;

pub const CONTAINER: &[u8] = br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
</rootfiles></container>"#;

/// One folder for the whole run; libFuzzer runs inputs one at a time.
static WORK: LazyLock<tempfile::TempDir> = LazyLock::new(|| tempfile::tempdir().unwrap());

pub fn source() -> PathBuf {
    WORK.path().join("fuzz.epub")
}

pub fn write_epub(members: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(source()).unwrap());
    zip.start_file("mimetype", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"application/epub+zip").unwrap();
    zip.start_file("META-INF/container.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(CONTAINER).unwrap();
    for (name, data) in members {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

/// Reads the book and does everything the app does with it. A clean error is fine; a panic,
/// a hang or runaway memory is what the fuzzer is looking for.
pub fn exercise(path: &Path) {
    let Ok(book) = open_book(path) else { return };
    for preset in PRESETS {
        spoken_document(&book, preset, &Default::default());
    }
    for chapter in &book.chapters {
        chapter_preview(chapter);
    }
    let _ = export_epub(
        &book,
        &WORK.path().join("out.epub"),
        PRESETS[1],
        &Default::default(),
    );
}
