//! Read a DRM-free EPUB into spine order without rewriting its prose.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::markup::{self, Malformed};
use crate::model::{Book, Chapter, EpubError, Limits};
use crate::text::{casefold, collapse, dirname, stem, zip_href};
use crate::tree::Tree;
use crate::xmlutil::{epub_types, first_heading};

const IMAGE_SUFFIXES: [&str; 7] = [".jpg", ".jpeg", ".png", ".gif", ".svg", ".webp", ".bmp"];
const DOC_SUFFIXES: [&str; 4] = [".xhtml", ".html", ".htm", ".xml"];
const DOC_TYPES: [&str; 4] = [
    "application/xhtml+xml",
    "text/html",
    "application/xml",
    "text/xml",
];

/// The book's zip, with every read capped in size.
struct Archive {
    zip: zip::ZipArchive<File>,
    budget: u64,
    limits: Limits,
}

impl Archive {
    /// The file's bytes, or None when the book has no file by that name.
    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, EpubError> {
        let max = self.limits.max_member;
        let mut file = match self.zip.by_name(name) {
            Ok(file) => file,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(_) => return Err(EpubError::new(format!("{name} in this EPUB is damaged."))),
        };
        if file.size() > max {
            return Err(EpubError::new(format!("{name} is too large to read.")));
        }
        let mut data = Vec::new();
        (&mut file)
            .take(max + 1)
            .read_to_end(&mut data)
            .map_err(|_| EpubError::new(format!("{name} in this EPUB is damaged.")))?;
        if data.len() as u64 > max {
            return Err(EpubError::new(format!("{name} is too large to read.")));
        }
        match self.budget.checked_sub(data.len() as u64) {
            Some(left) => self.budget = left,
            None => return Err(EpubError::new("This EPUB unpacks to more than it should.")),
        }
        Ok(Some(data))
    }
}

/// A manifest entry.
#[derive(Clone, Debug)]
struct Item {
    href: String,
    media: String,
    properties: String,
}

/// The manifest in document order; a repeated id keeps its first position and its last value.
#[derive(Default)]
struct Manifest {
    order: Vec<String>,
    items: HashMap<String, Item>,
}

impl Manifest {
    fn insert(&mut self, id: String, item: Item) {
        if !self.items.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.items.insert(id, item);
    }

    fn get(&self, id: &str) -> Option<&Item> {
        self.items.get(id)
    }

    fn values(&self) -> impl Iterator<Item = &Item> {
        self.order.iter().map(|id| &self.items[id])
    }
}

/// Strict XML, size-checked.
pub fn parse_xml(data: &[u8], limits: &Limits) -> Result<Tree, Malformed> {
    let tree = markup::parse_xml(data)?;
    if tree.count(tree.root, limits.max_document_nodes) > limits.max_document_nodes {
        return Err(Malformed);
    }
    Ok(tree)
}

/// A chapter or navigation document, size-checked.
pub fn parse_markup(data: &[u8], limits: &Limits) -> Result<Tree, EpubError> {
    let tree = markup::parse_markup(data);
    if tree.count(tree.root, limits.max_document_nodes) > limits.max_document_nodes {
        return Err(EpubError::new(
            "A document in this EPUB contains too much markup to process safely.",
        ));
    }
    Ok(tree)
}

pub fn parse_epub(path: &Path) -> Result<Book, EpubError> {
    parse_epub_with(path, &Limits::default())
}

