//! A comic, end to end: an archive on disk, through detection and parsing,
//! into the library, and back out three ways — as pages, as the file it
//! arrived as, and as time recorded against it.
//!
//! The unit tests hold one seam each. This one holds none: the archive is
//! written here, read by the pipeline, and every answer is checked against the
//! bytes that went in.

use std::io::Write;
use std::path::PathBuf;

use base64::Engine;
use rubric_core::import::{self, Source};
use rubric_core::model::{Format, Progress};
use rubric_core::store::Library;
use rubric_core::Error;

const BASE64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
const ALICE: &str = "tests/fixtures/alice.epub";
const DAY_SECONDS: i64 = 86_400;

/// One page's bytes. Not a decodable image — nothing in the engine decodes
/// one — but a distinct payload per page, so the wrong page cannot pass for
/// the right one.
fn page(number: u8) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.push(number);
    out
}

/// A comic written member by member, with the pages out of order and the
/// litter a desktop leaves behind. Stored rather than deflated so the file on
/// disk is exactly what this function decided it is.
fn comic() -> Vec<u8> {
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in [
        ("pages/p10.png", page(3)),
        ("__MACOSX/._p10.png", b"junk".to_vec()),
        ("pages/p2.png", page(2)),
        (".DS_Store", b"junk".to_vec()),
        ("pages/p1.png", page(1)),
    ] {
        writer.start_file(name, options).expect("member starts");
        writer.write_all(&data).expect("member writes");
    }
    writer.finish().expect("archive finishes").into_inner()
}

/// Today as the store counts it: seconds since the epoch over a day, in UTC.
fn unix_day() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after 1970")
        .as_secs() as i64
        / DAY_SECONDS
}

/// A directory of this test's own. The filename is the comic's title, so every
/// test needs the same name in a different place; these run in one process, in
/// parallel, and must not clear up each other's file.
fn scratch(slot: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rubric-comic-{}/{slot}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir.join("Krazy Kat 01.cbz")
}

/// The comic on disk, imported the way the open panel imports it.
fn imported(slot: &str) -> (Library, String, Vec<u8>, PathBuf) {
    let bytes = comic();
    let path = scratch(slot);
    std::fs::write(&path, &bytes).expect("archive writes");
    let mut library = Library::open_in_memory().expect("library opens");
    let summary =
        import::import(&mut library, Source::Path(path.clone())).expect("the comic imports");
    (library, summary.id, bytes, path)
}

#[test]
fn a_comic_arrives_as_its_pages_in_reading_order() {
    let (library, id, _, path) = imported("pages");

    let summary = library.summary(&id).expect("summary");
    assert_eq!(summary.format, Format::Cbz);
    assert_eq!(summary.title, "Krazy Kat 01");
    assert_eq!(summary.source, "Krazy Kat 01.cbz");
    assert_eq!(summary.chapter_count, 3, "the litter was counted as a page");
    assert!(summary.has_cover, "the first page is the cover");
    assert!(summary.progress.is_none());

    let manifest = library.manifest(&id).expect("manifest");
    assert_eq!(manifest.format, Format::Cbz);
    assert_eq!(
        manifest.chapter_titles,
        vec![
            Some("Page 1".to_string()),
            Some("Page 2".to_string()),
            Some("Page 3".to_string())
        ]
    );
    assert_eq!(manifest.toc.len(), 3);

    // p1, p2, p10 — the archive's own order was 10, 2, 1.
    for index in 0..3 {
        let html = library.chapter_html(&id, index).expect("chapter reads");
        assert_eq!(
            html,
            format!(
                "<img src=\"data:image/png;base64,{}\">",
                BASE64.encode(page(index as u8 + 1))
            ),
            "page {} is not the page that was packed there",
            index + 1
        );
    }

    let (mime, cover) = library.cover(&id).expect("cover reads").expect("a cover");
    assert_eq!(mime, "image/png");
    assert_eq!(cover, page(1));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_archive_itself_is_kept_and_read_back_whole() {
    let (mut library, id, bytes, path) = imported("document");

    let (mime, stored) = library
        .document(&id)
        .expect("document reads")
        .expect("a comic keeps its archive");
    assert_eq!(mime, "application/vnd.comicbook+zip");
    assert_eq!(stored, bytes, "the file came back changed");

    // Only the formats shown as they were laid out are kept whole; a reflowed
    // book is its chapters and nothing else.
    let alice = import::import(&mut library, Source::Path(ALICE.into())).expect("alice imports");
    assert_eq!(alice.format, Format::Epub);
    assert!(library
        .document(&alice.id)
        .expect("document reads")
        .is_none());

    assert!(library
        .document("no-such-book")
        .expect("an unknown book is not an error")
        .is_none());

    let _ = std::fs::remove_file(&path);
}

#[test]
fn reading_time_is_recorded_against_the_book_and_read_back_as_a_log() {
    let (mut library, id, _, path) = imported("log");

    let empty = library.reading_log().expect("log reads");
    assert!(empty.days.is_empty());
    assert_eq!(empty.total_minutes, 0);
    assert_eq!(empty.streak, 0);
    assert_eq!(empty.books_started, 0);

    library.log_reading(&id, 0).expect("nothing read is no-op");
    assert!(
        library.reading_log().expect("log reads").days.is_empty(),
        "a sitting of no seconds opened a day"
    );

    // Two sittings on the same day: 240 seconds, totalled before rounding.
    library.log_reading(&id, 90).expect("first sitting");
    library.log_reading(&id, 150).expect("second sitting");

    let log = library.reading_log().expect("log reads");
    assert_eq!(log.days.len(), 1, "one day was read on");
    assert_eq!(log.days[0].minutes, 4);
    assert_eq!(log.total_minutes, 4);
    assert_eq!(log.streak, 1);
    // Today, in UTC — or the next day if the clock crossed midnight between the
    // sitting and this line, which is the one case that is not a fault.
    let today = unix_day();
    assert!(
        log.days[0].day == today || log.days[0].day + 1 == today,
        "the sitting was recorded on day {} and today is {today}",
        log.days[0].day
    );

    // Started and finished come from progress, not from the timer: time spent
    // with a book open is not the same as having read into it.
    assert_eq!(log.books_started, 0);
    assert_eq!(log.books_finished, 0);

    library
        .set_progress(
            &id,
            Progress {
                chapter: 1,
                offset: 0,
                percent: 2.0 / 3.0,
                updated_at: 0,
            },
        )
        .expect("progress writes");
    let part_way = library.reading_log().expect("log reads");
    assert_eq!(part_way.books_started, 1);
    assert_eq!(part_way.books_finished, 0);
    assert_eq!(part_way.total_minutes, 4, "progress is not reading time");

    library
        .set_progress(
            &id,
            Progress {
                chapter: 2,
                offset: 0,
                percent: 1.0,
                updated_at: 0,
            },
        )
        .expect("progress writes");
    let finished = library.reading_log().expect("log reads");
    assert_eq!(finished.books_started, 1);
    assert_eq!(finished.books_finished, 1);

    assert!(matches!(
        library.log_reading("no-such-book", 60),
        Err(Error::NoSuchBook)
    ));

    let _ = std::fs::remove_file(&path);
}
