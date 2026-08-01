//! Mobipocket parsing.
//!
//! PalmDB container. MOBI 6 is PalmDOC LZ77 over HTML; KF8/AZW3 carries a
//! second, EPUB-like section. DRM-protected files must fail with `Error::Drm`,
//! never with a parse error.
//!
//! How far KF8 goes here: the section is located, its headers and EXTH are
//! read, its text is decompressed, and flow 0 — the concatenated XHTML — is
//! split on `<html>` boundaries into chapters. The SKEL and fragment indices
//! that say how to fold each chunk back into its skeleton are *not* read, so
//! the prose arrives in reading order but the element nesting is the raw
//! storage order rather than the publisher's. Cross-part links are dropped.
//! When any of that fails and the file also carries a MOBI 6 section, that
//! section is parsed instead.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use std::collections::HashMap;

use crate::model::{text_length, BookMeta, Chapter, Format, ParsedBook, Resource, TocEntry};
use crate::sanitize;
use crate::{Error, Result};

const FORMAT: &str = "Mobipocket";

const NO_COMPRESSION: u16 = 1;
const PALMDOC: u16 = 2;
const HUFF_CDIC: u16 = 17480;

/// Ceiling on what one text record may decompress to. PalmDOC records hold
/// 4096 bytes; the margin covers files that declare a larger record size, and
/// the cap keeps a hostile back-reference chain from running away.
const MAX_RECORD_TEXT: usize = 64 * 1024;

/// Stands in for `<mbp:pagebreak>` between the rewrite and the split.
const BREAK: &str = "\u{0}\u{1}break\u{1}\u{0}";

/// A piece shorter than this is a stray page break or a run of front matter,
/// not a division of the book; it joins the piece before it.
const MIN_CHAPTER: usize = 32;

/// Parse a Mobipocket file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let palm = Palm::open(bytes)?;
    let record0 = palm
        .record(0)
        .ok_or_else(|| Error::malformed(FORMAT, "it has no records"))?;
    let head = Header::read(record0)?;
    head.check_drm()?;

    let boundary = if head.file_version >= 8 {
        Some(0)
    } else {
        kf8_boundary(&palm, &head)
    };

    if let Some(base) = boundary {
        if let Some(Ok(section)) = palm.record(base).map(Header::read) {
            section.check_drm()?;
            match parse_kf8(&palm, base, &section, source_name) {
                Ok(book) if !book.is_empty() => return Ok(book),
                Err(e @ Error::Drm) => return Err(e),
                _ => {}
            }
        }
    }

    let format = if boundary.is_some() {
        Format::Azw3
    } else {
        Format::Mobi
    };
    parse_mobi6(&palm, 0, &head, format, source_name)
}

fn parse_mobi6(
    palm: &Palm,
    base: usize,
    head: &Header,
    format: Format,
    source_name: &str,
) -> Result<ParsedBook> {
    let raw = head.text(palm, base)?;
    let images = Images::collect(palm, base, head);
    let anchored = insert_anchors(&raw);
    let text = head.encoding.decode(&anchored).0.into_owned();
    let text = rewrite(&text, Some(&images));

    // One page break is already a division; headings are only consulted when
    // the book has none, so a stray mark can never survive into a chapter.
    let mut cuts = marks(&text, BREAK);
    if cuts.is_empty() {
        cuts = heading_cuts(&text);
    }
    let mut chapters = chapters_from(pieces(&text, &cuts));
    if chapters.is_empty() {
        return Err(Error::malformed(FORMAT, "it holds no readable text"));
    }
    link_fragments(&mut chapters);

    Ok(finish(head, format, chapters, images, source_name))
}

fn parse_kf8(palm: &Palm, base: usize, head: &Header, source_name: &str) -> Result<ParsedBook> {
    let raw = head.text(palm, base)?;
    let flow = flow0(&raw, palm, base, head);
    let text = head.encoding.decode(flow).0.into_owned();
    let images = Images::collect(palm, base, head);

    let mut cuts = document_cuts(&text);
    if cuts.len() < 2 {
        cuts = heading_cuts(&text);
    }
    // The parts are found before the shell comes off, since `<html>` is what
    // divides them.
    let resolve = |reference: &str| kf8_reference(reference, &images);
    let rewritten: Vec<String> = pieces(&text, &cuts)
        .iter()
        .map(|piece| sanitize::rewrite_refs(&rewrite(piece, None), &resolve))
        .collect();

    let mut chapters = chapters_from(rewritten);
    if chapters.is_empty() {
        return Err(Error::malformed(
            FORMAT,
            "its Kindle section holds no readable text",
        ));
    }
    link_fragments(&mut chapters);

    Ok(finish(head, Format::Azw3, chapters, images, source_name))
}

fn finish(
    head: &Header,
    format: Format,
    chapters: Vec<Chapter>,
    images: Images,
    source_name: &str,
) -> ParsedBook {
    let toc = chapters
        .iter()
        .enumerate()
        .filter_map(|(chapter, c)| {
            c.title.clone().map(|title| TocEntry {
                title,
                chapter,
                anchor: None,
                children: Vec::new(),
            })
        })
        .collect();
    let cover = images.cover(head);
    ParsedBook {
        meta: metadata(head, source_name),
        format,
        chapters,
        toc,
        cover,
        resources: images.resources,
    }
}

// ── the container ────────────────────────────────────────────────────────────

struct Palm<'a> {
    bytes: &'a [u8],
    /// Record starts, plus a final sentinel at the end of the file.
    offsets: Vec<usize>,
}

impl<'a> Palm<'a> {
    fn open(bytes: &'a [u8]) -> Result<Palm<'a>> {
        if bytes.len() < 78 {
            return Err(Error::malformed(FORMAT, "its header is truncated"));
        }
        let count = be_u16(bytes, 76).unwrap_or(0) as usize;
        if count == 0 {
            return Err(Error::malformed(FORMAT, "it contains no records"));
        }
        let table_end = 78 + count * 8;
        if table_end > bytes.len() {
            return Err(Error::malformed(FORMAT, "its record table is truncated"));
        }
        let mut offsets = Vec::with_capacity(count + 1);
        for i in 0..count {
            let at = be_u32(bytes, 78 + i * 8).unwrap_or(0) as usize;
            offsets.push(at.clamp(table_end, bytes.len()));
        }
        // Out-of-order offsets describe overlapping records; sorting is the
        // only reading of them that yields usable slices.
        offsets.sort_unstable();
        offsets.push(bytes.len());
        Ok(Palm { bytes, offsets })
    }

    fn len(&self) -> usize {
        self.offsets.len() - 1
    }

    fn record(&self, index: usize) -> Option<&'a [u8]> {
        let start = *self.offsets.get(index)?;
        let end = *self.offsets.get(index + 1)?;
        self.bytes.get(start..end)
    }
}

// ── record 0 ─────────────────────────────────────────────────────────────────

struct Header {
    compression: u16,
    text_length: u32,
    record_count: u16,
    record_size: u16,
    encryption: u16,
    encoding: &'static encoding_rs::Encoding,
    file_version: u32,
    first_image: u32,
    first_non_book: u32,
    locale: u32,
    extra_flags: u16,
    fdst: u32,
    full_name: Option<String>,
    exth: Vec<(u32, Vec<u8>)>,
}

