use crate::domain::ports::{DocumentExtractionError, DocumentTextExtractor};
use encoding_rs::GBK;
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

const MAX_TEXT_UPLOAD_SIZE: usize = 10 * 1024 * 1024;
const MAX_BINARY_UPLOAD_SIZE: usize = 20 * 1024 * 1024;
const MAX_EXTRACTED_TEXT_SIZE: usize = 20 * 1024 * 1024;
const MAX_EPUB_ENTRIES: usize = 10_000;
const MAX_CONTAINER_SIZE: usize = 256 * 1024;
const MAX_PACKAGE_SIZE: usize = 2 * 1024 * 1024;
const MAX_CHAPTER_SIZE: usize = 5 * 1024 * 1024;

pub struct EbookTextExtractor;

#[derive(Clone, Copy)]
enum DocumentFormat {
    Text,
    Epub,
    Pdf,
}

impl DocumentFormat {
    fn label(self) -> &'static str {
        match self {
            Self::Text => "TXT",
            Self::Epub => "EPUB",
            Self::Pdf => "PDF",
        }
    }

    fn upload_limit(self) -> usize {
        match self {
            Self::Text => MAX_TEXT_UPLOAD_SIZE,
            Self::Epub | Self::Pdf => MAX_BINARY_UPLOAD_SIZE,
        }
    }
}

impl DocumentTextExtractor for EbookTextExtractor {
    fn extract_text(
        &self,
        file_name: Option<&str>,
        content_type: Option<&str>,
        data: &[u8],
    ) -> Result<String, DocumentExtractionError> {
        let format = detect_format(file_name, content_type, data)?;
        if data.len() > format.upload_limit() {
            return Err(DocumentExtractionError::UploadTooLarge {
                format: format.label(),
                max_bytes: format.upload_limit(),
            });
        }

        let text = match format {
            DocumentFormat::Text => decode_text(data)?,
            DocumentFormat::Epub => extract_epub_text(data)?,
            DocumentFormat::Pdf => pdf_extract::extract_text_from_mem(data)
                .map_err(|error| DocumentExtractionError::InvalidPdf(error.to_string()))?,
        };
        let text = normalize_text(text);
        if text.is_empty() {
            return Err(DocumentExtractionError::EmptyDocument);
        }
        if text.len() > MAX_EXTRACTED_TEXT_SIZE {
            return Err(DocumentExtractionError::ExtractedTextTooLarge {
                max_bytes: MAX_EXTRACTED_TEXT_SIZE,
            });
        }
        Ok(text)
    }
}

fn detect_format(
    file_name: Option<&str>,
    content_type: Option<&str>,
    data: &[u8],
) -> Result<DocumentFormat, DocumentExtractionError> {
    if let Some(extension) = file_name
        .and_then(|name| Path::new(name).extension())
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
    {
        return match extension.as_str() {
            "txt" => Ok(DocumentFormat::Text),
            "epub" => Ok(DocumentFormat::Epub),
            "pdf" => Ok(DocumentFormat::Pdf),
            _ => Err(DocumentExtractionError::UnsupportedType),
        };
    }

    let mime = content_type
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "text/plain" => Ok(DocumentFormat::Text),
        "application/epub+zip" => Ok(DocumentFormat::Epub),
        "application/pdf" => Ok(DocumentFormat::Pdf),
        "application/octet-stream" | "" if data.starts_with(b"PK\x03\x04") => {
            Ok(DocumentFormat::Epub)
        }
        "application/octet-stream" | "" if data.starts_with(b"%PDF-") => Ok(DocumentFormat::Pdf),
        _ => Err(DocumentExtractionError::UnsupportedType),
    }
}

