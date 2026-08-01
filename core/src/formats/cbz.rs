//! Comic archive parsing.
//!
//! A CBZ is a zip of images in name order and nothing else: no metadata, no
//! spine, no prose. Each image becomes one chapter carrying one `<img>`, so a
//! page turn in the reading view is a page turn in the comic, and everything
//! downstream — progress, bookmarks, the page list — works unchanged.
//!
//! See the contract in [`super`] — it is binding, not advisory.

use std::cmp::Ordering;
use std::io::{Cursor, Read};

use crate::model::{BookMeta, Chapter, Format, ParsedBook, Resource, TocEntry};
use crate::{Error, Result};

const FORMAT: &str = "Comic archive";

/// Largest single page we will pull out of an archive. A comic page is a few
/// megabytes; anything past this is not a page, and the archive's own size
/// field is not to be trusted with an allocation.
const MAX_PAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Longest resource name we keep from a member's own filename.
const MAX_NAME_CHARS: usize = 64;

/// What a desktop leaves behind in a zip. None of it is a page, and none of it
/// says anything about what the archive holds.
const LITTER: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// Extensions a comic page arrives as, with what to call them. AVIF and JXL are
/// here because new scanners write them; the reading view hands them to the
/// system decoder like any other image.
const IMAGE_TYPES: [(&str, &str); 11] = [
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("jpe", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("avif", "image/avif"),
    ("jxl", "image/jxl"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
];

/// Parse a Comic archive file into the normalised model.
///
/// `source_name` is the original filename or the last path segment of the URL;
/// use it only as a fallback title.
pub fn parse(bytes: &[u8], source_name: &str) -> Result<ParsedBook> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| Error::malformed(FORMAT, "its archive could not be opened"))?;

    let mut members: Vec<String> = zip
        .file_names()
        .filter(|name| is_page(name))
        .map(str::to_owned)
        .collect();
    // The archive's own order means nothing; the filenames are the page
    // numbers. The raw comparison is only a tiebreak, so the order is total.
    members.sort_by(|a, b| natural_cmp(a, b).then_with(|| a.cmp(b)));

    let mut chapters = Vec::with_capacity(members.len());
    let mut toc = Vec::with_capacity(members.len());
    let mut resources = Vec::with_capacity(members.len());
    for member in &members {
        // An unreadable member is one missing page, not a failed comic.
        let Some(data) = read_member(&mut zip, member) else {
            continue;
        };
        let page = chapters.len() + 1;
        let name = resource_name(member, page);
        chapters.push(Chapter {
            id: format!("p{page}"),
            title: Some(format!("Page {page}")),
            html: format!("<img src=\"res:{name}\">"),
        });
        toc.push(TocEntry {
            title: format!("Page {page}"),
            chapter: chapters.len() - 1,
            anchor: None,
            children: Vec::new(),
        });
        resources.push(Resource {
            name,
            mime: mime_of(member).to_string(),
            data,
        });
    }

    if chapters.is_empty() {
        return Err(Error::malformed(FORMAT, "it contains no pages"));
    }

    Ok(ParsedBook {
        meta: BookMeta {
            title: super::title_from_filename(source_name),
            ..BookMeta::default()
        },
        format: Format::Cbz,
        chapters,
        toc,
        cover: resources.first().cloned(),
        resources,
    })
}

/// A member that counts towards deciding what the archive is: a real file, not
/// a directory entry and not the litter a desktop leaves in a zip.
pub(crate) fn is_counted(name: &str) -> bool {
    if name.ends_with('/') || name.ends_with('\\') {
        return false;
    }
    if name.starts_with("__MACOSX/") || name.contains("/__MACOSX/") {
        return false;
    }
    let base = basename(name);
    if base.is_empty() || base.starts_with("._") {
        return false;
    }
    !LITTER.iter().any(|junk| base.eq_ignore_ascii_case(junk))
}

/// A member that is one page of the comic.
pub(crate) fn is_page(name: &str) -> bool {
    is_counted(name) && image_type(name).is_some()
}

fn read_member(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let file = zip.by_name(name).ok()?;
    if file.size() > MAX_PAGE_BYTES {
        return None;
    }
    let mut data = Vec::new();
    file.take(MAX_PAGE_BYTES).read_to_end(&mut data).ok()?;
    (!data.is_empty()).then_some(data)
}