impl Header {
    fn read(record0: &[u8]) -> Result<Header> {
        if record0.len() < 16 {
            return Err(Error::malformed(
                FORMAT,
                "its first record is too short to describe the text",
            ));
        }
        let mut head = Header {
            compression: be_u16(record0, 0).unwrap_or(NO_COMPRESSION),
            text_length: be_u32(record0, 4).unwrap_or(0),
            record_count: be_u16(record0, 8).unwrap_or(0),
            record_size: be_u16(record0, 10).unwrap_or(4096),
            encryption: be_u16(record0, 12).unwrap_or(0),
            // A PalmDOC file with no MOBI header predates Unicode entirely.
            encoding: encoding_rs::WINDOWS_1252,
            file_version: 0,
            first_image: 0,
            first_non_book: 0,
            locale: 0,
            extra_flags: 0,
            fdst: 0,
            full_name: None,
            exth: Vec::new(),
        };
        if record0.get(16..20) != Some(b"MOBI") {
            return Ok(head);
        }

        let length = be_u32(record0, 20).unwrap_or(0) as usize;
        let field = |at: usize| -> Option<u32> {
            if at + 4 <= 16usize.saturating_add(length) {
                be_u32(record0, at)
            } else {
                None
            }
        };
        head.encoding = match field(28) {
            Some(65001) => encoding_rs::UTF_8,
            _ => encoding_rs::WINDOWS_1252,
        };
        head.file_version = field(36).unwrap_or(0);
        head.first_non_book = field(80).unwrap_or(0);
        head.locale = field(92).unwrap_or(0);
        head.first_image = field(108).unwrap_or(0);
        head.fdst = field(192).unwrap_or(0);
        if length >= 228 {
            head.extra_flags = be_u16(record0, 242).unwrap_or(0);
        }
        head.full_name = full_name(record0, field(84), field(88), head.encoding);
        head.exth = read_exth(record0, 16usize.saturating_add(length));
        Ok(head)
    }

    fn check_drm(&self) -> Result<()> {
        if self.encryption != 0 {
            return Err(Error::Drm);
        }
        Ok(())
    }

    fn exth_all(&self, kind: u32) -> Vec<String> {
        self.exth
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, value)| self.encoding.decode(value).0.into_owned())
            .collect()
    }

    fn exth_str(&self, kind: u32) -> Option<String> {
        self.exth_all(kind).into_iter().next()
    }

    fn exth_u32(&self, kind: u32) -> Option<u32> {
        self.exth
            .iter()
            .find(|(k, value)| *k == kind && value.len() >= 4)
            .and_then(|(_, value)| be_u32(value, 0))
    }

    /// Where the resource records begin. The index is section-relative in KF8
    /// and absolute in MOBI 6, and files disagree about which; whichever
    /// candidate lands on an image wins.
    fn image_start(&self, palm: &Palm, base: usize) -> Option<usize> {
        let index = match self.first_image {
            0 | u32::MAX => self.first_non_book,
            index => index,
        };
        if index == 0 || index == u32::MAX {
            return None;
        }
        let shifted = base.checked_add(index as usize)?;
        for candidate in [shifted, index as usize] {
            if palm
                .record(candidate)
                .is_some_and(|data| image_kind(data).is_some())
            {
                return Some(candidate);
            }
        }
        (shifted < palm.len()).then_some(shifted)
    }

    /// Concatenated, decompressed text of this section.
    fn text(&self, palm: &Palm, base: usize) -> Result<Vec<u8>> {
        match self.compression {
            NO_COMPRESSION | PALMDOC => {}
            HUFF_CDIC => return Err(Error::Unsupported(FORMAT)),
            other => {
                return Err(Error::malformed(
                    FORMAT,
                    format!("it is packed with an unknown scheme ({other})"),
                ))
            }
        }
        let limit = (self.record_size as usize).clamp(4096, MAX_RECORD_TEXT);
        let mut out = Vec::new();
        for index in 1..=self.record_count as usize {
            let Some(record) = palm.record(base + index) else {
                break;
            };
            let record = self.trim_trailers(record);
            if self.compression == NO_COMPRESSION {
                out.extend_from_slice(record);
            } else {
                unpack_lz77(record, &mut out, limit);
            }
        }
        if out.is_empty() {
            return Err(Error::malformed(FORMAT, "it holds no text"));
        }
        let declared = self.text_length as usize;
        if declared > 0 && declared < out.len() {
            out.truncate(declared);
        }
        Ok(out)
    }

    /// Strip the multibyte-overlap and index trailers some records carry after
    /// the compressed text. Their presence is declared by the extra-data flags.
    fn trim_trailers<'a>(&self, mut record: &'a [u8]) -> &'a [u8] {
        let mut flags = self.extra_flags >> 1;
        while flags != 0 {
            if flags & 1 != 0 {
                let size = trailing_size(record);
                if size == 0 || size > record.len() {
                    return record;
                }
                record = &record[..record.len() - size];
            }
            flags >>= 1;
        }
        if self.extra_flags & 1 != 0 {
            if let Some(last) = record.last() {
                let overlap = (*last & 3) as usize + 1;
                if overlap <= record.len() {
                    record = &record[..record.len() - overlap];
                }
            }
        }
        record
    }
}

fn full_name(
    record0: &[u8],
    at: Option<u32>,
    length: Option<u32>,
    encoding: &'static encoding_rs::Encoding,
) -> Option<String> {
    let at = at? as usize;
    let end = at.saturating_add(length? as usize).min(record0.len());
    let raw = record0.get(at..end)?;
    let name = encoding.decode(raw).0.into_owned();
    let name = collapse(name.trim_matches('\0'));
    (!name.is_empty()).then_some(name)
}

fn read_exth(record0: &[u8], at: usize) -> Vec<(u32, Vec<u8>)> {
    let mut out = Vec::new();
    if record0.get(at..at.saturating_add(4)) != Some(b"EXTH") {
        return out;
    }
    let count = be_u32(record0, at + 8).unwrap_or(0) as usize;
    let mut cursor = at + 12;
    for _ in 0..count.min(4096) {
        let (Some(kind), Some(size)) = (be_u32(record0, cursor), be_u32(record0, cursor + 4))
        else {
            break;
        };
        let size = size as usize;
        if size < 8 {
            break;
        }
        let Some(data) = record0.get(cursor + 8..cursor + size) else {
            break;
        };
        out.push((kind, data.to_vec()));
        cursor += size;
    }
    out
}

// ── compression ──────────────────────────────────────────────────────────────

/// PalmDOC LZ77. Appends to `out`, stopping once this record has contributed
/// `limit` bytes.
fn unpack_lz77(input: &[u8], out: &mut Vec<u8>, limit: usize) {
    let start = out.len();
    let mut i = 0;
    while i < input.len() && out.len() - start < limit {
        let byte = input[i];
        i += 1;
        match byte {
            0 => out.push(0),
            1..=8 => {
                let end = (i + byte as usize).min(input.len());
                out.extend_from_slice(&input[i..end]);
                i = end;
            }
            9..=0x7F => out.push(byte),
            0x80..=0xBF => {
                let Some(next) = input.get(i) else { break };
                i += 1;
                let pair = ((byte as usize) << 8 | *next as usize) & 0x3FFF;
                let distance = pair >> 3;
                let length = (pair & 7) + 3;
                if distance == 0 || distance > out.len() {
                    break;
                }
                let mut at = out.len() - distance;
                for _ in 0..length {
                    let Some(byte) = out.get(at).copied() else {
                        break;
                    };
                    out.push(byte);
                    at += 1;
                }
            }
            _ => {
                out.push(b' ');
                out.push(byte ^ 0x80);
            }
        }
    }
}