pub fn parse_epub_with(path: &Path, limits: &Limits) -> Result<Book, EpubError> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !path.is_file() {
        return Err(EpubError::new(format!("No file at {}.", path.display())));
    }
    let is_epub = path
        .extension()
        .is_some_and(|ext| ext.to_string_lossy().to_lowercase() == "epub");
    if !is_epub {
        return Err(EpubError::new("Choose an .epub file."));
    }
    let file = File::open(&path).map_err(|_| EpubError::new("This file is not a valid EPUB."))?;
    let zip =
        zip::ZipArchive::new(file).map_err(|_| EpubError::new("This file is not a valid EPUB."))?;
    let encrypted = zip
        .file_names()
        .any(|name| name.is_ok_and(|name| name.to_lowercase() == "meta-inf/encryption.xml"));
    let mut archive = Archive {
        zip,
        budget: limits.max_total,
        limits: *limits,
    };
    if encrypted {
        return Err(EpubError::drm(
            "This EPUB is locked with DRM. epub-2-eleven only works on unlocked files.",
        ));
    }
    let rootfile = rootfile(&mut archive)?;
    let opf_dir = dirname(&rootfile);
    let opf = match archive.read(&rootfile)? {
        None => return Err(EpubError::new("The book's package document is missing.")),
        Some(data) => parse_xml(&data, limits)
            .map_err(|_| EpubError::new("The book's package document could not be read."))?,
    };
    if is_fixed_layout(&opf) {
        return Err(EpubError::fixed_layout(
            "This EPUB is fixed-layout (pre-paginated). \
             The page furniture is the page itself, so there is nothing safe to strip.",
        ));
    }
    let file_stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (title, author, language) = metadata(&opf, &file_stem);
    let manifest = read_manifest(&opf, &opf_dir);
    let spine = read_spine(&opf);
    let guide = read_guide(&opf, &opf_dir);
    let (cover_media, cover_bytes) = cover_image(&mut archive, &opf, &manifest, &guide, &spine)?;
    let (nav_labels, landmarks) = navigation(&mut archive, &manifest, &opf_dir)?;
    let mut chapters = Vec::new();
    let mut book_nodes = 0;
    for (index, idref) in spine.iter().enumerate() {
        let Some(item) = manifest.get(idref) else {
            return Err(EpubError::new(format!(
                "Spine item {idref} is missing from the manifest."
            )));
        };
        if let Some(chapter) = load_chapter(&mut archive, index, item, &nav_labels)? {
            book_nodes += chapter.tree.count(chapter.tree.root, usize::MAX);
            if book_nodes > limits.max_book_nodes {
                return Err(EpubError::new(
                    "This EPUB contains too much markup to process safely.",
                ));
            }
            chapters.push(chapter);
        }
    }
    if chapters.is_empty() {
        return Err(EpubError::new(
            "This EPUB has no chapter documents to read.",
        ));
    }
    let unique_identifier = opf
        .get(opf.root, "unique-identifier")
        .filter(|id| !id.is_empty())
        .unwrap_or("uid")
        .to_string();
    Ok(Book {
        title,
        author,
        language,
        chapters,
        guide,
        landmarks,
        nav_labels,
        export_stem: file_stem,
        unique_identifier,
        metadata_xml: metadata_xml(&opf),
        cover_media,
        cover_bytes,
        source_path: path,
    })
}

fn rootfile(archive: &mut Archive) -> Result<String, EpubError> {
    let Some(data) = archive.read("META-INF/container.xml")? else {
        return Err(EpubError::new(
            "This file is not an EPUB (missing META-INF/container.xml).",
        ));
    };
    let root = parse_xml(&data, &archive.limits)
        .map_err(|_| EpubError::new("This EPUB's container.xml could not be read."))?;
    for id in root.iter(root.root) {
        if root.tag(id) == "rootfile"
            && let Some(full) = root.get(id, "full-path").filter(|full| !full.is_empty())
        {
            return Ok(full.to_string());
        }
    }
    Err(EpubError::new("This EPUB has no package document."))
}

fn is_fixed_layout(opf: &Tree) -> bool {
    opf.iter(opf.root).into_iter().any(|id| {
        if opf.tag(id) != "meta" {
            return false;
        }
        let prop = opf
            .get(id, "property")
            .filter(|p| !p.is_empty())
            .or_else(|| opf.get(id, "name"))
            .unwrap_or("");
        let text = &opf.node(id).text;
        let content = if text.is_empty() {
            opf.attr(id, "content")
        } else {
            text
        };
        crate::text::strip(prop).to_lowercase() == "rendition:layout"
            && crate::text::strip(content).to_lowercase() == "pre-paginated"
    })
}

fn element_text(tree: &Tree, id: usize) -> String {
    collapse(&tree.itertext(id))
}

fn metadata(opf: &Tree, file_stem: &str) -> (String, String, String) {
    let texts = |name: &str| -> Vec<String> {
        opf.iter(opf.root)
            .into_iter()
            .filter(|&id| opf.tag(id) == name)
            .map(|id| element_text(opf, id))
            .collect()
    };
    let title = texts("title")
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_else(|| file_stem.to_string());
    let author = texts("creator")
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let language = texts("language")
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_else(|| "en".to_string());
    (title, author, language)
}

fn metadata_xml(opf: &Tree) -> String {
    opf.children(opf.root)
        .into_iter()
        .find(|&id| opf.tag(id) == "metadata")
        .map(|id| opf.to_xml(id))
        .unwrap_or_default()
}

