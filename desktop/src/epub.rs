//! Offline EPUB parsing into plain-text chapters, with archive and expansion limits.

use std::{
    collections::HashMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

use percent_encoding::percent_decode_str;
use scraper::{Html, Node};
use unicode_normalization::UnicodeNormalization;
use zip::ZipArchive;

const MAX_FILE_BYTES: u64 = 50 << 20;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_EXPANDED_BYTES: u64 = 100 << 20;
const MAX_ENTRY_BYTES: u64 = 16 << 20;
const MAX_XML_NODES: u32 = 500_000;
// Bounds how much text the UI lays out at once.
const PAGE_BYTES: usize = 120_000;
const BLOCK_BYTES: usize = 20_000;

pub struct Block {
    pub heading: bool,
    pub text: String,
}

pub struct Chapter {
    pub title: String,
    /// Always holds at least one page; ordinary chapters have exactly one.
    pub pages: Vec<Vec<Block>>,
}

pub struct Book {
    pub title: String,
    pub author: String,
    pub chapters: Vec<Arc<Chapter>>,
}

impl Chapter {
    pub fn new(title: String, blocks: Vec<Block>) -> Self {
        let mut pages = Vec::new();
        let mut page = Vec::new();
        let mut length = 0;
        for block in blocks {
            let heading = block.heading;
            for text in split_long(block.text) {
                let size = text.len() + 64;
                if !page.is_empty() && length + size > PAGE_BYTES {
                    pages.push(std::mem::take(&mut page));
                    length = 0;
                }
                length += size;
                page.push(Block { heading, text });
            }
        }
        if !page.is_empty() || pages.is_empty() {
            pages.push(page);
        }
        Self { title, pages }
    }

    pub fn from_plain_text(title: &str, text: &str) -> Self {
        let blocks = text
            .replace("\r\n", "\n")
            .split("\n\n")
            .map(normalize_inline)
            .filter(|text| !text.is_empty())
            .map(|text| Block {
                heading: false,
                text,
            })
            .collect();
        Self::new(normalize_inline(title), blocks)
    }
}

pub fn open_file(path: &Path) -> Result<Book, String> {
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("epub"))
    {
        return Err("Chỉ hỗ trợ tệp EPUB.".into());
    }
    let file = File::open(path).map_err(|error| format!("Không thể mở tệp: {error}"))?;
    let mut content = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut content)
        .map_err(|error| format!("Không thể đọc tệp: {error}"))?;
    if content.is_empty() || content.len() as u64 > MAX_FILE_BYTES {
        return Err("Tệp phải có nội dung và không vượt quá 50 MB.".into());
    }
    parse(content)
}

pub fn parse(content: Vec<u8>) -> Result<Book, String> {
    let mut archive = Archive::new(content)?;

    let container = decode(&archive.read("META-INF/container.xml")?);
    let container = parse_xml(&container)?;
    let package_path = container
        .descendants()
        .find(|node| node.tag_name().name() == "rootfile")
        .and_then(|node| node.attribute("full-path"))
        .filter(|path| !path.is_empty())
        .ok_or("EPUB thiếu đường dẫn package.")?;

    let package = decode(&archive.read(package_path)?);
    let package = parse_xml(&package)?;
    let section = |name: &str| {
        package
            .root_element()
            .children()
            .find(|node| node.tag_name().name() == name)
    };
    let manifest: HashMap<&str, (&str, &str)> = section("manifest")
        .ok_or("EPUB thiếu manifest.")?
        .children()
        .filter(|node| node.tag_name().name() == "item")
        .filter_map(|item| {
            Some((
                item.attribute("id")?,
                (
                    item.attribute("href")?,
                    item.attribute("media-type").unwrap_or_default(),
                ),
            ))
        })
        .collect();

    let mut chapters = Vec::new();
    let spine = section("spine").ok_or("EPUB thiếu spine.")?;
    for reference in spine
        .children()
        .filter(|node| node.tag_name().name() == "itemref")
    {
        let Some((href, media_type)) = reference
            .attribute("idref")
            .and_then(|id| manifest.get(id).copied())
        else {
            continue;
        };
        if !media_type.contains("html") {
            continue;
        }
        let name =
            resolve_path(package_path, href).ok_or("EPUB chứa đường dẫn tệp không hợp lệ.")?;
        let source = decode(&archive.read(&name)?);
        // Image-only pages such as covers have nothing to show in a text reader.
        if let Some(chapter) = html_chapter(&source, chapters.len() + 1) {
            chapters.push(Arc::new(chapter));
        }
    }
    if chapters.is_empty() {
        return Err("EPUB không có chương văn bản có thể đọc.".into());
    }

    let metadata = |name: &str, fallback: &str| {
        section("metadata")
            .and_then(|node| {
                node.descendants()
                    .filter(|child| child.tag_name().name() == name)
                    .map(|child| normalize_inline(child.text().unwrap_or_default()))
                    .find(|value| !value.is_empty())
            })
            .unwrap_or_else(|| fallback.to_owned())
    };
    Ok(Book {
        title: metadata("title", "Không có tiêu đề"),
        author: metadata("creator", "Không rõ tác giả"),
        chapters,
    })
}