fn decode_text(data: &[u8]) -> Result<String, DocumentExtractionError> {
    if let Some(bytes) = data.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(bytes.to_vec())
            .map_err(|_| DocumentExtractionError::InvalidTextEncoding);
    }
    if let Some(bytes) = data.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(bytes, true);
    }
    if let Some(bytes) = data.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(bytes, false);
    }
    if let Ok(text) = std::str::from_utf8(data) {
        return Ok(text.to_owned());
    }
    GBK.decode_without_bom_handling_and_without_replacement(data)
        .map(|text| text.into_owned())
        .ok_or(DocumentExtractionError::InvalidTextEncoding)
}

fn decode_utf16(data: &[u8], little_endian: bool) -> Result<String, DocumentExtractionError> {
    if !data.len().is_multiple_of(2) {
        return Err(DocumentExtractionError::InvalidTextEncoding);
    }
    // The length check above guarantees an exact multiple of 2, so the
    // as_chunks remainder is always empty.
    let units = data.as_chunks::<2>().0.iter().map(|bytes| {
        if little_endian {
            u16::from_le_bytes(*bytes)
        } else {
            u16::from_be_bytes(*bytes)
        }
    });
    std::char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| DocumentExtractionError::InvalidTextEncoding)
}

#[derive(Deserialize)]
struct ContainerDocument {
    rootfiles: RootFiles,
}

#[derive(Deserialize)]
struct RootFiles {
    #[serde(rename = "rootfile", default)]
    rootfiles: Vec<RootFile>,
}

#[derive(Deserialize)]
struct RootFile {
    #[serde(rename = "@full-path")]
    full_path: String,
}

#[derive(Deserialize)]
struct PackageDocument {
    manifest: Manifest,
    spine: Spine,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "item", default)]
    items: Vec<ManifestItem>,
}

#[derive(Deserialize)]
struct ManifestItem {
    #[serde(rename = "@id")]
    id: String,
    #[serde(rename = "@href")]
    href: String,
    #[serde(rename = "@media-type", default)]
    media_type: String,
}

#[derive(Deserialize)]
struct Spine {
    #[serde(rename = "itemref", default)]
    items: Vec<SpineItem>,
}

#[derive(Deserialize)]
struct SpineItem {
    #[serde(rename = "@idref")]
    idref: String,
    #[serde(rename = "@linear", default)]
    linear: Option<String>,
}

fn extract_epub_text(data: &[u8]) -> Result<String, DocumentExtractionError> {
    let mut archive = ZipArchive::new(Cursor::new(data))
        .map_err(|error| invalid_epub(format!("cannot open archive: {error}")))?;
    if archive.len() > MAX_EPUB_ENTRIES {
        return Err(invalid_epub("archive contains too many entries"));
    }

    let mime = read_entry(&mut archive, "mimetype", 128)?;
    if mime.trim_ascii() != b"application/epub+zip" {
        return Err(invalid_epub("missing or invalid mimetype entry"));
    }

    let container = read_entry(&mut archive, "META-INF/container.xml", MAX_CONTAINER_SIZE)?;
    let container =
        std::str::from_utf8(&container).map_err(|_| invalid_epub("container.xml is not UTF-8"))?;
    let container: ContainerDocument = quick_xml::de::from_str(container)
        .map_err(|error| invalid_epub(format!("invalid container.xml: {error}")))?;
    let package_path = container
        .rootfiles
        .rootfiles
        .first()
        .map(|root| root.full_path.as_str())
        .ok_or_else(|| invalid_epub("container.xml has no rootfile"))?;
    let package_path = safe_archive_path(None, package_path)?;

    let package = read_entry(&mut archive, &package_path, MAX_PACKAGE_SIZE)?;
    let package =
        std::str::from_utf8(&package).map_err(|_| invalid_epub("package document is not UTF-8"))?;
    let package: PackageDocument = quick_xml::de::from_str(package)
        .map_err(|error| invalid_epub(format!("invalid package document: {error}")))?;
    if package.spine.items.len() > MAX_EPUB_ENTRIES {
        return Err(invalid_epub("package spine contains too many items"));
    }

    let manifest: HashMap<_, _> = package
        .manifest
        .items
        .into_iter()
        .filter(|item| item.media_type == "application/xhtml+xml" || item.media_type == "text/html")
        .map(|item| (item.id, item.href))
        .collect();
    let mut result = String::new();
    let mut processed = HashSet::new();
    let mut expanded_bytes = 0usize;
    for item in package.spine.items {
        if item.linear.as_deref() == Some("no") {
            continue;
        }
        let Some(href) = manifest.get(&item.idref) else {
            continue;
        };
        let chapter_path = safe_archive_path(Some(&package_path), href)?;
        if !processed.insert(chapter_path.clone()) {
            return Err(invalid_epub("package spine repeats a chapter resource"));
        }
        let chapter = read_entry(&mut archive, &chapter_path, MAX_CHAPTER_SIZE)?;
        expanded_bytes = expanded_bytes.saturating_add(chapter.len());
        if expanded_bytes > MAX_EXTRACTED_TEXT_SIZE {
            return Err(DocumentExtractionError::ExtractedTextTooLarge {
                max_bytes: MAX_EXTRACTED_TEXT_SIZE,
            });
        }
        let chapter_text = html2text::from_read(chapter.as_slice(), 120)
            .map_err(|error| invalid_epub(format!("invalid XHTML in {chapter_path}: {error}")))?;
        if !chapter_text.trim().is_empty() {
            if !result.is_empty() {
                result.push_str("\n\n");
            }
            result.push_str(chapter_text.trim());
            if result.len() > MAX_EXTRACTED_TEXT_SIZE {
                return Err(DocumentExtractionError::ExtractedTextTooLarge {
                    max_bytes: MAX_EXTRACTED_TEXT_SIZE,
                });
            }
        }
    }
    Ok(result)
}