/// The jacket image ElevenLabs shows, not the words on the title page.
fn cover_image(
    archive: &mut Archive,
    opf: &Tree,
    manifest: &Manifest,
    guide: &HashMap<String, String>,
    spine: &[String],
) -> Result<(String, Vec<u8>), EpubError> {
    for item in manifest.values() {
        if crate::text::words(&item.properties).any(|p| p == "cover-image")
            && let Some(found) = image_bytes(archive, &item.href, &item.media)?
        {
            return Ok(found);
        }
    }
    for id in opf.iter(opf.root) {
        if opf.tag(id) == "meta"
            && opf.attr(id, "name").to_lowercase() == "cover"
            && let Some(item) = manifest.get(opf.attr(id, "content"))
            && let Some(found) = image_bytes(archive, &item.href, &item.media)?
        {
            return Ok(found);
        }
    }
    for idref in spine {
        let Some(item) = manifest.get(idref) else {
            continue;
        };
        let href = &item.href;
        if guide.get(href).map(String::as_str) == Some("cover")
            || casefold(stem(href)).contains("cover")
        {
            if is_image(&item.media, href)
                && let Some(found) = image_bytes(archive, href, &item.media)?
            {
                return Ok(found);
            }
            if let Some(found) = image_inside_document(archive, href, manifest)? {
                return Ok(found);
            }
        }
    }
    Ok((String::new(), Vec::new()))
}

