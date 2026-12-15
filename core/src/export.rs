//! Write an EPUB 3 whose spine is the text the voice will read.
//!
//! The cover image and the original title metadata stay in the package. ElevenLabs uses those for
//! the book itself, and they aren't part of the spoken text.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime};

use crate::markup;
use crate::model::{Book, EpubError};
use crate::presets::{Overrides, Preset};
use crate::render::{cleaned_body, iter_blocks};
use crate::text::strip;
use crate::tree::{Tree, escape_attr, escape_text};

const XHTML: &str = "http://www.w3.org/1999/xhtml";
const OPF: &str = "http://www.idpf.org/2007/opf";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const OPS: &str = "http://www.idpf.org/2007/ops";
const CONTAINER: &str = "urn:oasis:names:tc:opendocument:xmlns:container";
const BLOCK_TAGS: [&str; 9] = ["h1", "h2", "h3", "h4", "h5", "h6", "p", "blockquote", "pre"];
const DECLARATION: &str = "<?xml version='1.0' encoding='utf-8'?>\n";

/// `<name>-elevenlabs.epub`, beside the original.
pub fn destination_for(book: &Book) -> PathBuf {
    let stem = if book.export_stem.is_empty() {
        book.source_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        book.export_stem.clone()
    };
    book.source_path
        .with_file_name(format!("{stem}-elevenlabs.epub"))
}

/// One chapter file of the export: its name in the zip, its heading, and its XHTML.
struct Written {
    filename: String,
    heading: String,
    payload: String,
}

pub fn export_epub(
    book: &Book,
    dest: &Path,
    preset: Preset,
    overrides: &Overrides,
) -> Result<PathBuf, EpubError> {
    let mut written = Vec::new();
    for (index, chapter) in book.chapters.iter().enumerate() {
        let Some((tree, body)) = cleaned_body(chapter, preset, overrides) else {
            continue;
        };
        let blocks: Vec<(String, String)> = iter_blocks(&tree, body)
            .into_iter()
            .map(|(name, text)| {
                let tag = if BLOCK_TAGS.contains(&name.as_str()) {
                    name
                } else {
                    "p".to_string()
                };
                (tag, text)
            })
            .collect();
        if blocks.is_empty() {
            continue;
        }
        let heading = if chapter.heading.is_empty() {
            format!("Chapter {}", written.len() + 1)
        } else {
            chapter.heading.clone()
        };
        written.push(Written {
            filename: format!("text/chapter-{:03}.xhtml", index + 1),
            payload: xhtml(&heading, &blocks, &book.language),
            heading,
        });
    }
    if written.is_empty() {
        return Err(EpubError::new(
            "Nothing left to read. Turn a chapter back on, then export again.",
        ));
    }
    let cover_name = cover_filename(book);
    if let Some(cover_name) = &cover_name {
        written.insert(
            0,
            Written {
                filename: "cover.xhtml".into(),
                heading: String::new(),
                payload: cover_xhtml(book, cover_name),
            },
        );
    }
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files.insert("META-INF/container.xml".into(), container().into_bytes());
    files.insert(
        "EPUB/content.opf".into(),
        opf(book, &written, cover_name.as_deref())?.into_bytes(),
    );
    files.insert(
        "EPUB/nav.xhtml".into(),
        nav(&written, &book.language).into_bytes(),
    );
    if let Some(cover_name) = &cover_name {
        files.insert(format!("EPUB/{cover_name}"), book.cover_bytes.clone());
    }
    for item in &written {
        files.insert(
            format!("EPUB/{}", item.filename),
            item.payload.clone().into_bytes(),
        );
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| EpubError::new(format!("Couldn't create {}: {e}", parent.display())))?;
    }
    write_zip(dest, &files)
        .map_err(|e| EpubError::new(format!("Couldn't write {}: {e}", dest.display())))?;
    Ok(dest.to_path_buf())
}

fn lang(language: &str) -> &str {
    if language.is_empty() { "en" } else { language }
}

fn xhtml(title: &str, blocks: &[(String, String)], language: &str) -> String {
    let mut out = format!(
        "{DECLARATION}<html xmlns=\"{XHTML}\" xml:lang=\"{}\"><head><title>{}</title></head><body>",
        escape_attr(lang(language)),
        escape_text(title)
    );
    for (name, text) in blocks {
        out.push_str(&format!("<{name}>{}</{name}>", escape_text(text)));
    }
    out.push_str("</body></html>");
    out
}