/// Size of the trailing data entry at the end of a record, itself encoded
/// backwards as a variable-width integer, seven bits to the byte.
fn trailing_size(data: &[u8]) -> usize {
    let mut result = 0usize;
    let mut bits = 0;
    let mut end = data.len();
    while end > 0 {
        let byte = data[end - 1];
        result |= ((byte & 0x7F) as usize) << bits;
        bits += 7;
        end -= 1;
        if byte & 0x80 != 0 || bits >= 28 {
            break;
        }
    }
    result
}

// ── KF8 ──────────────────────────────────────────────────────────────────────

/// Record index where the KF8 half of a dual-format file starts. EXTH 121
/// names either the `BOUNDARY` marker or the section itself depending on who
/// wrote the file, so both readings are offered and the one that lands on a
/// MOBI header wins.
fn kf8_boundary(palm: &Palm, head: &Header) -> Option<usize> {
    let mut candidates = Vec::new();
    if let Some(value) = head.exth_u32(121) {
        if value != 0 && value != u32::MAX {
            candidates.push(value as usize);
            candidates.push(value as usize + 1);
        }
    }
    for index in 1..palm.len() {
        if palm.record(index) == Some(b"BOUNDARY".as_slice()) {
            candidates.push(index + 1);
        }
    }
    candidates.into_iter().find(|index| {
        *index > 0
            && palm
                .record(*index)
                .is_some_and(|record| record.get(16..20) == Some(b"MOBI"))
    })
}

/// Flow 0 of a KF8 section: the concatenated XHTML. The FDST record gives its
/// extent; without one, the last `</html>` is where the markup stops and the
/// stylesheets begin.
fn flow0<'a>(raw: &'a [u8], palm: &Palm, base: usize, head: &Header) -> &'a [u8] {
    if head.fdst != 0 && head.fdst != u32::MAX {
        for candidate in [base.saturating_add(head.fdst as usize), head.fdst as usize] {
            let Some(record) = palm.record(candidate) else {
                continue;
            };
            if !record.starts_with(b"FDST") {
                continue;
            }
            let table = be_u32(record, 4).unwrap_or(12) as usize;
            if let Some(end) = be_u32(record, table + 4) {
                let end = end as usize;
                if end > 0 && end <= raw.len() {
                    return &raw[..end];
                }
            }
        }
    }
    match rfind(raw, b"</html>") {
        Some(at) => &raw[..at + 7],
        None => raw,
    }
}

/// `kindle:embed:XXXX` is the only reference a KF8 part makes that we can
/// honour; the rest point at sibling parts we did not reassemble.
fn kf8_reference(reference: &str, images: &Images) -> Option<String> {
    let reference = reference.trim();
    if let Some(name) = reference.strip_prefix("res:") {
        return Some(format!("res:{name}"));
    }
    let rest = reference.strip_prefix("kindle:embed:")?;
    let token = rest.split(['?', '#']).next().unwrap_or(rest);
    let index = base32(token)?;
    images.name(index).map(|name| format!("res:{name}"))
}

fn base32(token: &str) -> Option<u32> {
    if token.is_empty() || token.len() > 8 {
        return None;
    }
    let mut value: u32 = 0;
    for ch in token.chars() {
        let digit = match ch {
            '0'..='9' => ch as u32 - '0' as u32,
            'A'..='V' => ch as u32 - 'A' as u32 + 10,
            'a'..='v' => ch as u32 - 'a' as u32 + 10,
            _ => return None,
        };
        value = value.checked_mul(32)?.checked_add(digit)?;
    }
    Some(value)
}

// ── images ───────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Images {
    resources: Vec<Resource>,
    /// `recindex` — one-based from the first resource record — to name.
    by_index: HashMap<u32, String>,
}

impl Images {
    fn collect(palm: &Palm, base: usize, head: &Header) -> Images {
        let mut images = Images::default();
        let Some(start) = head.image_start(palm, base) else {
            return images;
        };
        for record in start..palm.len() {
            let Some(data) = palm.record(record) else {
                break;
            };
            let Some((mime, extension)) = image_kind(data) else {
                continue;
            };
            let index = (record - start + 1) as u32;
            let name = format!("image-{index:05}.{extension}");
            images.by_index.insert(index, name.clone());
            images.resources.push(Resource {
                name,
                mime: mime.to_string(),
                data: data.to_vec(),
            });
        }
        images
    }

    fn name(&self, index: u32) -> Option<&str> {
        self.by_index.get(&index).map(String::as_str)
    }

    fn cover(&self, head: &Header) -> Option<Resource> {
        let offset = head.exth_u32(201).or_else(|| head.exth_u32(202))?;
        let name = self.name(offset.checked_add(1)?)?;
        self.resources.iter().find(|r| r.name == name).cloned()
    }
}

/// Resource records hold art, fonts and a handful of index markers, none of
/// them labelled. The magic bytes are the only description there is.
fn image_kind(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.len() < 12 {
        return None;
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("image/jpeg", "jpg"));
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("image/png", "png"));
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some(("image/gif", "gif"));
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Some(("image/webp", "webp"));
    }
    if data.starts_with(b"BM") {
        return Some(("image/bmp", "bmp"));
    }
    if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
        return Some(("image/tiff", "tif"));
    }
    None
}

// ── the text ─────────────────────────────────────────────────────────────────

/// MOBI 6 links are byte offsets into the raw text, so every referenced offset
/// gets an anchor before the bytes are decoded and split.
fn insert_anchors(raw: &[u8]) -> Vec<u8> {
    let mut targets = collect_filepos(raw);
    targets.sort_unstable();
    targets.dedup();
    if targets.is_empty() {
        return raw.to_vec();
    }

    let mut out = Vec::with_capacity(raw.len() + targets.len() * 20);
    let mut last = 0usize;
    for target in targets {
        let Some(at) = anchor_position(raw, target as usize) else {
            continue;
        };
        if at < last {
            continue;
        }
        out.extend_from_slice(&raw[last..at]);
        out.extend_from_slice(format!("<a id=\"fp{target}\"></a>").as_bytes());
        last = at;
    }
    out.extend_from_slice(&raw[last..]);
    out
}

fn collect_filepos(raw: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(offset) = find(&raw[from..], b"filepos") {
        let mut i = from + offset + 7;
        from = i;
        while raw.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        if raw.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        while raw
            .get(i)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'"' || *b == b'\'')
        {
            i += 1;
        }
        let start = i;
        while raw.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            continue;
        }
        if let Ok(value) = std::str::from_utf8(&raw[start..i])
            .unwrap_or("")
            .parse::<u32>()
        {
            out.push(value);
        }
    }
    out
}

/// An offset that does not land on a tag is a rounding error in the file;
/// nudging forward to the next tag keeps the anchor from splitting one.
fn anchor_position(raw: &[u8], at: usize) -> Option<usize> {
    if at >= raw.len() {
        return None;
    }
    if raw[at] == b'<' {
        return Some(at);
    }
    let limit = (at + 64).min(raw.len());
    find(&raw[at..limit], b"<").map(|offset| at + offset)
}

/// Elements dropped with their contents. A text record holds a whole
/// document, and the sanitiser cleans fragments, so the shell has to come off
/// before it: `<head>` reaching the reading page as markup is the difference
/// between a chapter and a chapter with the word "ignored" in front of it.
#[rustfmt::skip]
const DROPPED: [&str; 8] = [
    "head", "title", "script", "style", "guide", "reference", "svg", "form",
];

