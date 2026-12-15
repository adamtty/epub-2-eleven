//! Text helpers that behave like the Python string functions the cleaning rules were written with.

/// Python's `str.isspace()`: Unicode whitespace, plus the four ASCII separators \x1c to \x1f.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Runs of whitespace become one space, with none at either end.
pub fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split(is_space).filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// Python's `len()`: characters, not bytes.
pub fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// The first `n` characters.
pub fn take_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Python's `str.split()` with no arguments.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|word| !word.is_empty())
}

/// Python's `str.casefold()`.
pub fn casefold(text: &str) -> String {
    caseless::default_case_fold_str(text)
}

const INVISIBLE: [char; 5] = ['\u{ad}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{feff}'];

/// Soft hyphens, zero-width spaces and joiners, and byte-order marks taken out.
pub fn strip_invisible_chars(text: &str) -> String {
    text.chars().filter(|c| !INVISIBLE.contains(c)).collect()
}

/// Characters XML can't hold, which the HTML parser lets through.
pub fn is_control(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
}

/// `urllib.parse.unquote`: %XX escapes decoded as UTF-8, with bad bytes replaced.
pub fn unquote(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(high * 16 + low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|d| d as u8)
}

/// `posixpath.normpath`.
pub fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let initial = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else if path.starts_with('/') {
        1
    } else {
        0
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part != ".." || (initial == 0 && parts.is_empty()) || parts.last() == Some(&"..") {
            parts.push(part);
        } else if !parts.is_empty() {
            parts.pop();
        }
    }
    let joined = format!("{}{}", "/".repeat(initial), parts.join("/"));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// `posixpath.dirname`.
pub fn dirname(path: &str) -> String {
    let head = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "",
    };
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// A link inside the book as the path of a file in its zip.
pub fn zip_href(base: &str, href: &str) -> String {
    let before_fragment = href.split_once('#').map_or(href, |(path, _)| path);
    let unquoted = unquote(before_fragment);
    let path = strip(&unquoted);
    if path.is_empty() {
        return String::new();
    }
    let joined = if path.starts_with('/') || base.is_empty() {
        path.to_string()
    } else if base.ends_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    };
    normpath(&joined).trim_start_matches('/').to_string()
}

/// `Path(name).stem`: the last part of the path without its final suffix.
pub fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[..i],
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_matches_python() {
        assert_eq!(collapse("  a \n\t b\u{a0}c  "), "a b c");
        assert_eq!(collapse("\u{1f}x\u{1c}"), "x");
        assert_eq!(collapse(""), "");
    }

    #[test]
    fn paths_match_posixpath() {
        assert_eq!(zip_href("OEBPS", "text/c.xhtml#x"), "OEBPS/text/c.xhtml");
        assert_eq!(
            zip_href("OEBPS/text", "../images/a%20b.png"),
            "OEBPS/images/a b.png"
        );
        assert_eq!(zip_href("", "/abs/x.html"), "abs/x.html");
        assert_eq!(zip_href("a", "#only"), "");
        assert_eq!(zip_href("", "../../x"), "../../x");
        assert_eq!(normpath("//x/./y/../z"), "//x/z");
        assert_eq!(dirname("OEBPS/content.opf"), "OEBPS");
        assert_eq!(dirname("content.opf"), "");
        assert_eq!(dirname("/x"), "/");
        assert_eq!(unquote("%E2%80%99s%zz%"), "\u{2019}s%zz%");
    }

    #[test]
    fn stems_match_pathlib() {
        assert_eq!(stem("text/chapter01.xhtml"), "chapter01");
        assert_eq!(stem("a/.hidden"), ".hidden");
        assert_eq!(stem("x.tar.gz"), "x.tar");
        assert_eq!(stem("noext"), "noext");
    }

    #[test]
    fn casefold_matches_python() {
        assert_eq!(casefold("Straße"), "strasse");
        assert_eq!(casefold("ABC"), "abc");
    }
}