fn nav(chapters: &[Written], language: &str) -> String {
    let mut out = format!(
        "{DECLARATION}<html xmlns=\"{XHTML}\" xmlns:epub=\"{OPS}\" xml:lang=\"{}\"><head><title>Contents</title></head><body><nav epub:type=\"toc\"><ol>",
        escape_attr(lang(language))
    );
    for item in chapters.iter().filter(|item| !item.heading.is_empty()) {
        out.push_str(&format!(
            "<li><a href=\"{}\">{}</a></li>",
            escape_attr(&item.filename),
            escape_text(&item.heading)
        ));
    }
    out.push_str("</ol></nav></body></html>");
    out
}

fn cover_filename(book: &Book) -> Option<String> {
    if book.cover_bytes.is_empty() {
        return None;
    }
    let media = &book.cover_media;
    let data = &book.cover_bytes;
    let head: Vec<u8> = data.iter().take(300).map(u8::to_ascii_lowercase).collect();
    let suffix = if media.contains("png") || data.starts_with(b"\x89PNG") {
        ".png"
    } else if media.contains("jpeg") || data.starts_with(b"\xff\xd8") {
        ".jpg"
    } else if media.contains("gif") || data.starts_with(b"GIF") {
        ".gif"
    } else if media.contains("svg") || head.windows(4).any(|w| w == b"<svg") {
        ".svg"
    } else if media.contains("webp") {
        ".webp"
    } else {
        ".img"
    };
    Some(format!("cover{suffix}"))
}

fn cover_xhtml(book: &Book, image_name: &str) -> String {
    let title = if book.title.is_empty() {
        "Cover"
    } else {
        &book.title
    };
    format!(
        "{DECLARATION}<html xmlns=\"{XHTML}\" xmlns:epub=\"{OPS}\" xml:lang=\"{}\"><head><title>{}</title></head><body epub:type=\"cover\"><img src=\"{}\" alt=\"\"/></body></html>",
        escape_attr(lang(&book.language)),
        escape_text(title),
        escape_attr(image_name)
    )
}

fn opf(book: &Book, chapters: &[Written], cover_name: Option<&str>) -> Result<String, EpubError> {
    let uid = if book.unique_identifier.is_empty() {
        "uid"
    } else {
        &book.unique_identifier
    };
    let mut out = format!(
        "{DECLARATION}<package xmlns=\"{OPF}\" xmlns:dc=\"{DC}\" version=\"3.0\" unique-identifier=\"{}\" xml:lang=\"{}\">",
        escape_attr(uid),
        escape_attr(lang(&book.language))
    );
    out.push_str(&metadata(book, cover_name.is_some())?);
    out.push_str("<manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>");
    if let Some(cover_name) = cover_name {
        let media = if book.cover_media.is_empty() {
            "image/jpeg"
        } else {
            &book.cover_media
        };
        out.push_str(&format!(
            "<item id=\"cover-image\" href=\"{}\" media-type=\"{}\" properties=\"cover-image\"/>",
            escape_attr(cover_name),
            escape_attr(media)
        ));
    }
    let mut spine = String::from("<spine>");
    for (index, item) in chapters.iter().enumerate() {
        let id = if item.filename == "cover.xhtml" {
            "cover".to_string()
        } else {
            format!("c{}", index + 1)
        };
        out.push_str(&format!(
            "<item id=\"{id}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>",
            escape_attr(&item.filename)
        ));
        spine.push_str(&format!("<itemref idref=\"{id}\"/>"));
    }
    spine.push_str("</spine>");
    out.push_str("</manifest>");
    out.push_str(&spine);
    out.push_str("</package>");
    Ok(out)
}