struct Archive {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    remaining: u64,
}

impl Archive {
    fn new(content: Vec<u8>) -> Result<Self, String> {
        let mut zip = ZipArchive::new(Cursor::new(content))
            .map_err(|_| "Không thể đọc cấu trúc EPUB.".to_owned())?;
        if zip.len() > MAX_ARCHIVE_ENTRIES {
            return Err("EPUB có quá nhiều tệp nội bộ.".into());
        }
        let mut declared = 0u64;
        for index in 0..zip.len() {
            let size = zip
                .by_index_raw(index)
                .map_err(|_| "Không thể đọc cấu trúc EPUB.".to_owned())?
                .size();
            declared = declared.saturating_add(size);
        }
        if declared > MAX_EXPANDED_BYTES {
            return Err("EPUB vượt quá giới hạn nội dung có thể giải nén.".into());
        }
        Ok(Self {
            zip,
            remaining: MAX_EXPANDED_BYTES,
        })
    }

    /// Declared sizes can lie, so the bytes actually inflated are counted as well.
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let limit = self.remaining.min(MAX_ENTRY_BYTES);
        let entry = self
            .zip
            .by_name(name)
            .map_err(|_| format!("EPUB thiếu hoặc không đọc được tệp {name}."))?;
        let mut bytes = Vec::new();
        entry
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| format!("Tệp {name} trong EPUB bị hỏng."))?;
        if bytes.len() as u64 > limit {
            return Err("EPUB vượt quá giới hạn nội dung có thể giải nén.".into());
        }
        self.remaining -= bytes.len() as u64;
        Ok(bytes)
    }
}

fn parse_xml(source: &str) -> Result<roxmltree::Document<'_>, String> {
    let options = roxmltree::ParsingOptions {
        nodes_limit: MAX_XML_NODES,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(source, options)
        .map_err(|_| "EPUB chứa tệp XML không hợp lệ.".to_owned())
}