/// A name safe to put in `src="res:…"` and unique within the book.
///
/// Member names can hold anything a filesystem allows — spaces, quotes, any
/// script — so everything outside a conservative set becomes an underscore, and
/// the page number in front makes the result unique whatever collides.
fn resource_name(member: &str, page: usize) -> String {
    let mut tail: String = basename(member)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Every character above is ASCII, so this cannot split one.
    tail.truncate(MAX_NAME_CHARS);
    if tail.trim_matches(['.', '_', '-']).is_empty() {
        tail = "page".to_string();
    }
    format!("{page:04}-{tail}")
}

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn image_type(name: &str) -> Option<&'static str> {
    let (stem, ext) = basename(name).rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    let ext = ext.to_ascii_lowercase();
    IMAGE_TYPES
        .iter()
        .find(|(candidate, _)| *candidate == ext)
        .map(|(_, mime)| *mime)
}

fn mime_of(name: &str) -> &'static str {
    image_type(name).unwrap_or("image/jpeg")
}

/// Compare member names the way a reader numbers pages: runs of digits compare
/// as numbers, everything else compares as folded text. So `page2` precedes
/// `page10`, which plain sorting gets backwards.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.is_empty().cmp(&b.is_empty()).reverse();
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (left, rest_a) = split_digits(a);
            let (right, rest_b) = split_digits(b);
            match compare_numbers(left, right) {
                Ordering::Equal => (a, b) = (rest_a, rest_b),
                other => return other,
            }
        } else {
            match x.to_lowercase().cmp(y.to_lowercase()) {
                Ordering::Equal => {
                    a = &a[x.len_utf8()..];
                    b = &b[y.len_utf8()..];
                }
                other => return other,
            }
        }
    }
}

fn split_digits(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text.split_at(end)
}