fn image_inside_document(
    archive: &mut Archive,
    href: &str,
    manifest: &Manifest,
) -> Result<Option<(String, Vec<u8>)>, EpubError> {
    let Some(data) = archive.read(href)? else {
        return Ok(None);
    };
    let tree = parse_markup(&data, &archive.limits)?;
    let base = dirname(href);
    for id in tree.iter(tree.root) {
        let src = tree.attr(id, "src");
        if tree.tag(id) != "img" || src.is_empty() {
            continue;
        }
        let path = zip_href(&base, src);
        let media = manifest
            .values()
            .find(|item| item.href == path)
            .map(|item| item.media.clone())
            .unwrap_or_default();
        if let Some(found) = image_bytes(archive, &path, &media)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn image_bytes(
    archive: &mut Archive,
    href: &str,
    media: &str,
) -> Result<Option<(String, Vec<u8>)>, EpubError> {
    match archive.read(href)? {
        Some(data) if !data.is_empty() => Ok(Some((image_type(media, href), data))),
        _ => Ok(None),
    }
}

fn image_type(media: &str, href: &str) -> String {
    if media.starts_with("image/") {
        return media.to_string();
    }
    let suffix = href.rsplit('.').next().unwrap_or("").to_lowercase();
    match suffix.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
    .to_string()
}

fn parent_tag(tree: &Tree, id: usize) -> &str {
    tree.parent(id).map_or("", |parent| tree.tag(parent))
}

fn read_manifest(opf: &Tree, opf_dir: &str) -> Manifest {
    let mut manifest = Manifest::default();
    for id in opf.iter(opf.root) {
        if opf.tag(id) != "item" || parent_tag(opf, id) != "manifest" {
            continue;
        }
        let (item_id, href) = (opf.attr(id, "id"), opf.attr(id, "href"));
        if item_id.is_empty() || href.is_empty() {
            continue;
        }
        manifest.insert(
            item_id.to_string(),
            Item {
                href: zip_href(opf_dir, href),
                media: opf.attr(id, "media-type").to_lowercase(),
                properties: opf.attr(id, "properties").to_string(),
            },
        );
    }
    manifest
}

fn read_spine(opf: &Tree) -> Vec<String> {
    opf.iter(opf.root)
        .into_iter()
        .filter(|&id| opf.tag(id) == "itemref" && parent_tag(opf, id) == "spine")
        .map(|id| opf.attr(id, "idref").to_string())
        .filter(|idref| !idref.is_empty())
        .collect()
}

fn read_guide(opf: &Tree, opf_dir: &str) -> HashMap<String, String> {
    let mut guide = HashMap::new();
    for id in opf.iter(opf.root) {
        if opf.tag(id) != "reference" || parent_tag(opf, id) != "guide" {
            continue;
        }
        let href = opf.attr(id, "href");
        let kind = crate::text::strip(opf.attr(id, "type")).to_lowercase();
        if !href.is_empty() && !kind.is_empty() {
            guide.insert(zip_href(opf_dir, href), kind);
        }
    }
    guide
}

type Navigation = (HashMap<String, String>, HashMap<String, String>);

fn navigation(
    archive: &mut Archive,
    manifest: &Manifest,
    opf_dir: &str,
) -> Result<Navigation, EpubError> {
    let mut labels = HashMap::new();
    let mut landmarks = HashMap::new();
    for item in manifest.values() {
        let href = &item.href;
        let is_ncx =
            href.to_lowercase().ends_with(".ncx") || item.media == "application/x-dtbncx+xml";
        let is_nav = crate::text::words(&item.properties).any(|p| p == "nav");
        if !is_nav && !is_ncx {
            continue;
        }
        let Some(data) = archive.read(href)? else {
            continue;
        };
        let tree = parse_markup(&data, &archive.limits)?;
        if is_ncx {
            read_ncx(&tree, opf_dir, href, &mut labels);
        } else {
            read_nav(&tree, opf_dir, href, &mut labels, &mut landmarks);
        }
    }
    Ok((labels, landmarks))
}

fn read_nav(
    tree: &Tree,
    opf_dir: &str,
    nav_href: &str,
    labels: &mut HashMap<String, String>,
    landmarks: &mut HashMap<String, String>,
) {
    let mut navs: Vec<usize> = tree
        .iter(tree.root)
        .into_iter()
        .filter(|&id| tree.tag(id) == "nav")
        .collect();
    if navs.is_empty() {
        navs.push(tree.root);
    }
    let nav_dir = dirname(nav_href);
    let base = if nav_dir.is_empty() {
        opf_dir
    } else {
        &nav_dir
    };
    for nav in navs {
        let types = epub_types(tree, nav);
        let is_landmarks = types.iter().any(|t| t == "landmarks");
        let is_toc = types.is_empty() || types.iter().any(|t| t == "toc");
        for anchor in tree.iter(nav) {
            let href = tree.attr(anchor, "href");
            if tree.tag(anchor) != "a" || href.is_empty() {
                continue;
            }
            let target = zip_href(base, href);
            let text = collapse(&tree.visible_text(anchor));
            if is_toc && !text.is_empty() && !labels.contains_key(&target) {
                labels.insert(target.clone(), text);
            }
            if is_landmarks && let Some(role) = epub_types(tree, anchor).into_iter().next() {
                landmarks.insert(target, role);
            }
        }
    }
}

fn read_ncx(tree: &Tree, opf_dir: &str, ncx_href: &str, labels: &mut HashMap<String, String>) {
    let ncx_dir = dirname(ncx_href);
    let base = if ncx_dir.is_empty() {
        opf_dir
    } else {
        &ncx_dir
    };
    for point in tree.iter(tree.root) {
        if tree.tag(point) != "navpoint" {
            continue;
        }
        let mut label = String::new();
        let mut src = "";
        // like the Python version, this looks through nested navPoints too: the first label and the
        // last content src anywhere under the point
        for child in tree.iter(point) {
            if tree.tag(child) == "text" && label.is_empty() {
                label = collapse(&tree.visible_text(child));
            }
            if tree.tag(child) == "content" && !tree.attr(child, "src").is_empty() {
                src = tree.attr(child, "src");
            }
        }
        if !label.is_empty() && !src.is_empty() {
            labels.entry(zip_href(base, src)).or_insert(label);
        }
    }
}

fn load_chapter(
    archive: &mut Archive,
    index: usize,
    item: &Item,
    nav_labels: &HashMap<String, String>,
) -> Result<Option<Chapter>, EpubError> {
    let href = &item.href;
    if is_image(&item.media, href) {
        let tree = parse_markup(
            b"<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><img alt=\"Cover\"/></body></html>",
            &archive.limits,
        )?;
        return Ok(Some(Chapter {
            id: format!("c{index}"),
            href: href.clone(),
            heading: nav_labels
                .get(href)
                .cloned()
                .unwrap_or_else(|| "Cover".to_string()),
            role: "cover".into(),
            reason: "The spine item is an image.".into(),
            tree,
            spine_kind: "image".into(),
            marks: Vec::new(),
            original_chars: 0,
        }));
    }
    if !is_document(&item.media, href) {
        return Ok(None);
    }
    let Some(data) = archive.read(href)? else {
        return Err(EpubError::new(format!("The book is missing {href}.")));
    };
    let tree = parse_markup(&data, &archive.limits)?;
    let mut heading = first_heading(&tree);
    if heading.is_empty() {
        heading = nav_labels.get(href).cloned().unwrap_or_default();
    }
    if heading.is_empty() {
        heading = stem(href).to_string();
    }
    if heading.is_empty() {
        heading = "Untitled".into();
    }
    Ok(Some(Chapter {
        id: format!("c{index}"),
        href: href.clone(),
        heading,
        role: "body".into(),
        reason: String::new(),
        tree,
        spine_kind: "xhtml".into(),
        marks: Vec::new(),
        original_chars: 0,
    }))
}

fn is_image(media: &str, href: &str) -> bool {
    let lower = href.to_lowercase();
    media.starts_with("image/") || IMAGE_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

fn is_document(media: &str, href: &str) -> bool {
    let lower = href.to_lowercase();
    DOC_TYPES.contains(&media) || DOC_SUFFIXES.iter().any(|s| lower.ends_with(s))
}