/// Elements whose tags go but whose contents stay.
#[rustfmt::skip]
const UNWRAPPED: [&str; 5] = ["html", "body", "mbp:frameset", "mbp:section", "mbp:slave-frameset"];

/// Take the document shell off, and — for MOBI 6, where `images` is given —
/// turn its own attributes into the model's vocabulary: `recindex` into a
/// resource reference, `filepos` into a fragment, `<mbp:pagebreak>` into a
/// mark the splitter can find. Everything else is copied through untouched so
/// entities and prose survive byte for byte.
fn rewrite(text: &str, images: Option<&Images>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut skipping = "";
    let mut depth = 0usize;

    while let Some(at) = rest.find('<') {
        if skipping.is_empty() {
            out.push_str(&rest[..at]);
        }
        let tail = &rest[at..];

        if let Some(body) = tail.strip_prefix("<!--") {
            let end = body.find("-->").map_or(tail.len(), |i| i + 7);
            rest = &tail[end..];
            continue;
        }
        if !opens_a_tag(tail) {
            if skipping.is_empty() {
                out.push_str("&lt;");
            }
            rest = &tail[1..];
            continue;
        }

        let end = tag_end(tail);
        let raw = &tail[..end];
        rest = &tail[end..];
        let name = tag_name(raw);
        let closing = raw.starts_with("</");
        let empty = raw.trim_end().trim_end_matches('>').ends_with('/');

        if !skipping.is_empty() {
            if name.eq_ignore_ascii_case(skipping) {
                if closing {
                    depth -= 1;
                    if depth == 0 {
                        skipping = "";
                    }
                } else if !empty {
                    depth += 1;
                }
            }
            continue;
        }
        if DROPPED.iter().any(|tag| name.eq_ignore_ascii_case(tag)) {
            if !closing && !empty {
                skipping = name;
                depth = 1;
            }
            continue;
        }
        if UNWRAPPED.iter().any(|tag| name.eq_ignore_ascii_case(tag)) {
            continue;
        }

        let Some(images) = images else {
            out.push_str(raw);
            continue;
        };
        if name.eq_ignore_ascii_case("mbp:pagebreak") {
            out.push_str(BREAK);
        } else if name.eq_ignore_ascii_case("img") {
            if let Some(name) = attr(raw, "recindex")
                .or_else(|| attr(raw, "hirecindex"))
                .or_else(|| attr(raw, "lorecindex"))
                .and_then(|value| value.trim().parse::<u32>().ok())
                .and_then(|index| images.name(index))
            {
                out.push_str(&format!("<img src=\"res:{name}\"/>"));
            }
        } else if name.eq_ignore_ascii_case("a") {
            match attr(raw, "filepos").and_then(|value| value.trim().parse::<u32>().ok()) {
                Some(target) => out.push_str(&format!("<a href=\"#fp{target}\">")),
                None => out.push_str(raw),
            }
        } else {
            out.push_str(raw);
        }
    }
    if skipping.is_empty() {
        out.push_str(rest);
    }
    out
}

fn opens_a_tag(tail: &str) -> bool {
    let bytes = tail.as_bytes();
    match bytes.get(1) {
        Some(b'/') => bytes.get(2).is_some_and(u8::is_ascii_alphabetic),
        Some(b'!') | Some(b'?') => true,
        Some(byte) => byte.is_ascii_alphabetic(),
        None => false,
    }
}

/// Index just past the `>` that closes the tag starting at byte 0, or the
/// length of the input when there is none. Quoted values may contain `>`.
fn tag_end(tag: &str) -> usize {
    let bytes = tag.as_bytes();
    let mut quote = 0u8;
    for (i, byte) in bytes.iter().enumerate().skip(1) {
        if quote != 0 {
            if *byte == quote {
                quote = 0;
            }
        } else if *byte == b'"' || *byte == b'\'' {
            quote = *byte;
        } else if *byte == b'>' {
            return i + 1;
        }
    }
    bytes.len()
}

fn tag_name(tag: &str) -> &str {
    let body = tag
        .strip_prefix("</")
        .or_else(|| tag.strip_prefix('<'))
        .unwrap_or(tag);
    let end = body
        .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
        .unwrap_or(body.len());
    &body[..end]
}

/// Value of `name` in a raw tag. MOBI writers quote attributes inconsistently,
/// so unquoted values are read too.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut from = 1usize;
    while let Some(offset) = lower.get(from..)?.find(name) {
        let at = from + offset;
        from = at + name.len();
        if !bytes.get(at - 1).is_some_and(u8::is_ascii_whitespace) {
            continue;
        }
        let mut i = at + name.len();
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let raw = tag.as_bytes();
        let (start, end) = match raw.get(i) {
            Some(quote @ (b'"' | b'\'')) => {
                let start = i + 1;
                let mut end = start;
                while raw.get(end).is_some_and(|b| b != quote) {
                    end += 1;
                }
                (start, end)
            }
            Some(_) => {
                let start = i;
                let mut end = start;
                while raw
                    .get(end)
                    .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'>' && *b != b'/')
                {
                    end += 1;
                }
                (start, end)
            }
            None => return None,
        };
        return Some(String::from_utf8_lossy(&raw[start..end]).into_owned());
    }
    None
}

// ── splitting ────────────────────────────────────────────────────────────────

/// Byte offsets of every occurrence of `mark`, which is removed from the
/// output pieces.
fn marks(text: &str, mark: &str) -> Vec<Cut> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(offset) = text[from..].find(mark) {
        let at = from + offset;
        out.push(Cut {
            at,
            skip: mark.len(),
        });
        from = at + mark.len();
    }
    out
}

/// Where a book with no page breaks divides: at its top-level headings.
fn heading_cuts(text: &str) -> Vec<Cut> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(offset) = lower[from..].find("<h") {
        let at = from + offset;
        from = at + 2;
        let bytes = lower.as_bytes();
        if !matches!(bytes.get(at + 2), Some(b'1') | Some(b'2')) {
            continue;
        }
        if !bytes
            .get(at + 3)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
        {
            continue;
        }
        out.push(Cut { at, skip: 0 });
    }
    out
}

/// Where each KF8 part begins.
fn document_cuts(text: &str) -> Vec<Cut> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(offset) = lower[from..].find("<html") {
        let at = from + offset;
        from = at + 5;
        if lower
            .as_bytes()
            .get(at + 5)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            out.push(Cut { at, skip: 0 });
        }
    }
    out
}

struct Cut {
    at: usize,
    /// Bytes consumed by the divider itself.
    skip: usize,
}

fn pieces(text: &str, cuts: &[Cut]) -> Vec<String> {
    if cuts.is_empty() {
        return vec![text.to_string()];
    }
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut from = 0usize;
    for cut in cuts {
        if cut.at >= from {
            out.push(text[from..cut.at].to_string());
        }
        from = cut.at + cut.skip;
    }
    out.push(text[from.min(text.len())..].to_string());
    out
}

fn chapters_from(pieces: Vec<String>) -> Vec<Chapter> {
    let mut chapters: Vec<Chapter> = Vec::new();
    for piece in pieces {
        let html = sanitize::clean_fragment(&piece);
        if text_length(&html) < MIN_CHAPTER {
            if let Some(previous) = chapters.last_mut() {
                previous.html.push_str(&html);
                if previous.title.is_none() {
                    previous.title = first_heading(&previous.html);
                }
                continue;
            }
            if html.trim().is_empty() {
                continue;
            }
        }
        let id = format!("part-{:04}", chapters.len() + 1);
        chapters.push(Chapter {
            title: first_heading(&html),
            id,
            html,
        });
    }
    chapters
}

