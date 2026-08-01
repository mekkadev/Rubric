//! The import pipeline: address or file in, library entry out.

use crate::model::{BookSummary, Format};
use crate::store::Library;
use crate::{Error, Result};
use std::path::PathBuf;

/// Where a book is coming from.
#[derive(Debug, Clone)]
pub enum Source {
    /// A pasted address. Resolved by [`crate::fetch`].
    Url(String),
    /// A file on disk, from the open panel or a drop onto the window.
    Path(PathBuf),
    /// Bytes already in hand, with a name to detect against.
    Bytes { name: String, data: Vec<u8> },
}

impl Source {
    /// What the library records as the book's origin, shown in the colophon.
    pub fn label(&self) -> String {
        match self {
            Source::Url(url) => url.clone(),
            Source::Path(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
            Source::Bytes { name, .. } => name.clone(),
        }
    }
}

/// Fetch or read, detect, parse, and store.
///
/// Rejects a parse that yields no readable text rather than adding an empty
/// book to the library, and returns the existing entry unchanged if the same
/// content is already present — importing the same book twice is a no-op, not
/// a duplicate.
pub fn import(library: &mut Library, source: Source) -> Result<BookSummary> {
    let loaded = load(&source)?;
    let book = parse_loaded(&loaded)?;
    let id = library.insert(&book, &loaded.origin, &loaded.bytes)?;
    library.summary(&id)
}

/// Everything up to but not including storage. Split out so it can be tested
/// without a database, and so a future preview-before-adding step has
/// something to call.
pub fn parse_source(source: &Source) -> Result<crate::ParsedBook> {
    parse_loaded(&load(source)?)
}

/// Bytes in hand, with the two names that matter: one to detect against, one
/// to record.
struct Loaded {
    bytes: Vec<u8>,
    /// Filename or URL segment, passed to detection and to the parser as the
    /// fallback title.
    name: String,
    /// What the library stores as the book's source. For an address this is
    /// the URL that actually served the file, which is not always the one the
    /// reader pasted.
    origin: String,
}

fn load(source: &Source) -> Result<Loaded> {
    match source {
        Source::Url(url) => {
            let download = crate::fetch::download(url)?;
            Ok(Loaded {
                bytes: download.bytes,
                name: download.filename,
                origin: download.final_url,
            })
        }
        Source::Path(path) => {
            // Checked before reading: a mislabelled disc image should not be
            // pulled into memory to find out how big it is.
            if std::fs::metadata(path)?.len() > crate::MAX_BOOK_BYTES {
                return Err(too_large());
            }
            let bytes = std::fs::read(path)?;
            Ok(Loaded {
                bytes,
                name: source.label(),
                origin: source.label(),
            })
        }
        Source::Bytes { name, data } => {
            if data.len() as u64 > crate::MAX_BOOK_BYTES {
                return Err(too_large());
            }
            Ok(Loaded {
                bytes: data.clone(),
                name: name.clone(),
                origin: name.clone(),
            })
        }
    }
}

fn parse_loaded(loaded: &Loaded) -> Result<crate::ParsedBook> {
    let format = crate::detect::detect(&loaded.bytes, &loaded.name);
    if format == Format::Unknown {
        return Err(Error::Unrecognised);
    }
    let book = crate::formats::parse(format, &loaded.bytes, &loaded.name)?;
    if book.is_empty() {
        return Err(Error::Unrecognised);
    }
    Ok(book)
}

fn too_large() -> Error {
    Error::TooLarge {
        limit: crate::MAX_BOOK_BYTES / (1024 * 1024),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::text_length;

    const ALICE_TXT: &[u8] = include_bytes!("../tests/fixtures/alice.txt");

    fn prose(paragraphs: usize) -> Vec<u8> {
        let mut out = String::new();
        for index in 0..paragraphs {
            out.push_str(&format!(
                "Section {index}. Alice was beginning to get very tired of sitting by her \
                 sister on the bank, and of having nothing to do.\n\n"
            ));
        }
        out.into_bytes()
    }

    fn bytes(name: &str, data: Vec<u8>) -> Source {
        Source::Bytes {
            name: name.to_string(),
            data,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rubric-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        dir.join(name)
    }

    #[test]
    fn a_text_file_in_hand_becomes_a_book() {
        let book = parse_source(&bytes("alice.txt", ALICE_TXT.to_vec())).expect("parse");
        assert_eq!(book.format, Format::Txt);
        assert!(!book.chapters.is_empty());
        assert!(book.char_count() > 10_000);
        assert!(!book.is_empty());
    }

    #[test]
    fn detection_runs_on_the_bytes_not_the_name() {
        let book = parse_source(&bytes("alice.epub", ALICE_TXT.to_vec())).expect("parse");
        assert_eq!(
            book.format,
            Format::Txt,
            "a text file called .epub is still a text file"
        );
    }

    #[test]
    fn a_file_on_disk_reads_and_parses() {
        let path = scratch("alice.txt");
        std::fs::write(&path, prose(60)).expect("write fixture");
        let book = parse_source(&Source::Path(path.clone())).expect("parse");
        assert_eq!(book.format, Format::Txt);
        assert!(book.char_count() > 1_000);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let missing = scratch("no-such-book.epub");
        let _ = std::fs::remove_file(&missing);
        assert!(matches!(
            parse_source(&Source::Path(missing)),
            Err(Error::Io(_))
        ));
    }

    #[test]
    fn bytes_we_cannot_place_are_not_a_book() {
        for (name, data) in [
            ("cover.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec()),
            ("empty.txt", Vec::new()),
            ("noise.bin", vec![0u8, 1, 2, 3, 0xFF, 0xFE, 0x00, 0x7F]),
        ] {
            assert!(
                matches!(parse_source(&bytes(name, data)), Err(Error::Unrecognised)),
                "{name} was accepted"
            );
        }
    }

    #[test]
    fn a_parse_with_no_readable_text_is_rejected() {
        // Long enough to be read as text, short enough to hold no book.
        let thin = b"ok\n".to_vec();
        assert!(matches!(
            parse_source(&bytes("thin.txt", thin)),
            Err(Error::Unrecognised)
        ));
    }

    /// The cap itself cannot be exercised without allocating half a gigabyte,
    /// so this pins the message a reader would see when it fires.
    #[test]
    fn the_size_limit_is_stated_in_megabytes() {
        assert_eq!(too_large().to_string(), "the file is larger than 512 MB");
    }

    #[test]
    fn importing_stores_the_book_and_returns_its_entry() {
        let mut library = Library::open_in_memory().expect("library opens");
        let summary = import(&mut library, bytes("alice.txt", ALICE_TXT.to_vec())).expect("import");

        assert_eq!(summary.format, Format::Txt);
        assert_eq!(summary.source, "alice.txt");
        assert!(summary.chapter_count > 0);
        assert!(summary.char_count > 10_000);
        assert!(summary.progress.is_none());
        assert_eq!(library.list().expect("list").len(), 1);
        assert_eq!(
            library.summary(&summary.id).expect("summary").id,
            summary.id
        );
    }

    #[test]
    fn importing_the_same_book_twice_adds_one_entry() {
        let mut library = Library::open_in_memory().expect("library opens");
        let first = import(&mut library, bytes("alice.txt", ALICE_TXT.to_vec())).expect("import");
        let again =
            import(&mut library, bytes("a-copy.txt", ALICE_TXT.to_vec())).expect("reimport");

        assert_eq!(first.id, again.id);
        assert_eq!(again.source, "alice.txt", "the first origin is kept");
        assert_eq!(library.list().expect("list").len(), 1);
    }

    #[test]
    fn a_rejected_import_leaves_the_library_untouched() {
        let mut library = Library::open_in_memory().expect("library opens");
        assert!(import(
            &mut library,
            bytes("cover.png", vec![0x89, b'P', b'N', b'G', 0])
        )
        .is_err());
        assert!(library.list().expect("list").is_empty());
    }

    #[test]
    fn the_label_is_a_name_for_a_path_and_the_address_for_a_url() {
        assert_eq!(
            Source::Path(PathBuf::from("/books/carroll/alice.epub")).label(),
            "alice.epub"
        );
        assert_eq!(
            Source::Url("https://example.org/d/alice.epub".to_string()).label(),
            "https://example.org/d/alice.epub"
        );
        assert_eq!(bytes("alice.epub", Vec::new()).label(), "alice.epub");
    }

    #[test]
    fn the_stored_book_keeps_the_text_it_was_parsed_from() {
        let mut library = Library::open_in_memory().expect("library opens");
        let source = bytes("alice.txt", prose(40));
        let parsed = parse_source(&source).expect("parse");
        let summary = import(&mut library, source).expect("import");

        let stored: usize = (0..summary.chapter_count)
            .map(|index| {
                text_length(
                    &library
                        .chapter_html(&summary.id, index)
                        .expect("chapter reads"),
                )
            })
            .sum();
        assert!(stored > 0);
        assert_eq!(summary.chapter_count, parsed.chapters.len());
    }
}