/// Compare two runs of digits as numbers without parsing them: a scanner is
/// perfectly capable of writing a forty-digit page number.
fn compare_numbers(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A comic built member by member, so the tests depend on no file we did
    /// not write here.
    fn cbz_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in members {
            writer.start_file(*name, options).expect("member starts");
            writer.write_all(data).expect("member writes");
        }
        writer.finish().expect("archive finishes").into_inner()
    }

    fn png(marker: u8) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.push(marker);
        out
    }

    fn pages(count: usize) -> Vec<(String, Vec<u8>)> {
        (1..=count)
            .map(|n| (format!("page{n}.png"), png(n as u8)))
            .collect()
    }

    fn archive(owned: &[(String, Vec<u8>)]) -> Vec<u8> {
        let borrowed: Vec<(&str, &[u8])> = owned
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        cbz_of(&borrowed)
    }

    #[test]
    fn every_image_becomes_one_page() {
        let bytes = archive(&pages(3));
        let book = parse(&bytes, "Krazy Kat 01.cbz").expect("parses");

        assert_eq!(book.format, Format::Cbz);
        assert_eq!(book.meta.title, "Krazy Kat 01");
        assert!(book.meta.authors.is_empty());
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(book.resources.len(), 3);
        assert_eq!(book.toc.len(), 3);
        assert_eq!(book.toc[2].chapter, 2);
        assert!(!book.is_empty(), "a comic has pages, not prose");

        for (index, chapter) in book.chapters.iter().enumerate() {
            let name = &book.resources[index].name;
            assert_eq!(chapter.html, format!("<img src=\"res:{name}\">"));
            assert_eq!(
                chapter.title.as_deref(),
                Some(&*format!("Page {}", index + 1))
            );
            assert_eq!(book.resources[index].data, png(index as u8 + 1));
            assert_eq!(book.resources[index].mime, "image/png");
        }
    }

    #[test]
    fn the_cover_is_the_first_image() {
        let bytes = archive(&pages(2));
        let book = parse(&bytes, "comic.cbz").expect("parses");
        let cover = book.cover.expect("a comic has a cover");
        assert_eq!(cover.data, png(1));
        assert_eq!(cover.mime, "image/png");
    }

    #[test]
    fn pages_are_read_in_natural_order_not_alphabetical() {
        let mut members = Vec::new();
        for n in [10usize, 2, 1, 20, 3] {
            members.push((format!("p{n}.png"), png(n as u8)));
        }
        let book = parse(&archive(&members), "comic.cbz").expect("parses");
        let order: Vec<u8> = book.resources.iter().map(|r| r.data[8]).collect();
        assert_eq!(order, vec![1, 2, 3, 10, 20]);
    }

    #[test]
    fn natural_order_handles_padding_folders_and_case() {
        let ordered = [
            "ch01/001.jpg",
            "ch01/2.jpg",
            "ch01/010.jpg",
            "ch2/1.jpg",
            "ch10/1.jpg",
            "Ch10/2.jpg",
        ];
        for pair in ordered.windows(2) {
            assert_eq!(
                natural_cmp(pair[0], pair[1]).then_with(|| pair[0].cmp(pair[1])),
                Ordering::Less,
                "{:?} should precede {:?}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(natural_cmp("a1b", "a1b"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "ab"), Ordering::Less);
        assert_eq!(natural_cmp("a2", "a10"), Ordering::Less);
        assert_eq!(natural_cmp("2", "10"), Ordering::Less);
    }

    #[test]
    fn desktop_litter_and_stray_files_are_not_pages() {
        let bytes = cbz_of(&[
            ("__MACOSX/._001.png", b"junk" as &[u8]),
            ("001.png", &png(1)),
            (".DS_Store", b"junk"),
            ("ComicInfo.xml", b"<ComicInfo/>"),
            ("Thumbs.db", b"junk"),
            ("002.png", &png(2)),
        ]);
        let book = parse(&bytes, "comic.cbz").expect("parses");
        assert_eq!(book.chapters.len(), 2);
        assert!(book
            .resources
            .iter()
            .all(|r| r.data.starts_with(b"\x89PNG")));
    }

    #[test]
    fn resource_names_are_safe_and_unique() {
        let bytes = cbz_of(&[
            ("a/page \"one\".jpg", b"\xFF\xD8\xFFone" as &[u8]),
            ("b/page \"one\".jpg", b"\xFF\xD8\xFFtwo"),
            ("c/\u{9ad8}.png", b"\x89PNGx"),
        ]);
        let book = parse(&bytes, "comic.cbz").expect("parses");
        let names: Vec<&str> = book.resources.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names.len(), 3);
        for name in &names {
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
                "{name} is not safe in an attribute"
            );
        }
        assert_ne!(
            names[0], names[1],
            "two members named alike must not collide"
        );
        for (chapter, name) in book.chapters.iter().zip(&names) {
            assert!(chapter.html.contains(&format!("res:{name}")));
        }
    }

    #[test]
    fn an_archive_with_no_images_is_not_a_comic() {
        let bytes = cbz_of(&[("readme.txt", b"nothing to see" as &[u8])]);
        assert!(matches!(
            parse(&bytes, "comic.cbz"),
            Err(Error::Malformed { .. })
        ));
    }

    #[test]
    fn a_damaged_archive_is_an_error_not_a_panic() {
        let bytes = archive(&pages(2));
        assert!(matches!(
            parse(&bytes[..12], "comic.cbz"),
            Err(Error::Malformed { .. })
        ));
        assert!(matches!(
            parse(b"not a zip at all", "comic.cbz"),
            Err(Error::Malformed { .. })
        ));
        assert!(matches!(
            parse(b"", "comic.cbz"),
            Err(Error::Malformed { .. })
        ));
    }

    #[test]
    fn an_empty_member_is_skipped_rather_than_stored() {
        let bytes = cbz_of(&[("001.png", b"" as &[u8]), ("002.png", b"\x89PNGtwo")]);
        let book = parse(&bytes, "comic.cbz").expect("parses");
        assert_eq!(book.chapters.len(), 1);
        assert_eq!(book.chapters[0].id, "p1", "page numbers close the gap");
    }

    #[test]
    fn a_page_is_recognised_by_its_extension_in_any_case() {
        assert!(is_page("001.JPG"));
        assert!(is_page("dir/002.WebP"));
        assert!(!is_page("dir/"));
        assert!(!is_page("notes.txt"));
        assert!(!is_page(".jpg"));
        assert_eq!(mime_of("a.JPEG"), "image/jpeg");
        assert_eq!(mime_of("a.gif"), "image/gif");
    }
}