/// A fragment reference that points into a different chapter has to become a
/// `res:` reference, since a chapter is what the reading view loads.
fn link_fragments(chapters: &mut [Chapter]) {
    let mut owner: HashMap<String, usize> = HashMap::new();
    for (index, chapter) in chapters.iter().enumerate() {
        for id in ids_in(&chapter.html) {
            owner.entry(id).or_insert(index);
        }
    }
    let ids: Vec<String> = chapters.iter().map(|c| c.id.clone()).collect();
    for (index, chapter) in chapters.iter_mut().enumerate() {
        chapter.html = retarget(&chapter.html, index, &owner, &ids);
    }
}

fn ids_in(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("id=\"") {
        let after = &rest[at + 4..];
        match after.find('"') {
            Some(end) => {
                if end > 0 {
                    out.push(after[..end].to_string());
                }
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out
}

fn retarget(html: &str, index: usize, owner: &HashMap<String, usize>, ids: &[String]) -> String {
    const NEEDLE: &str = "href=\"#";
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find(NEEDLE) {
        let after = &rest[at + NEEDLE.len()..];
        let Some(end) = after.find('"') else { break };
        out.push_str(&rest[..at]);
        let fragment = &after[..end];
        match owner.get(fragment) {
            Some(other) if *other != index => match ids.get(*other) {
                Some(id) => out.push_str(&format!("href=\"res:{id}#{fragment}\"")),
                None => out.push_str(&format!("href=\"#{fragment}\"")),
            },
            _ => out.push_str(&format!("href=\"#{fragment}\"")),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn first_heading(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = ["<h1", "<h2", "<h3", "<h4", "<h5", "<h6"]
        .iter()
        .filter_map(|tag| lower.find(tag))
        .min()?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</h")?;
    let title = collapse(&strip_tags(&html[start..end]));
    (!title.is_empty()).then_some(title)
}

// ── metadata ─────────────────────────────────────────────────────────────────

fn metadata(head: &Header, source_name: &str) -> BookMeta {
    let title = head
        .exth_str(503)
        .or_else(|| head.full_name.clone())
        .map(|title| collapse(&title))
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| super::title_from_filename(source_name));

    let mut authors: Vec<String> = Vec::new();
    for author in head.exth_all(100) {
        let author = collapse(&author);
        if !author.is_empty() && !authors.contains(&author) {
            authors.push(author);
        }
    }

    let field = |kind: u32| {
        head.exth_str(kind)
            .map(|value| collapse(&value))
            .filter(|value| !value.is_empty())
    };

    BookMeta {
        title,
        authors,
        language: field(524).or_else(|| language_of(head.locale)),
        publisher: field(101),
        description: head
            .exth_str(103)
            .map(|value| collapse(&strip_tags(&value)))
            .filter(|value| !value.is_empty()),
        published: field(106),
        identifier: field(104).or_else(|| field(113)),
    }
}

/// The MOBI locale field holds a Windows locale identifier. Only its primary
/// language matters here: the dialect would narrow `en` to `en-GB`, and
/// hyphenation does not care. An identifier not in this list yields nothing
/// rather than a guess.
fn language_of(locale: u32) -> Option<String> {
    let code = match locale & 0xFF {
        0x01 => "ar",
        0x02 => "bg",
        0x03 => "ca",
        0x04 => "zh",
        0x05 => "cs",
        0x06 => "da",
        0x07 => "de",
        0x08 => "el",
        0x09 => "en",
        0x0A => "es",
        0x0B => "fi",
        0x0C => "fr",
        0x0D => "he",
        0x0E => "hu",
        0x0F => "is",
        0x10 => "it",
        0x11 => "ja",
        0x12 => "ko",
        0x13 => "nl",
        0x14 => "no",
        0x15 => "pl",
        0x16 => "pt",
        0x17 => "rm",
        0x18 => "ro",
        0x19 => "ru",
        0x1A => "hr",
        0x1B => "sk",
        0x1C => "sq",
        0x1D => "sv",
        0x1E => "th",
        0x1F => "tr",
        0x20 => "ur",
        0x21 => "id",
        0x22 => "uk",
        0x23 => "be",
        0x24 => "sl",
        0x25 => "et",
        0x26 => "lv",
        0x27 => "lt",
        0x29 => "fa",
        0x2A => "vi",
        0x2B => "hy",
        0x2D => "eu",
        0x2F => "mk",
        0x36 => "af",
        0x37 => "ka",
        0x38 => "fo",
        0x39 => "hi",
        0x3E => "ms",
        0x3F => "kk",
        0x41 => "sw",
        0x45 => "bn",
        0x46 => "pa",
        0x47 => "gu",
        0x49 => "ta",
        0x4A => "te",
        0x4B => "kn",
        0x4E => "mr",
        0x4F => "sa",
        0x56 => "gl",
        0x61 => "ne",
        0x62 => "fy",
        _ => return None,
    };
    Some(code.to_string())
}

// ── bytes and text ───────────────────────────────────────────────────────────

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let field: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(field))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let field: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(field))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PalmDB file assembled record by record, so nothing here depends on a
    /// binary we did not lay out ourselves.
    fn palm(records: &[Vec<u8>]) -> Vec<u8> {
        let count = records.len();
        let table = 78 + count * 8;
        let mut out = vec![0u8; table];
        out[0..8].copy_from_slice(b"testbook");
        out[60..68].copy_from_slice(b"BOOKMOBI");
        out[76..78].copy_from_slice(&(count as u16).to_be_bytes());
        let mut offset = table;
        for (i, record) in records.iter().enumerate() {
            out[78 + i * 8..78 + i * 8 + 4].copy_from_slice(&(offset as u32).to_be_bytes());
            offset += record.len();
        }
        for record in records {
            out.extend_from_slice(record);
        }
        out
    }

    #[derive(Clone)]
    struct Spec {
        compression: u16,
        encryption: u16,
        encoding: u32,
        file_version: u32,
        locale: u32,
        text_length: u32,
        record_count: u16,
        first_image: u32,
        fdst: u32,
        title: String,
        exth: Vec<(u32, Vec<u8>)>,
    }

    impl Default for Spec {
        fn default() -> Spec {
            Spec {
                compression: NO_COMPRESSION,
                encryption: 0,
                encoding: 65001,
                file_version: 6,
                locale: 0,
                text_length: 0,
                record_count: 0,
                first_image: 0,
                fdst: u32::MAX,
                title: "The Title In Record Zero".to_string(),
                exth: Vec::new(),
            }
        }
    }

    fn put_u16(out: &mut [u8], at: usize, value: u16) {
        out[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn put_u32(out: &mut [u8], at: usize, value: u32) {
        out[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    /// Record 0: PalmDOC header, a 232-byte MOBI header, the EXTH block, then
    /// the full name.
    fn record0(spec: &Spec) -> Vec<u8> {
        let mut out = vec![0u8; 16 + 232];
        put_u16(&mut out, 0, spec.compression);
        put_u32(&mut out, 4, spec.text_length);
        put_u16(&mut out, 8, spec.record_count);
        put_u16(&mut out, 10, 4096);
        put_u16(&mut out, 12, spec.encryption);
        out[16..20].copy_from_slice(b"MOBI");
        put_u32(&mut out, 20, 232);
        put_u32(&mut out, 24, 2);
        put_u32(&mut out, 28, spec.encoding);
        put_u32(&mut out, 36, spec.file_version);
        put_u32(&mut out, 80, spec.first_image);
        put_u32(&mut out, 92, spec.locale);
        put_u32(&mut out, 108, spec.first_image);
        put_u32(&mut out, 128, if spec.exth.is_empty() { 0 } else { 0x40 });
        put_u32(&mut out, 192, spec.fdst);

        if !spec.exth.is_empty() {
            let mut block = Vec::new();
            for (kind, value) in &spec.exth {
                block.extend_from_slice(&kind.to_be_bytes());
                block.extend_from_slice(&(value.len() as u32 + 8).to_be_bytes());
                block.extend_from_slice(value);
            }
            let length = block.len() as u32 + 12;
            out.extend_from_slice(b"EXTH");
            out.extend_from_slice(&length.to_be_bytes());
            out.extend_from_slice(&(spec.exth.len() as u32).to_be_bytes());
            out.extend_from_slice(&block);
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        }

        let at = out.len();
        out.extend_from_slice(spec.title.as_bytes());
        put_u32(&mut out, 84, at as u32);
        put_u32(&mut out, 88, spec.title.len() as u32);
        out.push(0);
        out
    }

    /// Split text into 4096-byte records, packed as the spec asks.
    fn text_records(text: &[u8], compression: u16) -> Vec<Vec<u8>> {
        text.chunks(4096)
            .map(|chunk| match compression {
                PALMDOC => pack_lz77(chunk),
                _ => chunk.to_vec(),
            })
            .collect()
    }

    fn mobi_file(mut spec: Spec, text: &[u8], resources: &[Vec<u8>]) -> Vec<u8> {
        let chunks = text_records(text, spec.compression);
        spec.text_length = text.len() as u32;
        spec.record_count = chunks.len() as u16;
        spec.first_image = if resources.is_empty() {
            0
        } else {
            1 + chunks.len() as u32
        };
        let mut records = vec![record0(&spec)];
        records.extend(chunks);
        records.extend(resources.iter().cloned());
        palm(&records)
    }

    /// A greedy PalmDOC LZ77 packer, written here so the decompressor is
    /// tested against something other than itself.
    fn pack_lz77(input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < input.len() {
            let mut best = (0usize, 0usize);
            for start in i.saturating_sub(2047)..i {
                let mut length = 0usize;
                while length < 10
                    && i + length < input.len()
                    && input[start + length] == input[i + length]
                {
                    length += 1;
                }
                if length >= 3 && length > best.0 {
                    best = (length, i - start);
                }
            }
            if best.0 >= 3 {
                let (length, distance) = best;
                let pair = ((distance as u16) << 3) | (length as u16 - 3);
                out.extend_from_slice(&(pair | 0x8000).to_be_bytes());
                i += length;
            } else {
                let byte = input[i];
                if (9..=0x7F).contains(&byte) {
                    out.push(byte);
                } else {
                    out.push(1);
                    out.push(byte);
                }
                i += 1;
            }
        }
        out
    }

    fn jpeg(fill: u8) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE0];
        out.extend_from_slice(&[fill; 40]);
        out
    }

    const PROSE: &str = "<p>Alice was beginning to get very tired of sitting by her sister \
        on the bank, and of having nothing to do: once or twice she had peeped into the book \
        her sister was reading, but it had no pictures or conversations in it.</p>";

    fn two_chapters() -> String {
        format!(
            "<html><head><title>ignored</title></head><body>\
             <h1>Down the Rabbit-Hole</h1>{PROSE}<mbp:pagebreak/>\
             <h1>The Pool of Tears</h1>{PROSE}</body></html>"
        )
    }

    #[test]
    fn an_uncompressed_book_reads_as_two_chapters() {
        let text = two_chapters();
        let bytes = mobi_file(Spec::default(), text.as_bytes(), &[]);
        let book = parse(&bytes, "wonderland.mobi").expect("parses");

        assert_eq!(book.format, Format::Mobi);
        assert_eq!(book.meta.title, "The Title In Record Zero");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(
            book.chapters[0].title.as_deref(),
            Some("Down the Rabbit-Hole")
        );
        assert_eq!(book.chapters[1].title.as_deref(), Some("The Pool of Tears"));
        assert!(book.chapters[0]
            .html
            .contains("beginning to get very tired"));
        assert!(!book.chapters[0].html.contains("ignored"));
        assert!(!book.is_empty());
        assert_eq!(book.toc.len(), 2);
        assert_eq!(book.toc[1].chapter, 1);
    }

    #[test]
    fn the_same_book_compressed_reads_the_same() {
        let text = two_chapters();
        let plain = parse(&mobi_file(Spec::default(), text.as_bytes(), &[]), "a.mobi")
            .expect("plain parses");
        let packed = parse(
            &mobi_file(
                Spec {
                    compression: PALMDOC,
                    ..Spec::default()
                },
                text.as_bytes(),
                &[],
            ),
            "a.mobi",
        )
        .expect("packed parses");

        assert_eq!(plain.chapters.len(), packed.chapters.len());
        for (a, b) in plain.chapters.iter().zip(&packed.chapters) {
            assert_eq!(a.html, b.html);
        }
    }

    #[test]
    fn lz77_round_trips_prose_across_record_boundaries() {
        let text = PROSE.repeat(60);
        let source = text.as_bytes();
        let mut out = Vec::new();
        for chunk in source.chunks(4096) {
            unpack_lz77(&pack_lz77(chunk), &mut out, MAX_RECORD_TEXT);
        }
        assert!(source.len() > 4096, "the fixture spans several records");
        assert_eq!(out, source);
    }

    #[test]
    fn lz77_handles_every_literal_form() {
        let source: Vec<u8> = (0u8..=255).collect();
        let mut out = Vec::new();
        unpack_lz77(&pack_lz77(&source), &mut out, MAX_RECORD_TEXT);
        assert_eq!(out, source);
    }

    #[test]
    fn a_book_with_no_page_breaks_divides_at_its_headings() {
        let text = format!(
            "<html><body><h2>One</h2>{PROSE}<h2>Two</h2>{PROSE}<h2>Three</h2>{PROSE}</body></html>"
        );
        let book =
            parse(&mobi_file(Spec::default(), text.as_bytes(), &[]), "x.mobi").expect("parses");
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(book.chapters[2].title.as_deref(), Some("Three"));
    }

    #[test]
    fn an_encrypted_book_is_copy_protected_not_damaged() {
        let bytes = mobi_file(
            Spec {
                encryption: 2,
                ..Spec::default()
            },
            two_chapters().as_bytes(),
            &[],
        );
        assert!(matches!(parse(&bytes, "locked.mobi"), Err(Error::Drm)));
    }

    #[test]
    fn huffman_packing_is_declined_rather_than_guessed_at() {
        let mut bytes = mobi_file(Spec::default(), two_chapters().as_bytes(), &[]);
        // The compression field is the first thing in record 0.
        let record0 = be_u32(&bytes, 78).expect("record 0 offset") as usize;
        bytes[record0..record0 + 2].copy_from_slice(&HUFF_CDIC.to_be_bytes());
        assert!(matches!(
            parse(&bytes, "huff.mobi"),
            Err(Error::Unsupported("Mobipocket"))
        ));
    }

    #[test]
    fn exth_supplies_the_bibliography() {
        let spec = Spec {
            locale: 0x0409,
            exth: vec![
                (100, b"Lewis Carroll".to_vec()),
                (100, b"John Tenniel".to_vec()),
                (101, b"Macmillan".to_vec()),
                (103, b"<p>A girl falls  down a hole.</p>".to_vec()),
                (104, b"978-0000000000".to_vec()),
                (106, b"1865-11-26".to_vec()),
                (503, b"Alice's Adventures in Wonderland".to_vec()),
            ],
            ..Spec::default()
        };
        let book = parse(
            &mobi_file(spec, two_chapters().as_bytes(), &[]),
            "ignored.mobi",
        )
        .expect("parses");

        assert_eq!(book.meta.title, "Alice's Adventures in Wonderland");
        assert_eq!(
            book.meta.authors,
            vec!["Lewis Carroll".to_string(), "John Tenniel".to_string()]
        );
        assert_eq!(book.meta.publisher.as_deref(), Some("Macmillan"));
        assert_eq!(
            book.meta.description.as_deref(),
            Some("A girl falls down a hole.")
        );
        assert_eq!(book.meta.published.as_deref(), Some("1865-11-26"));
        assert_eq!(book.meta.identifier.as_deref(), Some("978-0000000000"));
        assert_eq!(book.meta.language.as_deref(), Some("en"));
    }

    #[test]
    fn a_missing_title_falls_back_to_the_filename() {
        let spec = Spec {
            title: String::new(),
            ..Spec::default()
        };
        let book = parse(
            &mobi_file(spec, two_chapters().as_bytes(), &[]),
            "war_and_peace.mobi",
        )
        .expect("parses");
        assert_eq!(book.meta.title, "war and peace");
        assert!(book.meta.authors.is_empty());
        assert!(book.meta.language.is_none());
    }

    #[test]
    fn recindex_becomes_a_resource_reference() {
        let text = format!(
            "<html><body><h1>Plates</h1>{PROSE}<img recindex=00001 width=\"90\"/>\
             <img recindex=\"00002\"/><img recindex=\"00009\"/></body></html>"
        );
        let spec = Spec {
            exth: vec![(201, 1u32.to_be_bytes().to_vec())],
            ..Spec::default()
        };
        let book = parse(
            &mobi_file(spec, text.as_bytes(), &[jpeg(0x11), jpeg(0x22)]),
            "plates.mobi",
        )
        .expect("parses");

        assert_eq!(book.resources.len(), 2);
        assert_eq!(book.resources[0].name, "image-00001.jpg");
        assert_eq!(book.resources[0].mime, "image/jpeg");
        let html = &book.chapters[0].html;
        assert!(html.contains(r#"src="res:image-00001.jpg""#), "{html}");
        assert!(html.contains(r#"src="res:image-00002.jpg""#));
        assert!(!html.contains("recindex"));
        assert!(!html.contains("image-00009"), "an absent plate is dropped");

        // EXTH 201 counts from the first resource record, so 1 is the second.
        let cover = book.cover.expect("a cover");
        assert_eq!(cover.name, "image-00002.jpg");
        assert_eq!(cover.data, jpeg(0x22));
    }

    #[test]
    fn filepos_links_become_fragments_or_chapter_references() {
        let head = "<html><body><h1>Contents</h1><p>see ";
        let link_at = |target: usize| format!("<a filepos={target:010}>there</a>");
        // Build the text once to learn the offsets, then again with them.
        let tail_one = format!("{PROSE}<mbp:pagebreak/><h1>Second</h1>");
        let probe = format!("{head}{}</p>{tail_one}", link_at(0));
        let near = probe.find("<p>Alice").expect("prose in the probe");
        let far = probe.find("<h1>Second").expect("second heading");
        let text = format!(
            "{head}{}{}</p>{tail_one}{PROSE}",
            link_at(near),
            link_at(far)
        );
        // The two extra links shift every later offset, so rebuild honestly.
        let near = text.find("<p>Alice").expect("prose");
        let far = text.find("<h1>Second").expect("heading");
        let text = format!(
            "{head}{}{}</p>{tail_one}{PROSE}",
            link_at(near),
            link_at(far)
        );

        let book =
            parse(&mobi_file(Spec::default(), text.as_bytes(), &[]), "l.mobi").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        let first = &book.chapters[0].html;
        assert!(first.contains(&format!(r##"href="#fp{near}""##)), "{first}");
        assert!(
            first.contains(&format!(r#"href="res:part-0002#fp{far}""#)),
            "{first}"
        );
        assert!(first.contains(&format!(r#"id="fp{near}""#)));
        assert!(book.chapters[1].html.contains(&format!(r#"id="fp{far}""#)));
        assert!(!first.contains("filepos"));
    }

    #[test]
    fn windows_1252_text_decodes_as_the_header_says() {
        let body = format!(
            "<html><body><h1>Café</h1><p>{}</p></body></html>",
            "naïve ".repeat(12)
        );
        let (text, _, unmappable) = encoding_rs::WINDOWS_1252.encode(&body);
        assert!(!unmappable, "the fixture is representable in windows-1252");
        let spec = Spec {
            encoding: 1252,
            ..Spec::default()
        };
        let book = parse(&mobi_file(spec, &text, &[]), "cafe.mobi").expect("parses");
        assert_eq!(book.chapters[0].title.as_deref(), Some("Café"));
        assert!(book.chapters[0].html.contains("naïve"));
    }

    #[test]
    fn chapters_carry_no_scripts_styles_or_outward_references() {
        let text = format!(
            "<html><body><h1>One</h1><p onclick=\"steal()\" style=\"color:red\">{PROSE}</p>\
             <script>alert(1)</script><style>p{{color:red}}</style>\
             <a href=\"https://tracker.example/x\">out</a>\
             <img src=\"https://tracker.example/pixel.gif\"/></body></html>"
        );
        let book =
            parse(&mobi_file(Spec::default(), text.as_bytes(), &[]), "x.mobi").expect("parses");
        let html = &book.chapters[0].html;
        for banned in [
            "<script", "<style", "style=", "onclick", "https://", "alert",
        ] {
            assert!(!html.contains(banned), "{banned} survived in {html}");
        }
        assert!(html.contains("out"), "the anchor text stays");
    }

    // ── AZW3 / KF8 ──────────────────────────────────────────────────────────

    fn kf8_part(title: &str) -> String {
        format!(
            "<html><head><title>{title}</title></head><body><h1>{title}</h1>{PROSE}</body></html>"
        )
    }

    /// A dual-format file: a MOBI 6 section, a BOUNDARY marker, then a KF8
    /// section with its own record 0.
    fn dual_file(kf8_text: &str, mobi6_text: &str, resources: &[Vec<u8>]) -> Vec<u8> {
        let mobi6_chunks = text_records(mobi6_text.as_bytes(), NO_COMPRESSION);
        let kf8_chunks = text_records(kf8_text.as_bytes(), NO_COMPRESSION);

        let boundary = 1 + mobi6_chunks.len();
        let kf8_base = boundary + 1;
        let head = Spec {
            text_length: mobi6_text.len() as u32,
            record_count: mobi6_chunks.len() as u16,
            title: "Dual Format".to_string(),
            exth: vec![(121, (kf8_base as u32).to_be_bytes().to_vec())],
            ..Spec::default()
        };

        let kf8 = Spec {
            file_version: 8,
            text_length: kf8_text.len() as u32,
            record_count: kf8_chunks.len() as u16,
            first_image: if resources.is_empty() {
                0
            } else {
                (1 + kf8_chunks.len()) as u32
            },
            title: "Dual Format".to_string(),
            exth: vec![(100, b"A Kindle Author".to_vec())],
            ..Spec::default()
        };

        let mut records = vec![record0(&head)];
        records.extend(mobi6_chunks);
        records.push(b"BOUNDARY".to_vec());
        records.push(record0(&kf8));
        records.extend(kf8_chunks);
        records.extend(resources.iter().cloned());
        palm(&records)
    }

    #[test]
    fn a_dual_format_file_is_read_from_its_kindle_section() {
        let kf8 = format!("{}{}", kf8_part("Kindle One"), kf8_part("Kindle Two"));
        let mobi6 = format!("<html><body><h1>Old Section</h1>{PROSE}</body></html>");
        let book = parse(&dual_file(&kf8, &mobi6, &[]), "dual.azw3").expect("parses");

        assert_eq!(book.format, Format::Azw3);
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("Kindle One"));
        assert_eq!(book.chapters[1].title.as_deref(), Some("Kindle Two"));
        assert_eq!(book.meta.authors, vec!["A Kindle Author".to_string()]);
        for chapter in &book.chapters {
            assert!(!chapter.html.contains("Old Section"));
            assert!(!chapter.html.contains("<title"));
        }
    }

    #[test]
    fn a_kindle_section_that_will_not_parse_falls_back_to_mobi_6() {
        // Compression 3 is not a scheme, so the KF8 text cannot be unpacked.
        let kf8 = kf8_part("Kindle One");
        let mobi6 = format!("<html><body><h1>Old Section</h1>{PROSE}</body></html>");
        let mut bytes = dual_file(&kf8, &mobi6, &[]);
        let kf8_record = be_u32(&bytes, 78 + 8 * 3).expect("kf8 record offset") as usize;
        bytes[kf8_record..kf8_record + 2].copy_from_slice(&3u16.to_be_bytes());

        let book = parse(&bytes, "dual.azw3").expect("falls back");
        assert_eq!(book.format, Format::Azw3);
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.chapters[0].title.as_deref(), Some("Old Section"));
    }

    #[test]
    fn kindle_embed_references_resolve_to_resources() {
        let kf8 = format!(
            "<html><body><h1>Plates</h1>{PROSE}\
             <img src=\"kindle:embed:0001?mime=image/jpeg\"/>\
             <img src=\"kindle:embed:000A\"/>\
             <a href=\"part0009.xhtml\">elsewhere</a></body></html>"
        );
        let mobi6 = format!("<html><body><h1>Old</h1>{PROSE}</body></html>");
        let book = parse(&dual_file(&kf8, &mobi6, &[jpeg(0x33)]), "embed.azw3").expect("parses");

        let html = &book.chapters[0].html;
        assert_eq!(book.resources.len(), 1);
        assert!(html.contains(r#"src="res:image-00001.jpg""#), "{html}");
        assert!(!html.contains("kindle:embed"));
        assert!(!html.contains("part0009"));
        assert!(html.contains("elsewhere"), "the anchor text stays");
    }

    #[test]
    fn an_encrypted_kindle_section_is_copy_protected() {
        let kf8 = kf8_part("Kindle One");
        let mobi6 = format!("<html><body><h1>Old</h1>{PROSE}</body></html>");
        let mut bytes = dual_file(&kf8, &mobi6, &[]);
        let kf8_record = be_u32(&bytes, 78 + 8 * 3).expect("kf8 record offset") as usize;
        bytes[kf8_record + 12..kf8_record + 14].copy_from_slice(&1u16.to_be_bytes());
        assert!(matches!(parse(&bytes, "locked.azw3"), Err(Error::Drm)));
    }

    // ── malformed input ─────────────────────────────────────────────────────

    #[test]
    fn truncated_and_nonsense_files_return_errors_rather_than_panicking() {
        let good = mobi_file(Spec::default(), two_chapters().as_bytes(), &[jpeg(0x44)]);
        for cut in [0, 1, 40, 78, 79, 100, 200, 260, 300, good.len() - 1] {
            let _ = parse(&good[..cut.min(good.len())], "cut.mobi");
        }
        for bytes in [
            b"".as_slice(),
            b"BOOKMOBI",
            &[0u8; 78],
            &[0xFFu8; 512],
            &vec![0u8; 4096],
        ] {
            let _ = parse(bytes, "junk.mobi");
        }
        assert!(parse(b"", "empty.mobi").is_err());
    }

    #[test]
    fn a_record_table_pointing_outside_the_file_is_survivable() {
        let mut bytes = mobi_file(Spec::default(), two_chapters().as_bytes(), &[]);
        put_u32(&mut bytes, 78 + 8, 0xFFFF_FFFF);
        let _ = parse(&bytes, "wild.mobi");

        let mut bytes = mobi_file(Spec::default(), two_chapters().as_bytes(), &[]);
        put_u16(&mut bytes, 76, 4096);
        assert!(parse(&bytes, "wild.mobi").is_err());
    }

    #[test]
    fn a_book_with_no_text_records_is_an_error_not_an_empty_book() {
        let bytes = mobi_file(Spec::default(), b"", &[]);
        assert!(parse(&bytes, "hollow.mobi").is_err());
    }

    #[test]
    fn a_palmdoc_file_without_a_mobi_header_still_reads() {
        let text = format!("<html><body><h1>Old Palm</h1>{PROSE}</body></html>");
        let chunks = text_records(text.as_bytes(), NO_COMPRESSION);
        let mut head = vec![0u8; 16];
        put_u16(&mut head, 0, NO_COMPRESSION);
        put_u32(&mut head, 4, text.len() as u32);
        put_u16(&mut head, 8, chunks.len() as u16);
        put_u16(&mut head, 10, 4096);
        let mut records = vec![head];
        records.extend(chunks);

        let book = parse(&palm(&records), "notes.prc").expect("parses");
        assert_eq!(book.meta.title, "notes");
        assert!(book.chapters[0].html.contains("Old Palm"));
    }

    #[test]
    fn a_wild_back_reference_does_not_run_away() {
        // 0x80 0x08: distance 1, length 3, with nothing yet in the buffer.
        let mut out = Vec::new();
        unpack_lz77(&[0x80, 0x08], &mut out, MAX_RECORD_TEXT);
        assert!(out.is_empty());

        // Distance 1, length 10, run off the single byte already emitted.
        let mut out = Vec::new();
        unpack_lz77(&[b'a', 0x80, 0x0F], &mut out, MAX_RECORD_TEXT);
        assert_eq!(out, b"aaaaaaaaaaa");
    }

    #[test]
    fn trailing_entries_are_taken_off_the_end_of_a_record() {
        let head = Header {
            compression: NO_COMPRESSION,
            text_length: 0,
            record_count: 0,
            record_size: 4096,
            encryption: 0,
            encoding: encoding_rs::UTF_8,
            file_version: 6,
            first_image: 0,
            first_non_book: 0,
            locale: 0,
            // One trailing entry, plus the multibyte-overlap byte.
            extra_flags: 0b11,
            fdst: 0,
            full_name: None,
            exth: Vec::new(),
        };
        // "text", then an overlap byte whose low bits say it is one byte long,
        // then a two-byte trailing entry ending in its own stop-bit size.
        let record = [b't', b'e', b'x', b't', 0x00, 0x00, 0x82];
        assert_eq!(head.trim_trailers(&record), b"text");
    }
}