/// The book's own metadata, with a title, a language and a modified date made sure of, and the
/// cover named.
fn metadata(book: &Book, has_cover: bool) -> Result<String, EpubError> {
    let title = if book.title.is_empty() {
        "Untitled"
    } else {
        &book.title
    };
    let mut tree = match markup::parse_xml(book.metadata_xml.as_bytes()) {
        Ok(tree) if !book.metadata_xml.is_empty() => tree,
        _ => {
            let mut tree = Tree::with_root("metadata");
            let root = tree.root;
            tree.node_mut(root).ns_decls = vec![
                (String::new(), OPF.to_string()),
                ("dc".into(), DC.to_string()),
            ];
            let uid = if book.unique_identifier.is_empty() {
                "uid"
            } else {
                &book.unique_identifier
            };
            let identifier = add(&mut tree, "dc:identifier", &new_uuid());
            tree.set(identifier, "id", uid);
            add(&mut tree, "dc:title", title);
            if !book.author.is_empty() {
                add(&mut tree, "dc:creator", &book.author);
            }
            add(&mut tree, "dc:language", lang(&book.language));
            tree
        }
    };
    let root = tree.root;
    let scope = tree.namespaces_in_scope(root);
    ensure_text(&mut tree, &scope, "title", title);
    ensure_text(&mut tree, &scope, "language", lang(&book.language));
    let stamp = tree
        .iter(root)
        .into_iter()
        .find(|&id| tree.tag(id) == "meta" && tree.attr(id, "property") == "dcterms:modified");
    let stamp = stamp.unwrap_or_else(|| {
        let id = add_named(&mut tree, &name_in(&scope, OPF, "meta"));
        tree.set(id, "property", "dcterms:modified");
        id
    });
    tree.clear_children(stamp);
    tree.node_mut(stamp).text = utc_now();
    if has_cover {
        let cover = tree
            .iter(root)
            .into_iter()
            .find(|&id| tree.tag(id) == "meta" && tree.attr(id, "name").to_lowercase() == "cover");
        let cover = cover.unwrap_or_else(|| {
            let id = add_named(&mut tree, &name_in(&scope, OPF, "meta"));
            tree.set(id, "name", "cover");
            id
        });
        tree.set(cover, "content", "cover-image");
    }
    Ok(tree.to_xml(root))
}

/// How to write a new element inside the metadata: its name as written, and a namespace declaration
/// it needs on itself when no prefix in scope is bound to its namespace.
struct NewName {
    raw: String,
    decl: Option<(String, String)>,
}

fn name_in(scope: &HashMap<String, String>, uri: &str, local: &str) -> NewName {
    let mut bound: Vec<&String> = scope
        .iter()
        .filter(|(_, bound_uri)| *bound_uri == uri)
        .map(|(prefix, _)| prefix)
        .collect();
    bound.sort();
    match bound.first() {
        Some(prefix) if prefix.is_empty() => NewName {
            raw: local.to_string(),
            decl: None,
        },
        Some(prefix) => NewName {
            raw: format!("{prefix}:{local}"),
            decl: None,
        },
        None => NewName {
            raw: local.to_string(),
            decl: Some((String::new(), uri.to_string())),
        },
    }
}

fn add(tree: &mut Tree, raw: &str, text: &str) -> usize {
    let id = tree.new_element(raw);
    tree.node_mut(id).text = text.to_string();
    let root = tree.root;
    tree.append(root, id);
    id
}

fn add_named(tree: &mut Tree, name: &NewName) -> usize {
    let id = tree.new_element(&name.raw);
    if let Some(decl) = &name.decl {
        tree.node_mut(id).ns_decls.push(decl.clone());
    }
    let root = tree.root;
    tree.append(root, id);
    id
}

/// Adds `<dc:name>value</dc:name>` unless the metadata already has a non-empty one.
fn ensure_text(tree: &mut Tree, scope: &HashMap<String, String>, name: &str, value: &str) {
    let present = tree
        .iter(tree.root)
        .into_iter()
        .any(|id| tree.tag(id) == name && !strip(&tree.itertext(id)).is_empty());
    if !present {
        let id = add_named(tree, &name_in(scope, DC, name));
        tree.node_mut(id).text = value.to_string();
    }
}

fn container() -> String {
    format!(
        "{DECLARATION}<container xmlns=\"{CONTAINER}\" version=\"1.0\"><rootfiles><rootfile full-path=\"EPUB/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>"
    )
}

fn new_uuid() -> String {
    let mut bytes = [0u8; 16];
    if getrandom(&mut bytes).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        bytes = nanos.to_le_bytes();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn getrandom(bytes: &mut [u8]) -> std::io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(bytes)
}

/// Now, as an EPUB `dcterms:modified` timestamp.
fn utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 as a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Writes beside the destination, then renames over it. The rename replaces whatever is at the
/// destination, a symlink included, rather than writing through it, and a half-written book is
/// never left behind.
fn write_zip(dest: &Path, files: &BTreeMap<String, Vec<u8>>) -> std::io::Result<()> {
    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::Builder::new()
        .prefix(".epub-2-eleven-")
        .suffix(".tmp")
        .tempfile_in(dir)?;
    {
        let mut zip = zip::ZipWriter::new(temp.as_file());
        let stored = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(
                DateTime::from_date_and_time(2020, 1, 1, 0, 0, 0).unwrap_or_default(),
            );
        zip.start_file("mimetype", stored)?;
        zip.write_all(b"application/epub+zip")?;
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, data) in files {
            zip.start_file(name.as_str(), deflated)?;
            zip.write_all(data)?;
        }
        zip.finish()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o644))?;
    }
    temp.persist(dest).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_calendar_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }
}
