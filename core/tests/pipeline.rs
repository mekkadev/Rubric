//! The whole engine, end to end: a real EPUB off disk, through detection and
//! parsing, into a library, and back out as the reading view would ask for it.
//!
//! The unit tests each hold one seam still. This one holds none of them: if any
//! two modules disagree about a name, an offset or a reference form, it fails
//! here and nowhere else.

use rubric_core::import::{self, Source};
use rubric_core::model::{Format, Progress};
use rubric_core::sanitize;
use rubric_core::store::Library;

const ALICE: &str = "tests/fixtures/alice.epub";

fn alice() -> (Library, String) {
    let book = import::parse_source(&Source::Path(ALICE.into())).expect("alice parses");
    let mut library = Library::open_in_memory().expect("library opens");
    let id = library
        .insert(&book, "alice.epub", b"")
        .expect("alice stores");
    (library, id)
}

#[test]
fn alice_arrives_in_the_library_with_her_name_on_her() {
    let (library, id) = alice();
    let summary = library.summary(&id).expect("summary");

    assert_eq!(summary.title, "Alice's Adventures in Wonderland");
    assert_eq!(summary.authors, vec!["Lewis Carroll".to_string()]);
    assert_eq!(summary.format, Format::Epub);
    assert_eq!(summary.language.as_deref(), Some("en"));
    assert_eq!(summary.source, "alice.epub");
    assert!(summary.has_cover, "the cover did not survive the import");
    assert!(summary.progress.is_none(), "a new book has not been read");

    let listed = library.list().expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
}

#[test]
fn the_book_is_the_twelve_chapters_it_was_written_as() {
    let (library, id) = alice();
    let manifest = library.manifest(&id).expect("manifest");

    // Twelve chapters, plus the cover wrapper and the Gutenberg front and back
    // matter that the spine carries as documents of their own.
    assert!(
        (12..=16).contains(&manifest.chapter_lengths.len()),
        "got {} chapters",
        manifest.chapter_lengths.len()
    );
    assert_eq!(
        manifest.chapter_titles.len(),
        manifest.chapter_lengths.len()
    );

    let numbered = manifest
        .chapter_titles
        .iter()
        .flatten()
        .filter(|title| title.starts_with("CHAPTER "))
        .count();
    assert_eq!(numbered, 12, "titles: {:?}", manifest.chapter_titles);

    let contents: Vec<&str> = manifest.toc.iter().map(|e| e.title.as_str()).collect();
    assert!(
        contents.iter().any(|t| t.contains("Down the Rabbit-Hole")),
        "contents: {contents:?}"
    );
    for entry in &manifest.toc {
        assert!(
            entry.chapter < manifest.chapter_lengths.len(),
            "a contents entry points past the last chapter"
        );
    }

    let summary = library.summary(&id).expect("summary");
    let total: usize = manifest.chapter_lengths.iter().sum();
    assert_eq!(total, summary.char_count);
    assert!(summary.char_count > 100_000, "got {}", summary.char_count);
}

#[test]
fn the_first_chapter_comes_back_as_readable_prose() {
    let (library, id) = alice();
    let manifest = library.manifest(&id).expect("manifest");

    let first = manifest
        .chapter_titles
        .iter()
        .position(|title| {
            title
                .as_deref()
                .is_some_and(|t| t.contains("Down the Rabbit-Hole"))
        })
        .expect("the first chapter is titled");

    let html = library.chapter_html(&id, first).expect("chapter html");
    let text = sanitize::text_of(&html);

    assert!(
        text.starts_with("CHAPTER I. Down the Rabbit-Hole Alice was beginning to get very tired"),
        "chapter reads: {}",
        text.chars().take(160).collect::<String>()
    );
    assert!(text.contains("burning with curiosity"));
    assert!(text.len() > 8_000, "only {} characters", text.len());
    assert!(html.contains("<p"), "the paragraphs did not survive");

    // The store's declared length is the same count the reading view measures.
    assert_eq!(manifest.chapter_lengths[first], text.chars().count());
}