fn read_entry<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, DocumentExtractionError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|_| invalid_epub(format!("missing archive entry: {name}")))?;
    if entry.size() > limit as u64 {
        return Err(invalid_epub(format!("archive entry is too large: {name}")));
    }
    let mut data = Vec::with_capacity(entry.size() as usize);
    entry
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|error| invalid_epub(format!("cannot read {name}: {error}")))?;
    if data.len() > limit {
        return Err(invalid_epub(format!("archive entry is too large: {name}")));
    }
    Ok(data)
}

fn safe_archive_path(
    package_path: Option<&str>,
    href: &str,
) -> Result<String, DocumentExtractionError> {
    let decoded = percent_decode_str(href.split(['#', '?']).next().unwrap_or_default())
        .decode_utf8()
        .map_err(|_| invalid_epub("resource path is not UTF-8"))?;
    let decoded = decoded.replace('\\', "/");
    let mut path = package_path
        .and_then(|path| Path::new(path).parent())
        .map(Path::to_path_buf)
        .unwrap_or_default();
    for component in Path::new(&decoded).components() {
        match component {
            Component::Normal(value) => path.push(value),
            Component::CurDir => {}
            Component::ParentDir => {
                if !path.pop() {
                    return Err(invalid_epub("resource path escapes the archive root"));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(invalid_epub("resource path must be relative"));
            }
        }
    }
    path_to_archive_name(path)
}

fn path_to_archive_name(path: PathBuf) -> Result<String, DocumentExtractionError> {
    let parts = path
        .components()
        .map(|component| match component {
            Component::Normal(value) => value
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid_epub("resource path is not UTF-8")),
            _ => Err(invalid_epub("resource path is invalid")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.is_empty() {
        return Err(invalid_epub("resource path is empty"));
    }
    Ok(parts.join("/"))
}

fn normalize_text(mut text: String) -> String {
    if text.contains('\r') {
        text = text.replace("\r\n", "\n").replace('\r', "\n");
    }
    if text.contains('\0') {
        text.retain(|c| c != '\0');
    }
    let text = text.trim();
    let mut normalized = String::with_capacity(text.len());
    let mut blank = false;
    for line in text.lines().map(str::trim_end) {
        if blank && line.is_empty() {
            continue;
        }
        if !normalized.is_empty() {
            normalized.push('\n');
        }
        normalized.push_str(line);
        blank = line.is_empty();
    }
    normalized.shrink_to_fit();
    normalized
}

fn invalid_epub(message: impl Into<String>) -> DocumentExtractionError {
    DocumentExtractionError::InvalidEpub(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn sample_epub_with_spine(spine: &str) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer.start_file("mimetype", stored).unwrap();
        writer.write_all(b"application/epub+zip").unwrap();

        let options = SimpleFileOptions::default();
        writer
            .start_file("META-INF/container.xml", options)
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?>
                <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles>
                </container>"#,
            )
            .unwrap();
        writer.start_file("OPS/book.opf", options).unwrap();
        writer
            .write_all(
                format!(
                    r#"<?xml version="1.0"?>
                <package xmlns="http://www.idpf.org/2007/opf">
                  <manifest>
                    <item id="two" href="chapters/two.xhtml" media-type="application/xhtml+xml"/>
                    <item id="one" href="chapters/one.xhtml" media-type="application/xhtml+xml"/>
                  </manifest>
                  <spine>{spine}</spine>
                </package>"#
                )
                .as_bytes(),
            )
            .unwrap();
        writer
            .start_file("OPS/chapters/one.xhtml", options)
            .unwrap();
        writer
            .write_all("<html><body><h1>第一章</h1><p>山雨欲来。</p></body></html>".as_bytes())
            .unwrap();
        writer
            .start_file("OPS/chapters/two.xhtml", options)
            .unwrap();
        writer
            .write_all(b"<html><body><h1>Chapter Two</h1><p>The journey begins.</p></body></html>")
            .unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn sample_epub() -> Vec<u8> {
        sample_epub_with_spine(r#"<itemref idref="one"/><itemref idref="two"/>"#)
    }

    #[test]
    fn extracts_epub_in_spine_order() {
        let text = EbookTextExtractor
            .extract_text(
                Some("story.epub"),
                Some("application/octet-stream"),
                &sample_epub(),
            )
            .unwrap();
        assert!(text.find("第一章").unwrap() < text.find("Chapter Two").unwrap());
        assert!(text.contains("山雨欲来"));
        assert!(text.contains("The journey begins"));
    }

    #[test]
    fn rejects_repeated_spine_resources() {
        let epub = sample_epub_with_spine(r#"<itemref idref="one"/><itemref idref="one"/>"#);
        assert!(matches!(
            EbookTextExtractor.extract_text(Some("story.epub"), None, &epub),
            Err(DocumentExtractionError::InvalidEpub(_))
        ));
    }

    #[test]
    fn decodes_utf8_utf16_and_gbk_text() {
        assert_eq!(
            decode_text("第一章\n正文".as_bytes()).unwrap(),
            "第一章\n正文"
        );
        let utf16 = [0xFF, 0xFE, 0x2C, 0x7B, 0x00, 0x4E, 0x87, 0x65];
        assert_eq!(decode_text(&utf16).unwrap(), "第一文");
        let (gbk, _, _) = GBK.encode("第一章");
        assert_eq!(decode_text(&gbk).unwrap(), "第一章");
    }

    #[test]
    fn text_normalization_matches_scalar_oracle() {
        fn oracle(input: &str) -> String {
            let mut output = String::new();
            let mut whitespace = String::new();
            let mut breaks = 0;
            let mut input = input.chars().peekable();
            while let Some(scalar) = input.next() {
                match scalar {
                    '\r' | '\n' => {
                        if scalar == '\r' && input.peek() == Some(&'\n') {
                            input.next();
                        }
                        whitespace.clear();
                        breaks = (breaks + 1).min(2);
                    }
                    '\0' => {}
                    scalar if scalar.is_whitespace() => whitespace.push(scalar),
                    scalar => {
                        if !output.is_empty() {
                            output.extend(std::iter::repeat_n('\n', breaks));
                            output.push_str(&whitespace);
                        }
                        output.push(scalar);
                        whitespace.clear();
                        breaks = 0;
                    }
                }
            }
            output
        }

        let extract = |input: &str| {
            EbookTextExtractor.extract_text(Some("novel.txt"), None, input.as_bytes())
        };
        assert_eq!(extract("A\r\0\n  B").unwrap(), "A\n\n  B");
        assert_eq!(
            extract("\u{2003}甲\t\r\n\t🦀 \n \n\n 乙 \u{2003}").unwrap(),
            "甲\n\t🦀\n\n 乙"
        );
        let alphabet = ['\r', '\n', '\0', ' ', '\t', '\u{2003}', 'A', '界'];
        for length in 0..=5 {
            for mut code in 0..alphabet.len().pow(length) {
                let input = (0..length)
                    .map(|_| {
                        let scalar = alphabet[code % alphabet.len()];
                        code /= alphabet.len();
                        scalar
                    })
                    .collect::<String>();
                let expected = oracle(&input);
                let actual = extract(&input);
                if expected.is_empty() {
                    let error = actual.unwrap_err();
                    assert!(matches!(error, DocumentExtractionError::EmptyDocument));
                    assert_eq!(error.to_string(), "the document contains no readable text");
                } else {
                    assert_eq!(actual.unwrap(), expected, "source {input:?}");
                }
            }
        }
    }

    #[test]
    fn text_normalization_retains_small_results_and_exact_upload_errors() {
        let compacted = format!("  A\n{}  B ", "\u{2003}\n".repeat(256 * 1024));
        let result = EbookTextExtractor
            .extract_text(Some("novel.txt"), None, compacted.as_bytes())
            .unwrap();
        assert_eq!(result, "A\n\n  B");
        assert!(
            result.capacity() <= 4096,
            "retained capacity {}",
            result.capacity()
        );

        for (name, bytes, message) in [
            (
                "novel.txt",
                &[0xFF, 0xFE, 0][..],
                "the text file encoding is not supported",
            ),
            (
                "novel.txt",
                &[0xEF, 0xBB, 0xBF, 0xFF][..],
                "the text file encoding is not supported",
            ),
            (
                "novel.bin",
                b"A",
                "unsupported file type; upload a TXT, EPUB, or PDF file",
            ),
        ] {
            let error = EbookTextExtractor
                .extract_text(Some(name), None, bytes)
                .unwrap_err();
            assert!(matches!(
                (name, &error),
                ("novel.txt", DocumentExtractionError::InvalidTextEncoding)
                    | ("novel.bin", DocumentExtractionError::UnsupportedType)
            ));
            assert_eq!(error.to_string(), message);
        }

        let mut bytes = vec![b' '; 10 * 1024 * 1024];
        bytes[0] = b'A';
        assert_eq!(
            EbookTextExtractor
                .extract_text(Some("novel.txt"), None, &bytes)
                .unwrap(),
            "A"
        );
        bytes.push(b'B');
        let error = EbookTextExtractor
            .extract_text(Some("novel.txt"), None, &bytes)
            .unwrap_err();
        assert!(matches!(
            error,
            DocumentExtractionError::UploadTooLarge {
                format: "TXT",
                max_bytes: 10_485_760
            }
        ));
        assert_eq!(
            error.to_string(),
            "TXT file exceeds the 10485760 byte upload limit"
        );
    }

    #[test]
    fn rejects_unsupported_extensions_and_archive_traversal() {
        assert!(matches!(
            detect_format(Some("story.docx"), None, b"PK\x03\x04"),
            Err(DocumentExtractionError::UnsupportedType)
        ));
        assert!(safe_archive_path(None, "../outside.xhtml").is_err());
    }

    /// Deterministic xorshift64*: every malformed-input run below is
    /// reproducible and CI-cheap, so a failure is a stable regression signal.
    fn next(state: &mut u64) -> u64 {
        let mut x = *state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        *state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    #[test]
    fn malformed_text_bytes_decode_bounded_or_fail_cleanly() {
        // Property: a successful decode never grows the character count beyond
        // the input byte count (every supported encoding uses >= 1 byte per
        // character), and failures carry a non-empty, bounded error.
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..2_000 {
            let len = (next(&mut state) % 64) as usize;
            let data = (0..len).map(|_| next(&mut state) as u8).collect::<Vec<_>>();
            match decode_text(&data) {
                Ok(text) => assert!(
                    text.chars().count() <= data.len(),
                    "decoded characters must not exceed input bytes"
                ),
                Err(error) => assert!(!error.to_string().is_empty()),
            }
        }
    }

    #[test]
    fn malformed_epub_bytes_extract_bounded_or_fail_cleanly() {
        // Property: prefix truncations, byte flips, and PK-prefixed garbage
        // never panic; successes stay inside the extracted-text cap and
        // failures are non-empty.
        let sample = sample_epub();
        for cut in 0..sample.len() {
            let data = &sample[..cut];
            match EbookTextExtractor.extract_text(Some("fuzz.epub"), None, data) {
                Ok(text) => assert!(
                    !text.is_empty() && text.len() <= MAX_EXTRACTED_TEXT_SIZE,
                    "truncated epub produced unbounded text"
                ),
                Err(error) => assert!(!error.to_string().is_empty()),
            }
        }
        let mut state = 0xDEAD_BEEF_CAFE_BABEu64;
        for _ in 0..300 {
            let mut data = sample.clone();
            let flip = (next(&mut state) as usize) % data.len();
            data[flip] ^= (next(&mut state) as u8) | 1;
            match EbookTextExtractor.extract_text(Some("fuzz.epub"), None, &data) {
                Ok(text) => assert!(
                    !text.is_empty() && text.len() <= MAX_EXTRACTED_TEXT_SIZE,
                    "flipped epub produced unbounded text"
                ),
                Err(error) => assert!(!error.to_string().is_empty()),
            }
        }
        for _ in 0..300 {
            let len = 8 + (next(&mut state) % 512) as usize;
            let mut data = Vec::with_capacity(len);
            data.extend_from_slice(b"PK\x03\x04");
            data.extend((0..len - 4).map(|_| next(&mut state) as u8));
            match EbookTextExtractor.extract_text(Some("fuzz.epub"), None, &data) {
                Ok(text) => assert!(
                    !text.is_empty() && text.len() <= MAX_EXTRACTED_TEXT_SIZE,
                    "garbage epub produced unbounded text"
                ),
                Err(error) => assert!(!error.to_string().is_empty()),
            }
        }
    }

    #[test]
    fn malformed_pdf_bytes_extract_bounded_or_fail_cleanly() {
        // Property: PDF-magic-prefixed garbage never panics the third-party
        // extractor; failures stay bounded and non-empty.
        let mut state = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..300 {
            let len = 8 + (next(&mut state) % 512) as usize;
            let mut data = Vec::with_capacity(len);
            data.extend_from_slice(b"%PDF-");
            data.extend((0..len - 5).map(|_| next(&mut state) as u8));
            match EbookTextExtractor.extract_text(Some("fuzz.pdf"), None, &data) {
                Ok(text) => assert!(
                    !text.is_empty() && text.len() <= MAX_EXTRACTED_TEXT_SIZE,
                    "garbage pdf produced unbounded text"
                ),
                Err(error) => assert!(!error.to_string().is_empty()),
            }
        }
    }

    #[test]
    fn oversized_archive_entries_are_rejected() {
        // A bomb entry declares ~6 MiB uncompressed but compresses to a few
        // kilobytes. The header-size fast path and the bounded read cap are
        // two independent layers; the test pins the rejection outcome, so
        // removing either layer alone cannot hide a regression.
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("mimetype", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"application/epub+zip").unwrap();
        writer
            .start_file("META-INF/container.xml", SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?>
                <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles>
                </container>"#,
            )
            .unwrap();
        writer
            .start_file("OPS/book.opf", SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?>
                <package xmlns="http://www.idpf.org/2007/opf">
                  <manifest>
                    <item id="bomb" href="chapters/bomb.xhtml" media-type="application/xhtml+xml"/>
                  </manifest>
                  <spine><itemref idref="bomb"/></spine>
                </package>"#,
            )
            .unwrap();
        writer
            .start_file("OPS/chapters/bomb.xhtml", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&vec![0u8; 6 * 1024 * 1024]).unwrap();
        let epub = writer.finish().unwrap().into_inner();
        assert!(
            epub.len() < 64 * 1024,
            "the bomb fixture must compress: {} bytes",
            epub.len()
        );

        let error = EbookTextExtractor
            .extract_text(Some("bomb.epub"), None, &epub)
            .unwrap_err();
        assert!(
            matches!(&error, DocumentExtractionError::InvalidEpub(message) if message.contains("too large")),
            "the bomb entry must be rejected: {error:?}"
        );
    }

    #[test]
    fn expanded_text_cap_rejects_many_chapters_within_entry_limits() {
        // Five 4.5 MiB chapters compress to a small archive and each passes
        // the per-entry limit, but their expanded text exceeds the 20 MiB
        // extracted-text cap: the outcome must stay a bounded rejection.
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("mimetype", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"application/epub+zip").unwrap();
        writer
            .start_file("META-INF/container.xml", SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?>
                <container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                  <rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles>
                </container>"#,
            )
            .unwrap();
        writer
            .start_file("OPS/book.opf", SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0"?>
                <package xmlns="http://www.idpf.org/2007/opf">
                  <manifest>
                    <item id="c1" href="chapters/one.xhtml" media-type="application/xhtml+xml"/>
                    <item id="c2" href="chapters/two.xhtml" media-type="application/xhtml+xml"/>
                    <item id="c3" href="chapters/three.xhtml" media-type="application/xhtml+xml"/>
                    <item id="c4" href="chapters/four.xhtml" media-type="application/xhtml+xml"/>
                    <item id="c5" href="chapters/five.xhtml" media-type="application/xhtml+xml"/>
                  </manifest>
                  <spine><itemref idref="c1"/><itemref idref="c2"/><itemref idref="c3"/><itemref idref="c4"/><itemref idref="c5"/></spine>
                </package>"#,
            )
            .unwrap();
        // Stored entries keep the debug-build test fast (no deflate/inflate)
        // while the archive stays inside the upload limit; only the final
        // chapter is deflated to prove the mixed path.
        // Stored chapters keep the debug-build test fast (no deflate/inflate)
        // while the archive stays inside the upload limit. The test pins the
        // rejection OUTCOME: both the expanded-byte check and the result-size
        // check can trip it, and each is an independent defense layer.
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for index in ["one", "two", "three", "four"] {
            writer
                .start_file(format!("OPS/chapters/{index}.xhtml"), stored)
                .unwrap();
            writer.write_all(&vec![b'a'; 9 * 512 * 1024]).unwrap();
        }
        writer
            .start_file("OPS/chapters/five.xhtml", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&vec![b'a'; 9 * 512 * 1024]).unwrap();
        let epub = writer.finish().unwrap().into_inner();
        assert!(
            epub.len() < MAX_BINARY_UPLOAD_SIZE,
            "fixture must stay inside the upload limit"
        );

        let error = EbookTextExtractor
            .extract_text(Some("wide.epub"), None, &epub)
            .unwrap_err();
        assert!(
            matches!(
                &error,
                DocumentExtractionError::ExtractedTextTooLarge { .. }
            ),
            "the expanded-text cap must reject the fixture: {error:?}"
        );
        assert_eq!(
            error.to_string(),
            "extracted document text exceeds the 20971520 byte limit"
        );
    }
}