/// EPUB text is UTF-8 or UTF-16 (the latter identified by its byte order mark).
fn decode(bytes: &[u8]) -> String {
    let utf16 = |convert: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| convert([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    if bytes.starts_with(&[0xFF, 0xFE]) {
        utf16(u16::from_le_bytes)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        utf16(u16::from_be_bytes)
    } else {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn resolve_path(package_path: &str, href: &str) -> Option<String> {
    let href = href.split('#').next().unwrap_or_default();
    let href = percent_decode_str(href).decode_utf8().ok()?;
    let directory = package_path.rsplit_once('/').map_or("", |(path, _)| path);
    let mut parts = Vec::new();
    for part in directory.split('/').chain(href.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn html_chapter(source: &str, number: usize) -> Option<Chapter> {
    let document = Html::parse_document(&close_raw_text_tags(source));
    let mut blocks = Vec::new();
    let mut text = String::new();
    let mut in_heading = false;
    // An explicit stack keeps deeply nested documents from overflowing the thread stack.
    let mut stack = vec![(document.tree.root(), false)];
    while let Some((node, closing)) = stack.pop() {
        match node.value() {
            Node::Text(value) => {
                let value: &str = &value.text;
                text.push_str(value);
            }
            Node::Element(element) => {
                let name = element.name();
                if matches!(name, "head" | "script" | "style" | "template" | "svg") {
                    continue;
                }
                let heading = matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
                if name == "br" && in_heading {
                    text.push(' ');
                } else if heading || is_block(name) {
                    flush(&mut text, &mut blocks, in_heading);
                }
                if heading {
                    in_heading = !closing;
                }
                if !closing {
                    stack.push((node, true));
                }
            }
            _ => {}
        }
        if !closing {
            let mut child = node.last_child();
            while let Some(current) = child {
                stack.push((current, false));
                child = current.prev_sibling();
            }
        }
    }
    flush(&mut text, &mut blocks, in_heading);

    if blocks.is_empty() {
        return None;
    }
    let title = match blocks.iter().position(|block| block.heading) {
        // A leading heading is shown as the chapter title, so do not repeat it in the body.
        Some(0) => blocks.remove(0).text,
        Some(index) => blocks[index].text.clone(),
        None => format!("Chương {number}"),
    };
    Some(Chapter::new(title, blocks))
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "br"
            | "caption"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "figcaption"
            | "figure"
            | "footer"
            | "header"
            | "hr"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "td"
            | "th"
            | "tr"
            | "ul"
    )
}

fn flush(text: &mut String, blocks: &mut Vec<Block>, heading: bool) {
    let value = normalize_inline(text);
    text.clear();
    if !value.is_empty() {
        blocks.push(Block {
            heading,
            text: value,
        });
    }
}

/// XHTML allows `<title/>` and `<script/>`, but an HTML parser reads those as unclosed
/// raw-text elements and swallows the whole chapter.
fn close_raw_text_tags(source: &str) -> String {
    const RAW: [&str; 5] = ["title", "script", "style", "textarea", "iframe"];
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find('<') {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        let name = tag[1..]
            .split(|character: char| character.is_whitespace() || character == '/')
            .next()
            .unwrap_or_default();
        if tag.ends_with('/') && RAW.iter().any(|raw| raw.eq_ignore_ascii_case(name)) {
            output.push_str(tag.trim_end_matches('/'));
            output.push_str("></");
            output.push_str(name);
            output.push('>');
        } else {
            output.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    output.push_str(rest);
    output
}

fn split_long(text: String) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text.as_str();
    while rest.len() > BLOCK_BYTES {
        let mut cut = BLOCK_BYTES;
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        cut = rest[..cut]
            .rfind(' ')
            .filter(|&index| index > 0)
            .unwrap_or(cut);
        parts.push(rest[..cut].to_owned());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        parts.push(rest.to_owned());
    }
    parts
}

/// NFC keeps Vietnamese letters as single glyphs even when the source is decomposed.
pub fn normalize_inline(value: &str) -> String {
    let value: String = value.nfc().collect();
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    const CONTAINER: &str = r#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/book.opf"/></rootfiles></container>"#;
    const PACKAGE: &str = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/">
<metadata><dc:title>Truyện  thử</dc:title><dc:creator>Nguyễn Ánh</dc:creator></metadata>
<manifest><item id="a" href="text/a.xhtml" media-type="application/xhtml+xml"/>
<item id="b" href="text/b%20hai.xhtml#top" media-type="application/xhtml+xml"/>
<item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/></manifest>
<spine><itemref idref="cover"/><itemref idref="b"/><itemref idref="a"/></spine></package>"#;

    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn texts(chapter: &Chapter) -> Vec<&str> {
        chapter
            .pages
            .iter()
            .flatten()
            .map(|block| block.text.as_str())
            .collect()
    }

    #[test]
    fn reads_chapters_in_spine_order() {
        let book = parse(archive(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/book.opf", PACKAGE),
            (
                "OEBPS/cover.xhtml",
                "<html><head><title>Bìa</title></head><body><img src='x.jpg'/></body></html>",
            ),
            (
                "OEBPS/text/a.xhtml",
                "<html><body><p>Không có tiêu đề.</p></body></html>",
            ),
            (
                "OEBPS/text/b hai.xhtml",
                "<html><head><title/><script src='x.js'/></head><body><h1>Chương 1<br/>Mở đầu</h1><p>Tie\u{302}\u{301}ng <b>Việt</b></p><div>Đoạn&nbsp;hai<br/>Đoạn ba</div></body></html>",
            ),
        ]))
        .unwrap();
        assert_eq!(book.title, "Truyện thử");
        assert_eq!(book.author, "Nguyễn Ánh");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title, "Chương 1 Mở đầu");
        assert_eq!(
            texts(&book.chapters[0]),
            ["Tiếng Việt", "Đoạn hai", "Đoạn ba"]
        );
        assert_eq!(book.chapters[1].title, "Chương 2");
        assert_eq!(texts(&book.chapters[1]), ["Không có tiêu đề."]);
    }

    #[test]
    fn rejects_invalid_books() {
        assert!(parse(b"not a zip".to_vec()).is_err());
        assert!(parse(archive(&[("a.txt", "x")])).is_err());
        assert!(parse(archive(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/book.opf", PACKAGE),
        ]))
        .is_err());
        assert!(open_file(Path::new("book.pdf")).is_err());
    }

    #[test]
    fn enforces_the_inflated_size_limit() {
        let mut archive = Archive::new(archive(&[("a.txt", "12345")])).unwrap();
        archive.remaining = 4;
        assert!(archive.read("a.txt").is_err());
    }

    #[test]
    fn keeps_paths_inside_the_archive() {
        assert_eq!(
            resolve_path("OEBPS/book.opf", "../text/a.xhtml#x").as_deref(),
            Some("text/a.xhtml")
        );
        assert_eq!(resolve_path("OEBPS/book.opf", "../../a.xhtml"), None);
        assert_eq!(resolve_path("book.opf", "%2e%2e/a.xhtml"), None);
    }

    #[test]
    fn splits_large_chapters_without_losing_text() {
        let source = "đoạn văn ".repeat(40_000);
        let chapter = Chapter::from_plain_text("Dài", &source);
        assert!(chapter.pages.len() > 1);
        assert_eq!(texts(&chapter).join(" "), source.trim());
    }
}