#[test]
fn no_stored_chapter_carries_a_script_or_a_remote_reference() {
    let (library, id) = alice();
    let manifest = library.manifest(&id).expect("manifest");

    for index in 0..manifest.chapter_lengths.len() {
        let html = library.chapter_html(&id, index).expect("chapter html");
        for forbidden in ["<script", "http://"] {
            assert!(
                !html.contains(forbidden),
                "chapter {index} contains {forbidden}"
            );
        }
        // The same guarantee, stated the other way: every reference left in a
        // chapter is one the reading view can serve itself.
        for scheme in ["https://", "file://", " src=\"..", " onclick", "<style"] {
            assert!(
                !html.contains(scheme),
                "chapter {index} contains {scheme}: {}",
                html.chars().take(400).collect::<String>()
            );
        }
    }
}

#[test]
fn the_cover_is_inlined_where_a_chapter_asks_for_it() {
    let (library, id) = alice();
    let (mime, bytes) = library
        .cover(&id)
        .expect("cover")
        .expect("alice has a cover");
    assert_eq!(mime, "image/jpeg");
    assert!(bytes.starts_with(&[0xff, 0xd8]), "not a jpeg");

    let manifest = library.manifest(&id).expect("manifest");
    let inlined = (0..manifest.chapter_lengths.len())
        .filter_map(|index| library.chapter_html(&id, index).ok())
        .any(|html| html.contains("data:image/jpeg;base64,"));
    assert!(inlined, "no chapter inlined the cover art");
}

#[test]
fn the_book_can_be_searched_once_it_is_stored() {
    let (library, id) = alice();

    let hits = library
        .search("beginning to get very tired", Some(&id))
        .expect("search");
    assert_eq!(hits.len(), 1, "expected one passage, got {}", hits.len());
    assert_eq!(hits[0].book_id, id);
    assert_eq!(hits[0].book_title, "Alice's Adventures in Wonderland");
    assert_eq!(
        hits[0].chapter_title.as_deref(),
        Some("CHAPTER I. Down the Rabbit-Hole")
    );
    let excerpt = &hits[0].excerpt;
    assert!(
        excerpt.contains('\u{2}') && excerpt.contains('\u{3}'),
        "{excerpt}"
    );
    let marked: String = excerpt
        .split('\u{2}')
        .nth(1)
        .and_then(|tail| tail.split('\u{3}').next())
        .expect("the match is delimited")
        .to_string();
    assert!(
        marked.to_lowercase().contains("beginning"),
        "marked {marked:?} in {excerpt:?}"
    );

    // A phrase spread over several chapters, and one that is in no book.
    assert!(library.search("Alice", Some(&id)).expect("search").len() > 1);
    assert!(library
        .search("a phrase no Victorian wrote", Some(&id))
        .expect("search")
        .is_empty());

    // Punctuation is a separator, not syntax: a hostile query is just a query.
    assert!(library.search("NEAR(\"x\" ", Some(&id)).is_ok());
}

#[test]
fn progress_written_in_one_chapter_comes_back_unchanged() {
    let (mut library, id) = alice();
    let manifest = library.manifest(&id).expect("manifest");
    let chapter = manifest.chapter_lengths.len() / 2;
    let offset = manifest.chapter_lengths[chapter] / 3;

    let written = Progress {
        chapter,
        offset,
        percent: 0.42,
        updated_at: 1_754_000_000,
    };
    library.set_progress(&id, written).expect("progress writes");

    let read = library
        .manifest(&id)
        .expect("manifest")
        .progress
        .expect("progress comes back");
    assert_eq!(read.chapter, written.chapter);
    assert_eq!(read.offset, written.offset);
    assert!((read.percent - written.percent).abs() < 1e-9);
    assert_eq!(read.updated_at, written.updated_at);

    // The library index carries the same reading position.
    let summary = library.summary(&id).expect("summary");
    assert_eq!(summary.progress.expect("listed progress").offset, offset);

    // And the offset still indexes the text the reading view will measure.
    let text = sanitize::text_of(&library.chapter_html(&id, chapter).expect("chapter html"));
    assert!(offset < text.chars().count());
}

#[test]
fn importing_the_same_file_twice_leaves_one_book() {
    let (mut library, id) = alice();
    let book = import::parse_source(&Source::Path(ALICE.into())).expect("alice parses again");
    let again = library
        .insert(&book, "a-second-copy.epub", b"")
        .expect("insert");

    assert_eq!(again, id, "the same content should be the same book");
    assert_eq!(library.list().expect("list").len(), 1);
    assert_eq!(library.summary(&id).expect("summary").source, "alice.epub");
}
