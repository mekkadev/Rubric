//! Narration end to end: a real book, a voice that is entirely predictable, and
//! the audiobook the two of them make.
//!
//! The unit tests each hold one seam still. This one holds none of them: score,
//! studio, store and export are all in the run, so if any two of them disagree
//! about an offset, a rate or a length, it fails here.
//!
//! It is also where the sound itself is checked, because nobody can listen to
//! it in a test. Three numbers stand in for the ear, and they are the three
//! that separate an audiobook from a machine reading a screen:
//!
//! 1. **The pause is the pause that was asked for.** The reader sets 220 ms
//!    after a sentence; the silence in the file is 220 ms, not 210 and not 0.
//! 2. **No seam clicks.** A click is one sample stepping a long way from the
//!    one before it. The whole book is walked and the largest step in it is
//!    compared against the largest step the voice itself ever makes.
//! 3. **Nothing is eaten by the joining.** The chapter is exactly the
//!    utterances plus the pauses, to the sample — which is also what makes
//!    every timing after the first one land where it says it does.
//!
//! Run with `--nocapture` to see the figures rather than only the verdicts.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rubric_core::import::{self, Source};
use rubric_core::narrate::export::{self, Audiobook};
use rubric_core::narrate::score::{score, ScoreOptions, Utterance};
use rubric_core::narrate::studio::{NarrationState, Studio, Timing, CROSSFADE_MS};
use rubric_core::narrate::voice::{Engine, Fetch, Pcm, SpeechError, Voice, VoiceKind};
use rubric_core::sanitize;
use rubric_core::store::Library;

const ALICE: &str = "tests/fixtures/alice.epub";

/* ---- The voice ---------------------------------------------------------- */

const VOICE: &str = "neural:metronome";
const RATE: u32 = 24_000;

/// How long the voice takes over one character, in samples: at 24 kHz, one
/// sixtieth of a second. Quicker than anybody reads aloud, deliberately — it is
/// what lets a whole book be rendered inside a test and still come to an hour
/// of audio to measure.
const SAMPLES_PER_CHAR: usize = 400;

/// Peak of the test tone, in sample values.
const AMPLITUDE: f64 = 12_000.0;

/// Hertz. Low, so that the tone's own step from one sample to the next is small
/// and a click has nowhere to hide behind it.
const TONE_HZ: f64 = 110.0;

/// The tone begins a quarter of a cycle in, so the first sample of an utterance
/// is a long way from zero. A voice whose every utterance conveniently began
/// and ended at silence would prove nothing about the joins.
const PHASE: f64 = std::f64::consts::FRAC_PI_4;

/// How long the voice's answer to `text` is, in samples.
fn spoken_samples(text: &str) -> usize {
    text.chars().count() * SAMPLES_PER_CHAR
}

/// One sample of the test tone.
fn tone_at(at: usize) -> i16 {
    let turns = std::f64::consts::TAU * TONE_HZ * at as f64 / f64::from(RATE);
    ((turns + PHASE).sin() * AMPLITUDE).round() as i16
}

fn tone(text: &str) -> Pcm {
    Pcm {
        samples: (0..spoken_samples(text)).map(tone_at).collect(),
        rate: RATE,
    }
}

/// Samples in `ms` milliseconds at [`RATE`].
fn ms_samples(ms: u32) -> usize {
    (u64::from(RATE) * u64::from(ms) / 1_000) as usize
}

fn seconds_of(samples: usize) -> f64 {
    samples as f64 / f64::from(RATE)
}

/// A voice that says nothing and does it exactly the same way every time: a
/// tone as long as the text it was handed, at one rate, beginning and ending
/// wherever the arithmetic puts it.
///
/// It also keeps the book of what it was asked to say, which is how a resumed
/// run is checked not to have spoken a finished chapter twice, and how the
/// claim that silence is generated rather than spoken is checked at all.
struct Metronome {
    said: RefCell<Vec<String>>,
    /// The call during which the reader presses stop.
    stop_at: Cell<Option<usize>>,
    stop: Arc<AtomicBool>,
}

