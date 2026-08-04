//! Books arrive from addresses nobody vetted. Every parser is handed the same
//! corpus of damaged, truncated and hostile input, and the bar for all of them
//! is the same: answer, or refuse — never panic, never hang, never allocate the
//! machine to death.
//!
//! Panicking here is not a theoretical harm. The parse runs in the shell's
//! process, so a panic in a format is the reader losing the window they were
//! reading in.

use std::time::{Duration, Instant};

use rubric_core::detect::detect;
use rubric_core::formats::parse;
use rubric_core::model::Format;

const ALICE_EPUB: &[u8] = include_bytes!("fixtures/alice.epub");
const ALICE_TXT: &[u8] = include_bytes!("fixtures/alice.txt");

const FORMATS: &[Format] = &[
    Format::Epub,
    Format::Fb2,
    Format::Mobi,
    Format::Azw3,
    Format::Pdf,
    Format::Txt,
    Format::Html,
    Format::Markdown,
    Format::Cbz,
];

/// No single parse of rubbish may take this long. Generous on purpose: the
/// number that matters is that it is bounded at all.
const PATIENCE: Duration = Duration::from_secs(20);

/// Damaged versions of a real file, plus a few shapes chosen to trip a parser
/// that trusts what a header tells it.
fn corpus() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();

    out.push(("empty".into(), Vec::new()));
    out.push(("one byte".into(), vec![0x50]));
    out.push(("nul run".into(), vec![0u8; 4096]));
    out.push(("high bytes".into(), vec![0xFFu8; 4096]));
    out.push((
        "counting bytes".into(),
        (0..=255u8).cycle().take(8192).collect(),
    ));

    // A zip header and nothing behind it: every zip-backed format starts here.
    out.push(("bare zip magic".into(), b"PK\x03\x04".to_vec()));
    out.push((
        "zip magic then noise".into(),
        [b"PK\x03\x04".as_slice(), &[0xAB; 2048]].concat(),
    ));

    // Headers that promise far more than the file holds.
    out.push((
        "pdf header only".into(),
        b"%PDF-1.7\n1 0 obj\n<< /Length 999999999 >>\nstream\n".to_vec(),
    ));
    out.push(("palmdoc header claiming many records".into(), {
        let mut bytes = vec![0u8; 78];
        bytes[60..64].copy_from_slice(b"BOOK");
        bytes[64..68].copy_from_slice(b"MOBI");
        bytes[76..78].copy_from_slice(&u16::MAX.to_be_bytes());
        bytes
    }));

    // XML that is a shape rather than a document.
    out.push(("deeply nested xml".into(), {
        let mut text = String::from("<?xml version=\"1.0\"?>");
        for _ in 0..5_000 {
            text.push_str("<a>");
        }
        text.push('x');
        for _ in 0..5_000 {
            text.push_str("</a>");
        }
        text.into_bytes()
    }));
    out.push((
        "unclosed fictionbook".into(),
        b"<?xml version=\"1.0\"?><FictionBook><body><section><p>half a".to_vec(),
    ));
    out.push((
        "entity that refers to itself".into(),
        b"<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY x \"&x;\">]><FictionBook>&x;</FictionBook>"
            .to_vec(),
    ));

    // Text that is valid but awkward.
    out.push(("lone surrogate bytes".into(), vec![0xED, 0xA0, 0x80]));
    out.push((
        "one very long line".into(),
        "a".repeat(2_000_000).into_bytes(),
    ));
    out.push(("many empty lines".into(), "\n".repeat(500_000).into_bytes()));

    // The real files, cut short at several points, and with bits flipped.
    for (name, whole) in [("epub", ALICE_EPUB), ("txt", ALICE_TXT)] {
        for part in [1, 8, 64, 512, 4096] {
            if part < whole.len() {
                out.push((
                    format!("{name} truncated to {part}"),
                    whole[..part].to_vec(),
                ));
            }
        }
        for cut in [2, 3, 5] {
            let keep = whole.len() / cut;
            out.push((format!("{name} cut to a {cut}th"), whole[..keep].to_vec()));
        }
        // A byte changed every so often: the file still looks like itself.
        let mut damaged = whole.to_vec();
        for i in (0..damaged.len()).step_by(997) {
            damaged[i] ^= 0xFF;
        }
        out.push((format!("{name} with damage throughout"), damaged));

        // The head kept, the tail replaced: a zip's directory lives at the end.
        let mut headless = whole.to_vec();
        let tail = headless.len().saturating_sub(2048);
        for byte in &mut headless[tail..] {
            *byte = 0;
        }
        out.push((format!("{name} with the tail wiped"), headless));
    }

    out
}

#[test]
fn no_parser_panics_on_damaged_input() {
    let corpus = corpus();
    let mut slowest = Duration::ZERO;
    let mut slowest_name = String::new();

    for (name, bytes) in &corpus {
        for format in FORMATS {
            let started = Instant::now();

            // A panic here fails the test by unwinding out of it, which is the
            // behaviour wanted: the name of the case is in the message.
            let outcome = parse(*format, bytes, "probe");
            let took = started.elapsed();

            if took > slowest {
                slowest = took;
                slowest_name = format!("{format:?} on {name}");
            }
            assert!(
                took < PATIENCE,
                "{format:?} spent {took:?} on {name}, which is not an answer"
            );

            // Whatever came back must be usable without further checking.
            if let Ok(book) = outcome {
                for chapter in &book.chapters {
                    let _ = chapter.html.len();
                }
                let _ = book.char_count();
                let _ = book.is_empty();
            }
        }
    }

    println!(
        "{} cases across {} formats; slowest was {slowest_name} at {slowest:?}",
        corpus.len(),
        FORMATS.len()
    );
}

#[test]
fn detection_answers_for_anything_at_all() {
    for (name, bytes) in corpus() {
        for hint in [
            "",
            "book.epub",
            "book.fb2",
            "book.pdf",
            "no-extension",
            "..",
            "a.b.c.d",
        ] {
            let format = detect(&bytes, hint);
            // The only requirement: it returns. Unknown is a fine answer, and
            // is what the import path turns into a sentence for the reader.
            let _ = format.label();
        }
        assert!(!name.is_empty());
    }
}

/// Detection decides which parser runs, so the pairing it produces is the one
/// that matters most: whatever `detect` chooses must survive its own choice.
#[test]
fn the_format_detection_picks_survives_what_it_was_picked_for() {
    for (name, bytes) in corpus() {
        let format = detect(&bytes, "probe.epub");
        if format == Format::Unknown {
            continue;
        }
        let started = Instant::now();
        let _ = parse(format, &bytes, "probe.epub");
        assert!(
            started.elapsed() < PATIENCE,
            "{format:?} would not let go of {name}"
        );
    }
}