impl Metronome {
    fn new() -> Metronome {
        Metronome {
            said: RefCell::new(Vec::new()),
            stop_at: Cell::new(None),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Stop the run part way through the `nth` utterance of the whole book.
    fn stopping_at(self, nth: usize) -> Metronome {
        self.stop_at.set(Some(nth));
        self
    }

    fn calls(&self) -> usize {
        self.said.borrow().len()
    }

    fn studio(&self, options: ScoreOptions) -> Studio<'_> {
        Studio::new(self)
            .with_options(options)
            .with_cancel(Arc::clone(&self.stop))
    }
}

impl Engine for Metronome {
    fn voices(&self) -> Vec<Voice> {
        vec![Voice {
            id: VOICE.to_string(),
            name: "Metronome".to_string(),
            languages: vec!["en".to_string()],
            kind: VoiceKind::Neural,
            note: "a test fixture".to_string(),
            download: Some(Fetch {
                bytes: 0,
                installed: true,
            }),
        }]
    }

    fn speak(
        &self,
        utterance: &Utterance,
        voice: &str,
    ) -> rubric_core::narrate::voice::Result<Pcm> {
        if voice != VOICE {
            return Err(SpeechError::NoSuchVoice(voice.to_string()));
        }
        assert!(
            !utterance.text.trim().is_empty(),
            "a voice was handed nothing to say; the pause is generated, not spoken"
        );
        let call = self.calls();
        self.said.borrow_mut().push(utterance.text.clone());
        if self.stop_at.get() == Some(call) {
            self.stop.store(true, Ordering::SeqCst);
        }
        Ok(tone(&utterance.text))
    }
}

/* ---- The book ----------------------------------------------------------- */

/// The pauses this test narrates at. Deliberately none of the three defaults,
/// so that a figure measured out of the audio can only have come from these.
fn options() -> ScoreOptions {
    ScoreOptions {
        sentence: 220,
        paragraph: 640,
        section: 1_400,
        ..ScoreOptions::default()
    }
}

fn alice() -> (Library, String) {
    let book = import::parse_source(&Source::Path(ALICE.into())).expect("alice parses");
    let mut library = Library::open_in_memory().expect("library opens");
    let id = library
        .insert(&book, "alice.epub", b"")
        .expect("alice stores");
    (library, id)
}

/// The score of one chapter, read back out of the library the way the studio
/// read it in.
fn scored(library: &Library, id: &str, chapter: usize) -> Vec<Utterance> {
    let html = library
        .chapter_source(id, chapter)
        .expect("the chapter is stored");
    score(&html, "en", &options())
}

fn chapter_count(library: &Library, id: &str) -> usize {
    library
        .manifest(id)
        .expect("manifest")
        .chapter_lengths
        .len()
}

/// A whole book read aloud by one metronome, at [`options`].
fn narrated() -> (Library, String, Metronome) {
    let (mut library, id) = alice();
    let engine = Metronome::new();
    let status = engine
        .studio(options())
        .narrate(&mut library, &id, VOICE)
        .expect("the library holds up");
    assert_eq!(status.state, NarrationState::Ready, "{status:?}");
    (library, id, engine)
}

/// What a chapter should come to, in samples: every utterance the voice was
/// asked for, and every pause the score wrote between them.
fn expected_samples(utterances: &[Utterance]) -> usize {
    utterances
        .iter()
        .map(|u| spoken_samples(&u.text) + ms_samples(u.pause_after_ms))
        .sum()
}

/* ---- A book goes in, audio comes back ----------------------------------- */

#[test]
fn a_book_read_aloud_comes_back_as_audio_of_the_right_length() {
    let (library, id, engine) = narrated();
    let chapters = chapter_count(&library, &id);
    assert!(chapters >= 12, "alice is a whole book");

    let status = library.narration_status(&id).expect("status");
    assert_eq!(status.state, NarrationState::Ready);
    assert_eq!(status.done, chapters);
    assert_eq!(status.total, chapters);
    assert_eq!(status.voice.as_deref(), Some(VOICE));
    assert!(status.message.is_none());

    let mut utterances = 0usize;
    let mut samples = 0usize;
    let mut with_audio = 0usize;

    for chapter in 0..chapters {
        let scored = scored(&library, &id, chapter);
        let audio = library.audio(&id, chapter).expect("audio");
        if scored.is_empty() {
            // A cover wrapper or a blank leaf. Nothing to say, so no audio at
            // all rather than a file of silence.
            assert!(audio.is_none(), "chapter {chapter} has nothing to say");
            continue;
        }
        let audio = audio.unwrap_or_else(|| panic!("chapter {chapter} was rendered"));
        assert_eq!(audio.rate, RATE, "one rate for the whole book");
        assert_eq!(
            audio.samples.len(),
            expected_samples(&scored),
            "chapter {chapter} is its utterances and its pauses, whole"
        );

        let rendered = library
            .narration(&id, chapter)
            .expect("narration row")
            .unwrap_or_else(|| panic!("chapter {chapter} has a row"));
        assert_eq!(rendered.voice, VOICE);
        assert_eq!(rendered.rate, RATE);
        assert!(
            (rendered.seconds - seconds_of(audio.samples.len())).abs() < 1e-9,
            "the stored length is the length of the stored audio"
        );

        utterances += scored.len();
        samples += audio.samples.len();
        with_audio += 1;
    }

    assert_eq!(
        engine.calls(),
        utterances,
        "one call to the voice per utterance, and not one more"
    );

    // The whole book, as the exporter reckons it.
    let book = Audiobook::of(&library, &id).expect("the audiobook assembles");
    assert_eq!(book.marks.len(), with_audio);
    assert_eq!(book.rate, RATE);
    assert!(
        (book.seconds - seconds_of(samples)).abs() < 1e-6,
        "the audiobook is as long as the chapters in it"
    );

    println!(
        "duration: {} chapters, {utterances} utterances, {samples} samples \
         = {:.3} s ({:.2} hours) at {RATE} Hz",
        with_audio,
        book.seconds,
        book.seconds / 3_600.0
    );
}

/* ---- The timings -------------------------------------------------------- */

#[test]
fn the_timings_land_on_the_characters_the_words_came_from() {
    let (library, id, _) = narrated();
    let chapters = chapter_count(&library, &id);

    let mut checked = 0usize;
    let mut word_for_word = 0usize;

    for chapter in 0..chapters {
        let scored = scored(&library, &id, chapter);
        let timings = library.timings(&id, chapter).expect("timings");
        assert_eq!(
            timings.len(),
            scored.len(),
            "chapter {chapter} has a timing for every utterance"
        );
        if scored.is_empty() {
            continue;
        }

        let html = library.chapter_source(&id, chapter).expect("chapter");
        let text: Vec<char> = sanitize::text_of(&html).chars().collect();
        let audio = library
            .audio(&id, chapter)
            .expect("audio")
            .unwrap_or_else(|| panic!("chapter {chapter} was rendered"));

        let mut at = 0usize;
        for (index, (timing, utterance)) in timings.iter().zip(&scored).enumerate() {
            let where_ = format!("chapter {chapter}, utterance {index}");

            // The offsets are the score's, unaltered.
            assert_eq!(timing.start, utterance.start, "{where_}");
            assert_eq!(timing.end, utterance.end, "{where_}");
            assert!(timing.start < timing.end, "{where_}");
            assert!(timing.end <= text.len(), "{where_} runs past the chapter");

            // And they address the words that were spoken. Most utterances are
            // the written sentence exactly; the rest differ only where
            // `speakable` expanded something — `CHAPTER I.` read as
            // `Chapter 1.` — and those still address a run of real text.
            let written: String = text[timing.start..timing.end].iter().collect();
            assert!(
                !written.trim().is_empty(),
                "{where_} addresses only whitespace"
            );
            if written == utterance.text {
                word_for_word += 1;
            }
            checked += 1;

            // The audio is where the timing says it is, and it runs for as long
            // as the voice took over the text at those offsets.
            assert!(
                (timing.at - seconds_of(at)).abs() < 1e-9,
                "{where_} begins at {:.6} s, not {:.6}",
                timing.at,
                seconds_of(at)
            );
            assert!(
                (timing.seconds - seconds_of(spoken_samples(&utterance.text))).abs() < 1e-9,
                "{where_} is not as long as what was said"
            );
            let ends = ((timing.at + timing.seconds) * f64::from(RATE)).round() as usize;
            assert!(ends <= audio.samples.len(), "{where_} runs past the audio");
            at += spoken_samples(&utterance.text) + ms_samples(utterance.pause_after_ms);
        }

        // They run forward and never overlap.
        for pair in timings.windows(2) {
            assert!(
                pair[0].end <= pair[1].start,
                "chapter {chapter} doubles back"
            );
            assert!(pair[0].at + pair[0].seconds <= pair[1].at + 1e-9);
        }
    }

    // Every utterance's offsets were checked; the great majority of them are
    // the written sentence character for character.
    assert!(checked > 1_000, "only {checked} utterances in a whole book");
    let exact = word_for_word as f64 / checked as f64;
    assert!(
        exact > 0.95,
        "only {:.1}% of utterances address their own words",
        exact * 100.0
    );

    // One sentence, by name, all the way through: the first line of the book.
    let opening = "Alice was beginning to get very tired of sitting by her sister on the bank";
    let mut found = false;
    for chapter in 0..chapters {
        let html = library.chapter_source(&id, chapter).expect("chapter");
        let text: Vec<char> = sanitize::text_of(&html).chars().collect();
        let joined: String = text.iter().collect();
        let Some(byte) = joined.find(opening) else {
            continue;
        };
        let offset = joined[..byte].chars().count();
        let timing = library
            .timings(&id, chapter)
            .expect("timings")
            .into_iter()
            .find(|t| t.start == offset)
            .unwrap_or_else(|| panic!("no timing begins at the opening sentence of the book"));
        let written: String = text[timing.start..timing.end].iter().collect();
        assert!(written.starts_with(opening), "got {written:?}");
        found = true;
        break;
    }
    assert!(found, "the opening sentence is somewhere in the book");

    println!("timings: {checked} spans, {word_for_word} of them the written text character for character ({:.1}%)", exact * 100.0);
}

/* ---- The sound, in numbers ---------------------------------------------- */

/// The longest run of samples that are exactly zero, beginning at or before
/// `from` and ending at or after it. This is the silence a listener hears; it
/// is measured out of the audio rather than taken from the timings, because the
/// timings are what is being checked.
fn silence_around(samples: &[i16], from: usize) -> (usize, usize) {
    let mut start = from;
    while start > 0 && samples[start - 1] == 0 {
        start -= 1;
    }
    let mut end = from;
    while end < samples.len() && samples[end] == 0 {
        end += 1;
    }
    (start, end)
}

#[test]
fn the_silence_between_two_sentences_is_the_pause_that_was_asked_for() {
    let (library, id, _) = narrated();
    let asked = options();
    let chapters = chapter_count(&library, &id);

    // One millisecond. Anything under this is inaudible; anything over it is
    // the reader's setting not being honoured.
    let tolerance_ms = 1.0;

    let mut measured: Vec<(u32, f64)> = Vec::new();
    let mut worst: f64 = 0.0;

    for chapter in 0..chapters {
        let scored = scored(&library, &id, chapter);
        if scored.is_empty() {
            continue;
        }
        let timings = library.timings(&id, chapter).expect("timings");
        let audio = library
            .audio(&id, chapter)
            .expect("audio")
            .unwrap_or_else(|| panic!("chapter {chapter} was rendered"));

        for (index, (timing, utterance)) in timings.iter().zip(&scored).enumerate() {
            let asked_ms = utterance.pause_after_ms;
            if asked_ms == 0 || index + 1 == timings.len() {
                continue;
            }
            let after = ((timing.at + timing.seconds) * f64::from(RATE)).round() as usize;
            let (start, end) = silence_around(&audio.samples, after);
            assert!(
                end > start,
                "chapter {chapter}, utterance {index}: the pause is not silent at all"
            );
            let ms = seconds_of(end - start) * 1_000.0;
            let off = (ms - f64::from(asked_ms)).abs();
            worst = worst.max(off);
            assert!(
                off <= tolerance_ms,
                "chapter {chapter}, utterance {index}: asked for {asked_ms} ms of \
                 silence, measured {ms:.3} ms"
            );
            measured.push((asked_ms, ms));
        }
    }

    // All three of the reader's settings are in the book, and each of them is
    // what came out of the audio.
    for want in [asked.sentence, asked.paragraph, asked.section] {
        let mut seen = measured
            .iter()
            .filter(|(asked, _)| *asked == want)
            .peekable();
        assert!(
            seen.peek().is_some(),
            "a whole book has at least one {want} ms pause in it"
        );
    }
    assert!(measured.len() > 1_000, "only {} pauses", measured.len());

    let mut report: Vec<(u32, usize, f64, f64)> = Vec::new();
    for want in [asked.sentence, asked.paragraph, asked.section] {
        let these: Vec<f64> = measured
            .iter()
            .filter(|(asked, _)| *asked == want)
            .map(|(_, ms)| *ms)
            .collect();
        let low = these.iter().copied().fold(f64::INFINITY, f64::min);
        let high = these.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        report.push((want, these.len(), low, high));
    }
    println!("pauses, measured out of the audio as runs of exact silence:");
    for (want, count, low, high) in report {
        println!("  asked {want:>5} ms  ×{count:<5}  measured {low:.3}–{high:.3} ms");
    }
    println!("  worst departure from the setting: {worst:.3} ms (tolerance {tolerance_ms} ms)");
}

#[test]
fn no_seam_in_the_book_steps_far_enough_to_click() {
    let (library, id, _) = narrated();
    let chapters = chapter_count(&library, &id);

    // The tone's own steepest step from one sample to the next. Nothing in a
    // joined chapter should move faster than the material it is made of.
    let intrinsic = (0..2_000)
        .map(|at| (i32::from(tone_at(at)) - i32::from(tone_at(at + 1))).abs())
        .max()
        .unwrap_or_default();

    // The ramp at a seam is itself a change in level: over the fade it takes
    // the signal from full scale to zero, which is this much a sample.
    let fade = ms_samples(CROSSFADE_MS);
    let from_the_ramp = (AMPLITUDE / (fade - 1) as f64).ceil() as i32;

    // What a click would be. A butt join would step by whatever the two sides
    // happened to hold — up to twice the peak.
    let threshold = intrinsic + from_the_ramp + 2;

    let mut worst = 0i32;
    let mut worst_at = (0usize, 0usize);
    // And the proof the fixture has teeth: the value each utterance ends on is
    // the step a butt join would have made.
    let mut would_have_been = 0i32;

    for chapter in 0..chapters {
        let audio = library.audio(&id, chapter).expect("audio");
        let Some(audio) = audio else { continue };
        for (at, pair) in audio.samples.windows(2).enumerate() {
            let step = (i32::from(pair[0]) - i32::from(pair[1])).abs();
            if step > worst {
                worst = step;
                worst_at = (chapter, at);
            }
        }
        for utterance in scored(&library, &id, chapter) {
            let last = spoken_samples(&utterance.text).saturating_sub(1);
            would_have_been = would_have_been.max(i32::from(tone_at(last)).abs());
        }
    }

    assert!(
        would_have_been > 5_000,
        "the fixture does not end its utterances anywhere near full scale, \
         so it would not have clicked either way"
    );
    assert!(
        worst <= threshold,
        "a seam stepped by {worst} at chapter {}, sample {} — more than the \
         {threshold} a ramped join can account for",
        worst_at.0,
        worst_at.1
    );

    println!(
        "clicks: largest step anywhere in the book {worst} \
         (tone's own largest step {intrinsic}, ramp adds at most {from_the_ramp}, \
         threshold {threshold}); a butt join would have stepped by up to \
         {would_have_been}, which is {:.1}% of full scale",
        f64::from(would_have_been) * 100.0 / f64::from(i16::MAX)
    );
}

#[test]
fn the_book_is_exactly_its_utterances_and_its_pauses() {
    let (library, id, _) = narrated();
    let chapters = chapter_count(&library, &id);

    let mut speech = 0usize;
    let mut silence = 0usize;
    let mut written = 0usize;

    for chapter in 0..chapters {
        let scored = scored(&library, &id, chapter);
        if scored.is_empty() {
            continue;
        }
        let audio = library
            .audio(&id, chapter)
            .expect("audio")
            .unwrap_or_else(|| panic!("chapter {chapter} was rendered"));

        let said: usize = scored.iter().map(|u| spoken_samples(&u.text)).sum();
        let paused: usize = scored.iter().map(|u| ms_samples(u.pause_after_ms)).sum();
        assert_eq!(
            audio.samples.len(),
            said + paused,
            "chapter {chapter}: {} samples of audio for {said} of speech and \
             {paused} of pause",
            audio.samples.len()
        );

        speech += said;
        silence += paused;
        written += audio.samples.len();
    }

    assert_eq!(written, speech + silence);

    let book = Audiobook::of(&library, &id).expect("the audiobook assembles");
    let marks: f64 = book.marks.iter().map(|mark| mark.seconds).sum();
    assert!(
        (marks - seconds_of(written)).abs() < 1e-6,
        "the marks do not add up to the book"
    );

    println!(
        "length: {:.3} s of speech + {:.3} s of pause = {:.3} s written \
         ({:.1}% of the audiobook is the pauses)",
        seconds_of(speech),
        seconds_of(silence),
        seconds_of(written),
        silence as f64 * 100.0 / written as f64
    );
}

/* ---- Stopping and carrying on ------------------------------------------- */

#[test]
fn cancelling_and_carrying_on_loses_nothing() {
    // What the book comes to when nothing interrupts it.
    let (whole, whole_id, straight_through) = narrated();
    let chapters = chapter_count(&whole, &whole_id);

    // The same book, stopped part way through the third chapter that has
    // anything to say, and then asked for again.
    let (mut library, id) = alice();
    let stopped_at = straight_through.calls() / 4;
    let engine = Metronome::new().stopping_at(stopped_at);
    let first = engine
        .studio(options())
        .narrate(&mut library, &id, VOICE)
        .expect("the library holds up");

    assert_eq!(
        first.state,
        NarrationState::Queued,
        "a stopped run is not finished and is not failed"
    );
    assert!(
        first.done > 0,
        "some chapters were finished before the stop"
    );
    assert!(first.done < chapters, "the stop came before the end");
    assert!(
        first.message.is_some(),
        "the reader is told where it stopped"
    );
    let kept = library.narrated_chapters(&id).expect("chapters");
    assert!(!kept.is_empty(), "what was rendered was kept");

    // Carrying on. Every chapter that was finished is left alone; the chapter
    // that was cut short is made again from the top, because half a chapter
    // that looks whole is worse than the work of redoing it.
    let again = Metronome::new();
    let finished = again
        .studio(options())
        .narrate(&mut library, &id, VOICE)
        .expect("the library holds up");
    assert_eq!(finished.state, NarrationState::Ready);
    assert_eq!(finished.done, chapters);
    assert!(finished.message.is_none());

    assert!(
        again.calls() < straight_through.calls(),
        "carrying on re-spoke the whole book"
    );
    assert!(
        engine.calls() + again.calls() < straight_through.calls() * 2,
        "carrying on cost more than starting over"
    );

    // And what came out is the same book, sample for sample.
    for chapter in 0..chapters {
        let want = whole.audio(&whole_id, chapter).expect("audio");
        let got = library.audio(&id, chapter).expect("audio");
        match (want, got) {
            (None, None) => {}
            (Some(want), Some(got)) => {
                assert_eq!(want.rate, got.rate, "chapter {chapter}");
                assert_eq!(
                    want.samples.len(),
                    got.samples.len(),
                    "chapter {chapter} came back a different length"
                );
                assert!(
                    want.samples == got.samples,
                    "chapter {chapter} came back different audio"
                );
            }
            (None, Some(_)) => {
                panic!("chapter {chapter}: audio appeared where the whole run made none")
            }
            (Some(_), None) => panic!("chapter {chapter}: audio went missing across the stop"),
        }
        let want: Vec<Timing> = whole.timings(&whole_id, chapter).expect("timings");
        let got: Vec<Timing> = library.timings(&id, chapter).expect("timings");
        assert_eq!(want.len(), got.len(), "chapter {chapter}");
        for (want, got) in want.iter().zip(&got) {
            assert_eq!(want.start, got.start);
            assert_eq!(want.end, got.end);
            assert!((want.at - got.at).abs() < 1e-9);
            assert!((want.seconds - got.seconds).abs() < 1e-9);
        }
    }

    println!(
        "stopping: stopped during utterance {stopped_at} of {}; kept {} chapters; \
         carrying on cost {} more calls where starting over would have cost {}",
        straight_through.calls(),
        first.done,
        again.calls(),
        straight_through.calls()
    );
}

/* ---- Leaving the application -------------------------------------------- */

/// A directory of our own under the system temporary directory, removed when
/// the test that made it is done with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("rubric-{name}-{at}"));
        std::fs::create_dir_all(&dir).expect("a directory to write into");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_exported_chapter_list_names_every_chapter() {
    let (library, id, _) = narrated();
    let manifest = library.manifest(&id).expect("manifest");
    let book = Audiobook::of(&library, &id).expect("the audiobook assembles");

    assert_eq!(book.title, "Alice's Adventures in Wonderland");
    assert_eq!(book.by_line(), "Lewis Carroll");
    assert!(book.cover.is_some(), "the cover came with the book");
    assert!(!book.is_empty());

    // A mark for every chapter that holds audio, and for no chapter that does
    // not — a cover wrapper has nothing for a mark to point at.
    let with_audio: Vec<usize> = (0..manifest.chapter_lengths.len())
        .filter(|chapter| {
            library
                .audio(&id, *chapter)
                .expect("audio")
                .is_some_and(|audio| !audio.samples.is_empty())
        })
        .collect();
    assert_eq!(
        book.marks.iter().map(|m| m.chapter).collect::<Vec<_>>(),
        with_audio,
        "a mark for every chapter with audio, in reading order"
    );

    // Every mark is named, and named after the chapter it is.
    let mut running = 0.0f64;
    for mark in &book.marks {
        assert!(
            !mark.title.trim().is_empty(),
            "chapter {} is unnamed",
            mark.chapter
        );
        assert!(mark.seconds > 0.0, "chapter {} has no length", mark.chapter);
        assert!(
            (mark.start - running).abs() < 1e-6,
            "chapter {} does not begin where the one before it ended",
            mark.chapter
        );
        running += mark.seconds;

        if let Some(Some(title)) = manifest.chapter_titles.get(mark.chapter) {
            assert_eq!(
                &mark.title, title,
                "chapter {} is called something else in the contents",
                mark.chapter
            );
        }
    }
    assert!((running - book.seconds).abs() < 1e-6);

    // The twelve chapters Alice was written as are all named in the list, and
    // named as chapters rather than as numbers.
    let table = book.chapter_table();
    assert_eq!(
        table.lines().count(),
        book.marks.len(),
        "one line of the table per chapter"
    );
    for roman in [
        "I.", "II.", "III.", "IV.", "V.", "VI.", "VII.", "VIII.", "IX.", "X.", "XI.", "XII.",
    ] {
        assert!(
            table.contains(&format!("CHAPTER {roman}")),
            "the chapter list does not name CHAPTER {roman}"
        );
    }
    for line in table.lines() {
        // `HH:MM:SS.mmm ` then the name.
        assert!(
            line.len() > 13,
            "an unnamed line in the chapter table: {line:?}"
        );
        assert_eq!(&line[2..3], ":");
        assert_eq!(&line[5..6], ":");
        assert_eq!(&line[8..9], ".");
    }

    // And the same list, written to disk beside the audio.
    let scratch = Scratch::new("chapters");
    let dir =
        export::write_chapters(&library, &book, &scratch.0).expect("the chapters are written");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("the directory is there")
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();

    let wavs: Vec<&String> = names.iter().filter(|name| name.ends_with(".wav")).collect();
    assert_eq!(wavs.len(), book.marks.len(), "one file per chapter");
    for (place, mark) in book.marks.iter().enumerate() {
        let numbered = format!("{:02} ", place + 1);
        assert!(
            wavs.iter().any(|name| name.starts_with(&numbered)
                && name.contains(&export::safe_name(&mark.title))),
            "no file named for chapter {} ({:?})",
            mark.chapter,
            mark.title
        );
    }
    assert!(names.iter().any(|name| name == "chapters.txt"));
    assert!(names.iter().any(|name| name.ends_with(".m3u")));
    assert!(names.iter().any(|name| name.starts_with("cover.")));
    assert!(
        !names.iter().any(|name| name.ends_with(".part")),
        "a half-written file was left behind"
    );

    let playlist =
        std::fs::read_to_string(dir.join(format!("{}.m3u", export::safe_name(&book.title))))
            .expect("the playlist is there");
    for mark in &book.marks {
        assert!(
            playlist.contains(&mark.title),
            "the playlist does not name {:?}",
            mark.title
        );
    }

    // The first chapter's file is a WAV that reads back as what was stored.
    let first = book.marks.first().expect("a first chapter");
    let stored = library
        .audio(&id, first.chapter)
        .expect("audio")
        .expect("a rendered chapter");
    let bytes = std::fs::read(dir.join(export::safe_name(&first.title) + ".wav"))
        .or_else(|_| std::fs::read(dir.join(format!("01 {}.wav", export::safe_name(&first.title)))))
        .expect("the first chapter is on disk");
    let read_back = Pcm::from_wav(&bytes).expect("it is a wav file");
    assert_eq!(read_back.rate, stored.rate);
    assert_eq!(read_back.samples, stored.samples);

    println!(
        "export: {} chapters named, {:.3} s, written as {} files under {}",
        book.marks.len(),
        book.seconds,
        names.len(),
        dir.display()
    );
}
