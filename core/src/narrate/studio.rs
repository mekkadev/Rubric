//! The studio: a whole book rendered to audio, and kept.
//!
//! Everything upstream of here decided *what* is said.
//! [`crate::narrate::score`] cut the chapter into utterances, put each one in
//! its own language, and wrote down the silence that should follow it;
//! [`crate::narrate::speakable`] turned the written text into text a voice can
//! read. This module is what turns that into an audiobook: it asks a voice for
//! one utterance at a time, joins the answers with the silences as real
//! silence, and writes each chapter and its timings into the library as it
//! goes.
//!
//! Four things here are not decoration.
//!
//! **The chunk is the utterance, not the chapter.** A neural model drifts over
//! long input — pace wanders, the voice thins out — and a chapter handed over
//! whole is also a chapter lost whole when the tenth minute of it fails. One
//! utterance is a sentence or a clause; it is the unit the score already cut,
//! the unit a timing addresses, and the unit a failure costs.
//!
//! **The seams are brought to zero.** Two pieces of audio butted together step
//! from one sample value to another in a single sample, and a step is a click.
//! At a sentence boundary every few seconds, for eight hours. So each join
//! ramps the outgoing side down to silence and the incoming side up from it
//! over [`CROSSFADE_MS`] milliseconds, and the two meet at exactly zero. This
//! is a defect being fixed, not a nicety.
//!
//! The ramps are made *inside* the two pieces rather than by overlapping them,
//! so a join costs no time at all. That is what lets the arithmetic come out: a
//! chapter is exactly its utterances plus its pauses, the pause the reader
//! configured is the pause they get, and the timings written beside the audio
//! are exact rather than nearly right.
//!
//! **The silence is generated, never spoken.** No voice is ever handed an empty
//! string or a run of spaces and asked to pause: [`Pcm::silence`] makes the
//! pause, at the rate everything else is being joined at.
//!
//! **Stopping keeps what it made.** Cancellation is honoured between
//! utterances. Whatever chapters were finished stay in the library, and so does
//! the half of the chapter that was in hand. Asking again carries on: a chapter
//! is re-rendered only when what is stored was made by a different voice, or
//! when its timings do not cover the whole of its score — which is exactly the
//! chapter that was cut short.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::narrate::score::{score, ScoreOptions, Utterance};
use crate::narrate::voice::{Engine, Pcm};
use crate::store::Library;
use crate::Result;

/* ---- What the interface watches ----------------------------------------- */

/// Where a book's narration has got to. Mirrors `NarrationState` in
/// `src/types.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NarrationState {
    /// Nothing has been rendered and nothing is waiting to be.
    #[default]
    None,
    /// Some of the book is rendered and the rest is not: a run that was
    /// stopped, and can be asked for again.
    Queued,
    Rendering,
    Ready,
    Failed,
}

/// What [`Library::narration_status`] answers and the interface polls. Mirrors
/// `NarrationStatus` in `src/types.ts` field for field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NarrationStatus {
    pub book_id: String,
    pub state: NarrationState,
    /// Chapters finished, of the whole book.
    pub done: usize,
    pub total: usize,
    /// Audio produced so far.
    pub seconds: f64,
    pub voice: Option<String>,
    /// A sentence for the reader when something went wrong, or when a run was
    /// stopped part way.
    pub message: Option<String>,
}

/// One spoken span, tying the audio back to the text it came from. Mirrors
/// `Timing` in `src/types.ts`.
///
/// `start` and `end` are character offsets into
/// [`crate::sanitize::text_of`] of the chapter — the same coordinate a
/// highlight, a bookmark and the reader's position use — so the page can follow
/// the voice and the voice can be resumed from where the eye stopped.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub start: usize,
    pub end: usize,
    /// Seconds into this chapter's audio.
    pub at: f64,
    pub seconds: f64,
}

/* ---- The joins ---------------------------------------------------------- */

/// How long the ramp at each side of a seam is, in milliseconds. Short enough
/// that no syllable is quietened by it, long enough that what would have been a
/// step in one sample is spread over more than a hundred.
pub const CROSSFADE_MS: u32 = 5;

/* ---- The studio --------------------------------------------------------- */

/// Why a run stopped before the end of the book.
enum Halt {
    /// The reader asked it to stop.
    Stopped,
    /// A voice refused, with the sentence it refused in.
    Failed(String),
}

/// A rendering of one book, in progress.
///
/// One studio is one run: it holds the voice engine to ask, the score options
/// the reader's settings imply, and the flag that stops it. The shell keeps one
/// per book being rendered, and `cancelNarration` sets that book's flag.
pub struct Studio<'a> {
    engine: &'a dyn Engine,
    options: ScoreOptions,
    cancel: Arc<AtomicBool>,
}

impl<'a> Studio<'a> {
    pub fn new(engine: &'a dyn Engine) -> Studio<'a> {
        Studio {
            engine,
            options: ScoreOptions::default(),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The three pauses and the footnote rule are the reader's own settings;
    /// they belong to the score, so they are set here and nowhere else.
    #[must_use]
    pub fn with_options(mut self, options: ScoreOptions) -> Studio<'a> {
        self.options = options;
        self
    }

    /// Share the flag with whoever will set it. Handed out rather than owned
    /// privately so the shell can stop a run from the thread the reader is on.
    #[must_use]
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Studio<'a> {
        self.cancel = cancel;
        self
    }

    /// The flag this run watches, so a caller can keep it and stop the run.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    /// Stop this run at the next utterance boundary.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn stopping(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Render `book_id` in `voice`, chapter by chapter, writing each chapter's
    /// audio and timings as it finishes and keeping `narration_state` current
    /// throughout so the interface has something true to show at every moment.
    ///
    /// Returns the status it ended on. A voice that refuses is not an error
    /// here: it is a [`NarrationState::Failed`] status carrying the voice's own
    /// sentence, because that is what the reader has to be shown either way.
    /// Only the library failing underneath is an `Err`.
    pub fn narrate(
        &self,
        library: &mut Library,
        book_id: &str,
        voice: &str,
    ) -> Result<NarrationStatus> {
        let manifest = library.manifest(book_id)?;
        let language = manifest.meta.language.clone().unwrap_or_default();
        let mut status = NarrationStatus {
            book_id: book_id.to_string(),
            state: NarrationState::Rendering,
            done: 0,
            total: manifest.chapter_lengths.len(),
            seconds: 0.0,
            voice: Some(voice.to_string()),
            message: None,
        };
        library.set_narration_status(&status)?;

        // One rate for the whole book. A book resumed with a different voice —
        // or a cloud voice that answers at 24 kHz where the neural one answered
        // at 22.05 — is joined at the rate the book already has, so no chapter
        // plays back at the wrong pitch.
        let mut rate = library.narration_rate(book_id)?.unwrap_or_default();
        let mut halt = None;

        for chapter in 0..status.total {
            if self.stopping() {
                halt = Some(Halt::Stopped);
                break;
            }
            let html = library.chapter_source(book_id, chapter)?;
            let utterances = score(&html, &language, &self.options);

            // A chapter with nothing to say — a plate, a blank leaf — is
            // finished the moment it is looked at, and holds no audio at all.
            if utterances.is_empty() {
                library.clear_narration_chapter(book_id, chapter)?;
                status.done += 1;
                library.set_narration_status(&status)?;
                continue;
            }

            if let Some(seconds) = kept(library, book_id, chapter, voice, utterances.len())? {
                status.done += 1;
                status.seconds += seconds;
                library.set_narration_status(&status)?;
                continue;
            }

            let (audio, timings, stopped) = self.render(&utterances, voice, rate);
            if rate == 0 {
                rate = audio.rate;
            }
            status.seconds += audio.seconds();
            if !audio.is_empty() {
                library.set_audio(book_id, chapter, voice, &audio)?;
                library.set_timings(book_id, chapter, &timings)?;
            }
            if stopped.is_none() {
                status.done += 1;
            }
            library.set_narration_status(&status)?;
            if stopped.is_some() {
                halt = stopped;
                break;
            }
        }

        match halt {
            None => status.state = NarrationState::Ready,
            Some(Halt::Failed(sentence)) => {
                status.state = NarrationState::Failed;
                status.message = Some(sentence);
            }
            Some(Halt::Stopped) => {
                // Stopped before a single chapter was made: there is nothing to
                // keep and nothing to resume, so the book is back to having no
                // narration rather than an empty one.
                if library.narrated_chapters(book_id)?.is_empty() {
                    library.clear_narration(book_id)?;
                    return Ok(NarrationStatus {
                        state: NarrationState::None,
                        done: 0,
                        seconds: 0.0,
                        voice: None,
                        ..status
                    });
                }
                status.state = NarrationState::Queued;
                status.message = Some(format!(
                    "stopped after {} of {} chapters",
                    status.done, status.total
                ));
            }
        }
        library.set_narration_status(&status)?;
        Ok(status)
    }

    /// One chapter, spoken utterance by utterance and joined into one run of
    /// audio, with a timing for every utterance.
    ///
    /// `rate` is the rate the book is already being joined at, or zero when
    /// this is the first audio of the book, in which case the first voice to
    /// answer sets it.
    fn render(
        &self,
        utterances: &[Utterance],
        voice: &str,
        rate: u32,
    ) -> (Pcm, Vec<Timing>, Option<Halt>) {
        let mut rate = rate;
        let mut run: Vec<i16> = Vec::new();
        let mut timings = Vec::with_capacity(utterances.len());
        let mut halt = None;

        for utterance in utterances {
            if self.stopping() {
                halt = Some(Halt::Stopped);
                break;
            }
            let spoken = match self.engine.speak(utterance, voice) {
                Ok(spoken) => spoken,
                Err(refusal) => {
                    halt = Some(Halt::Failed(refusal.to_string()));
                    break;
                }
            };
            if rate == 0 {
                rate = spoken.rate;
            }
            let fade = ms_samples(CROSSFADE_MS, rate);

            let at = join(&mut run, &to_rate(&spoken, rate).samples, fade);
            let ends = run.len();
            // The pause is made here, never asked for. A voice handed nothing
            // to say says something.
            let pause = Pcm::silence(utterance.pause_after_ms, rate);
            join(&mut run, &pause.samples, fade);

            timings.push(Timing {
                start: utterance.start,
                end: utterance.end,
                at: seconds_of(at, rate),
                seconds: seconds_of(ends.saturating_sub(at), rate),
            });
        }

        (Pcm { samples: run, rate }, timings, halt)
    }
}

/// The seconds already rendered for this chapter, when what is stored can be
/// kept: made by this voice, and holding a timing for every utterance of the
/// score. A chapter cut short by a stop or a refusal has fewer timings than the
/// score has utterances, which is how it is recognised and re-rendered.
fn kept(
    library: &Library,
    book_id: &str,
    chapter: usize,
    voice: &str,
    wanted: usize,
) -> Result<Option<f64>> {
    let Some(rendered) = library.narration(book_id, chapter)? else {
        return Ok(None);
    };
    if rendered.voice != voice || library.timings(book_id, chapter)?.len() != wanted {
        return Ok(None);
    }
    Ok(Some(rendered.seconds))
}

/* ---- Joining ------------------------------------------------------------ */

/// Append `next` to `run` without a click at the seam, and answer where in
/// `run` the appended audio begins.
///
/// The last `fade` samples of `run` are ramped down to silence and the first
/// `fade` of `next` are ramped up from it; then the two are butted together.
/// Both sides of the seam are exactly zero, so there is no step to hear.
///
/// This is deliberately not an overlap-add. An overlap would take `fade`
/// milliseconds out of every seam, which is to say out of every pause the
/// reader configured — a 250 ms sentence pause would come out at 240, a chapter
/// would be shorter than the sum of what went into it, and every timing after
/// the first would be a little early. Ramping inside the two pieces costs no
/// time at all, so the arithmetic is exact.
///
/// The cost is five milliseconds of quietening at each end of an utterance.
/// What is on the other side of that seam is almost always the pause, where
/// nothing is being quietened but silence; a click is audible everywhere.
fn join(run: &mut Vec<i16>, next: &[i16], fade: usize) -> usize {
    if next.is_empty() {
        return run.len();
    }
    let start = run.len();
    if start == 0 {
        run.extend_from_slice(next);
        return 0;
    }
    let ramp = fade.min(start).min(next.len());
    fade_out(&mut run[start - ramp..]);
    run.extend_from_slice(next);
    fade_in(&mut run[start..start + ramp]);
    start
}

/// Ramp `edge` down so that it ends at exactly zero.
fn fade_out(edge: &mut [i16]) {
    let last = edge.len().saturating_sub(1);
    for (at, sample) in edge.iter_mut().enumerate() {
        let weight = if last == 0 {
            0.0
        } else {
            (last - at) as f32 / last as f32
        };
        *sample = clamp(f32::from(*sample) * weight);
    }
}

/// The mirror of [`fade_out`]: ramp `edge` up from exactly zero.
fn fade_in(edge: &mut [i16]) {
    let last = edge.len().saturating_sub(1);
    for (at, sample) in edge.iter_mut().enumerate() {
        let weight = if last == 0 {
            0.0
        } else {
            at as f32 / last as f32
        };
        *sample = clamp(f32::from(*sample) * weight);
    }
}

/* ---- Rates -------------------------------------------------------------- */

/// Put `pcm` at `rate`.
///
/// The interpolation is **linear**, and is stated as linear rather than
/// described as resampling: each output sample is read off the straight line
/// between the two input samples either side of it. It is not band limited and
/// does not pretend to be. What it is for is the case where one book is read by
/// voices that answer at different rates — 22.05 kHz from a model on disk,
/// 24 kHz from a service — where the alternative is a chapter that plays back
/// at the wrong pitch. For that, plain and predictable beats clever.
fn to_rate(pcm: &Pcm, rate: u32) -> Pcm {
    if pcm.rate == rate || pcm.rate == 0 || rate == 0 || pcm.samples.is_empty() {
        return Pcm {
            samples: pcm.samples.clone(),
            rate,
        };
    }
    let step = f64::from(pcm.rate) / f64::from(rate);
    let count = (pcm.samples.len() as f64 / step).round() as usize;
    let mut samples = Vec::with_capacity(count);
    for out in 0..count {
        let position = out as f64 * step;
        let left = position.floor();
        let fraction = position - left;
        let left = left as usize;
        let before = pcm.samples.get(left).copied().unwrap_or_default();
        let after = pcm.samples.get(left + 1).copied().unwrap_or(before);
        let value = f64::from(before) + (f64::from(after) - f64::from(before)) * fraction;
        samples.push(clamp(value as f32));
    }
    Pcm { samples, rate }
}

/// Samples in `ms` milliseconds at `rate`.
fn ms_samples(ms: u32, rate: u32) -> usize {
    (u64::from(rate) * u64::from(ms) / 1_000) as usize
}

/// A sample count as seconds. Zero when there is no rate, rather than a
/// division by zero.
fn seconds_of(samples: usize, rate: u32) -> f64 {
    if rate == 0 {
        return 0.0;
    }
    samples as f64 / f64::from(rate)
}

/// Back to 16-bit, saturating. A sum past full scale should be loud, not
/// inverted.
fn clamp(value: f32) -> i16 {
    if value.is_nan() {
        return 0;
    }
    value
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BookMeta, Chapter, ParsedBook};
    use crate::narrate::voice::{Fetch, SpeechError, Voice, VoiceKind};
    use std::cell::RefCell;

    const VOICE: &str = "neural:test-tone";
    const RATE: u32 = 24_000;
    /// Samples in one cycle of the test tone. A whole number of them fits in
    /// every utterance, so the tone begins and ends on a zero and the joins can
    /// be reasoned about exactly.
    const PERIOD: usize = 60;
    /// Cycles of tone per character of text.
    const PER_CHAR: usize = 1;

    /// A voice that says nothing and is entirely predictable: a tone whose
    /// length follows the text it was handed, beginning and ending at zero.
    ///
    /// It also keeps the book of what it was asked to say, which is how the
    /// tests check that a resumed run does not re-speak a finished chapter and
    /// that no pause was ever spoken.
    struct Tone {
        rate: u32,
        /// From this call on, the voice answers at a different rate — a second
        /// engine taking over a book part way.
        switch: Option<(usize, u32)>,
        /// The call that refuses.
        refuse_at: Option<usize>,
        /// The call during which the reader presses stop.
        stop_at: Option<usize>,
        stop: Arc<AtomicBool>,
        said: RefCell<Vec<String>>,
    }

    impl Tone {
        fn new() -> Tone {
            Tone {
                rate: RATE,
                switch: None,
                refuse_at: None,
                stop_at: None,
                stop: Arc::new(AtomicBool::new(false)),
                said: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> usize {
            self.said.borrow().len()
        }
    }

    /// How long the tone for `text` is: a whole number of cycles, plus the one
    /// sample that makes it end on a zero as well as begin on one.
    fn tone_samples(text: &str) -> usize {
        text.chars().count() * PER_CHAR * PERIOD + 1
    }

    fn tone(text: &str, rate: u32) -> Pcm {
        let count = tone_samples(text);
        let samples = (0..count)
            .map(|at| {
                let phase = std::f64::consts::TAU * (at % PERIOD) as f64 / PERIOD as f64;
                (phase.sin() * 12_000.0).round() as i16
            })
            .collect();
        Pcm { samples, rate }
    }

    impl Engine for Tone {
        fn voices(&self) -> Vec<Voice> {
            vec![Voice {
                id: VOICE.to_string(),
                name: "Tone".to_string(),
                languages: vec!["en".to_string()],
                kind: VoiceKind::Neural,
                note: "a test fixture".to_string(),
                download: Some(Fetch {
                    bytes: 0,
                    installed: true,
                }),
            }]
        }

        fn speak(&self, utterance: &Utterance, voice: &str) -> crate::narrate::voice::Result<Pcm> {
            if voice != VOICE {
                return Err(SpeechError::NoSuchVoice(voice.to_string()));
            }
            let call = self.said.borrow().len();
            self.said.borrow_mut().push(utterance.text.clone());
            if self.refuse_at == Some(call) {
                return Err(SpeechError::Unreachable {
                    detail: "the studio lost the model".to_string(),
                });
            }
            if self.stop_at == Some(call) {
                self.stop.store(true, Ordering::SeqCst);
            }
            let rate = match self.switch {
                Some((from, other)) if call >= from => other,
                _ => self.rate,
            };
            Ok(tone(&utterance.text, rate))
        }
    }

    fn studio<'a>(engine: &'a Tone) -> Studio<'a> {
        Studio::new(engine).with_cancel(Arc::clone(&engine.stop))
    }

    fn chapter(title: &str, body: &str) -> Chapter {
        Chapter {
            id: title.to_string(),
            title: Some(title.to_string()),
            html: body.to_string(),
        }
    }

    fn book(chapters: Vec<Chapter>) -> ParsedBook {
        ParsedBook {
            meta: BookMeta {
                title: "A Book Read Aloud".to_string(),
                authors: vec!["Nobody".to_string()],
                language: Some("en".to_string()),
                publisher: None,
                description: None,
                published: None,
                identifier: None,
            },
            format: crate::Format::Epub,
            toc: vec![],
            chapters,
            cover: None,
            resources: vec![],
        }
    }

    /// Two paragraphs of four sentences, which the score cuts into utterances
    /// with sentence pauses inside a paragraph and a paragraph pause between.
    fn prose() -> ParsedBook {
        book(vec![
            chapter(
                "One",
                "<p>The house was quiet. The world was calm.</p>\
                 <p>She read on. The page turned itself.</p>",
            ),
            chapter("Two", "<p>Morning came late. Nobody minded it.</p>"),
            chapter("Three", "<p>And that was the end of it.</p>"),
        ])
    }

    fn library_with(parsed: &ParsedBook) -> (Library, String) {
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library.insert(parsed, "aloud.epub", b"").expect("insert");
        (library, id)
    }

    fn scored(library: &Library, id: &str, chapter: usize) -> Vec<Utterance> {
        score(
            &library.chapter_source(id, chapter).expect("chapter"),
            "en",
            &ScoreOptions::default(),
        )
    }

    /// What the joined length of a chapter must be: every piece of audio, less
    /// one overlap per seam. Written out here rather than taken from the studio
    /// so the test and the code can disagree.
    fn expected_samples(utterances: &[Utterance]) -> usize {
        utterances
            .iter()
            .map(|utterance| {
                tone_samples(&utterance.text) + ms_samples(utterance.pause_after_ms, RATE)
            })
            .sum()
    }

    #[test]
    fn a_whole_book_is_rendered_chapter_by_chapter() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        let status = studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        assert_eq!(status.state, NarrationState::Ready);
        assert_eq!(status.done, 3);
        assert_eq!(status.total, 3);
        assert_eq!(status.voice.as_deref(), Some(VOICE));
        assert!(status.message.is_none());
        assert!(status.seconds > 0.0);

        // The status the interface polls says the same thing.
        let polled = library.narration_status(&id).expect("status");
        assert_eq!(polled, status);

        for chapter in 0..3 {
            let utterances = scored(&library, &id, chapter);
            assert!(!utterances.is_empty(), "chapter {chapter} has prose");
            let audio = library
                .audio(&id, chapter)
                .expect("audio")
                .expect("a rendered chapter");
            assert_eq!(audio.rate, RATE);
            assert_eq!(
                audio.samples.len(),
                expected_samples(&utterances),
                "chapter {chapter} is every utterance and every pause, whole"
            );
        }

        // Nothing was asked to speak a pause, and nothing was asked twice.
        let said = engine.said.borrow();
        let utterances: usize = (0..3).map(|c| scored(&library, &id, c).len()).sum();
        assert_eq!(
            said.len(),
            utterances,
            "one call per utterance, and no more"
        );
        assert!(
            said.iter().all(|text| !text.trim().is_empty()),
            "silence is generated, never spoken"
        );
    }

    #[test]
    fn the_timings_address_the_text_the_utterances_came_from() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        let utterances = scored(&library, &id, 0);
        let timings = library.timings(&id, 0).expect("timings");
        assert_eq!(timings.len(), utterances.len());

        let mut at = 0usize;
        for (index, (timing, utterance)) in timings.iter().zip(&utterances).enumerate() {
            assert_eq!(timing.start, utterance.start, "utterance {index}");
            assert_eq!(timing.end, utterance.end, "utterance {index}");
            assert!(timing.end > timing.start);

            let spoken = tone_samples(&utterance.text);
            assert!(
                (timing.at - seconds_of(at, RATE)).abs() < 1e-9,
                "at {index}"
            );
            assert!(
                (timing.seconds - seconds_of(spoken, RATE)).abs() < 1e-9,
                "length {index}"
            );

            at += spoken + ms_samples(utterance.pause_after_ms, RATE);
        }

        // Each span lands inside the chapter's own text, and they run forward.
        let text = crate::sanitize::text_of(&library.chapter_source(&id, 0).expect("chapter"));
        let length = text.chars().count();
        for pair in timings.windows(2) {
            assert!(pair[0].at + pair[0].seconds <= pair[1].at + 1e-9);
            assert!(pair[0].end <= length && pair[1].end <= length);
        }
    }

    #[test]
    fn the_pause_between_two_sentences_is_real_silence() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        let audio = library.audio(&id, 0).expect("audio").expect("a chapter");
        let utterances = scored(&library, &id, 0);
        let timings = library.timings(&id, 0).expect("timings");

        let mut found = 0;
        for (timing, utterance) in timings.iter().zip(&utterances) {
            let pause = ms_samples(utterance.pause_after_ms, RATE);
            if pause == 0 {
                continue;
            }
            found += 1;
            // The silence begins where the utterance ended and runs for the
            // whole of the pause: the ramps at the seam are made inside the
            // speech, so they take nothing off it.
            let from = ((timing.at + timing.seconds) * f64::from(RATE)).round() as usize;
            let to = from + pause;
            assert!(
                audio.samples[from..to].iter().all(|sample| *sample == 0),
                "the pause after {:?} is silence, not held tone",
                utterance.text
            );
        }
        assert!(found >= 3, "a chapter of four sentences has pauses in it");
    }

    #[test]
    fn a_seam_does_not_step() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        let audio = library.audio(&id, 0).expect("audio").expect("a chapter");
        // The tone moves by at most this much between neighbouring samples; a
        // butt join at a sentence boundary would move by far more, which is the
        // click. Nothing in the joined chapter may exceed it.
        let steepest = (0..PERIOD)
            .map(|at| {
                let a = (std::f64::consts::TAU * at as f64 / PERIOD as f64).sin();
                let b = (std::f64::consts::TAU * (at + 1) as f64 / PERIOD as f64).sin();
                ((a - b).abs() * 12_000.0).round() as i32
            })
            .max()
            .unwrap_or_default();
        assert!(steepest > 0);

        let worst = audio
            .samples
            .windows(2)
            .map(|pair| (i32::from(pair[0]) - i32::from(pair[1])).abs())
            .max()
            .unwrap_or_default();
        assert!(
            worst <= steepest,
            "a join stepped by {worst}, more than the tone itself ever does ({steepest})"
        );
    }

    #[test]
    fn stopping_keeps_what_was_rendered_and_asking_again_carries_on() {
        let (mut library, id) = library_with(&prose());
        let first_chapter = {
            let mut probe = Library::open_in_memory().expect("library opens");
            let probe_id = probe.insert(&prose(), "aloud.epub", b"").expect("insert");
            scored(&probe, &probe_id, 0).len()
        };
        assert!(
            first_chapter >= 2,
            "the first chapter has several utterances"
        );

        // Stop one utterance into the second chapter.
        let mut engine = Tone::new();
        engine.stop_at = Some(first_chapter);
        let stopped = studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        assert_eq!(stopped.state, NarrationState::Queued);
        assert_eq!(stopped.done, 1, "only the first chapter finished");
        assert_eq!(
            stopped.message.as_deref(),
            Some("stopped after 1 of 3 chapters")
        );
        assert_eq!(engine.calls(), first_chapter + 1);
        assert_eq!(
            library.narrated_chapters(&id).expect("chapters"),
            vec![0, 1],
            "the finished chapter and the half-finished one are both kept"
        );
        assert_eq!(
            library.timings(&id, 1).expect("timings").len(),
            1,
            "and the half-finished one says how far it got"
        );

        // Asking again finishes the book without re-speaking chapter one.
        let before = engine.calls();
        let again = Tone::new();
        let finished = studio(&again)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs again");
        assert_eq!(finished.state, NarrationState::Ready);
        assert_eq!(finished.done, 3);
        assert!(finished.message.is_none());

        let second = scored(&library, &id, 1).len();
        let third = scored(&library, &id, 2).len();
        assert_eq!(
            again.calls(),
            second + third,
            "the finished chapter was not spoken twice; the cut-short one was redone whole"
        );
        assert_eq!(before, first_chapter + 1);

        for chapter in 0..3 {
            let utterances = scored(&library, &id, chapter);
            let audio = library
                .audio(&id, chapter)
                .expect("audio")
                .expect("a chapter");
            assert_eq!(audio.samples.len(), expected_samples(&utterances));
            assert_eq!(
                library.timings(&id, chapter).expect("timings").len(),
                utterances.len()
            );
        }
    }

    #[test]
    fn stopping_before_anything_was_made_leaves_no_narration() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        engine.stop.store(true, Ordering::SeqCst);
        let status = studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        assert_eq!(status.state, NarrationState::None);
        assert_eq!(status.done, 0);
        assert_eq!(status.total, 3);
        assert!(status.voice.is_none());
        assert_eq!(engine.calls(), 0);
        assert_eq!(
            library.narration_status(&id).expect("status").state,
            NarrationState::None
        );
        assert!(library.narrated_chapters(&id).expect("chapters").is_empty());
    }

    #[test]
    fn a_voice_that_refuses_says_so_and_keeps_the_half_it_made() {
        let (mut library, id) = library_with(&prose());
        let mut engine = Tone::new();
        engine.refuse_at = Some(2);
        let status = studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        assert_eq!(status.state, NarrationState::Failed);
        assert_eq!(status.done, 0);
        let sentence = status.message.expect("a sentence for the reader");
        assert!(sentence.contains("lost the model"), "{sentence}");
        assert!(!sentence.contains("SpeechError"), "{sentence}");

        assert_eq!(
            library.timings(&id, 0).expect("timings").len(),
            2,
            "the two utterances that were made are kept"
        );
        assert!(library.audio(&id, 1).expect("audio").is_none());

        // And what was kept is re-made when the voice is well again, because
        // its timings do not cover the whole chapter.
        let again = Tone::new();
        let finished = studio(&again)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs again");
        assert_eq!(finished.state, NarrationState::Ready);
        assert_eq!(
            library.timings(&id, 0).expect("timings").len(),
            scored(&library, &id, 0).len()
        );
    }

    #[test]
    fn a_book_read_at_two_rates_comes_out_at_one() {
        let (mut library, id) = library_with(&prose());
        let mut engine = Tone::new();
        // The voice answers at 16 kHz from the third utterance on.
        engine.switch = Some((2, 16_000));
        let status = studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");
        assert_eq!(status.state, NarrationState::Ready);

        for chapter in 0..3 {
            let audio = library
                .audio(&id, chapter)
                .expect("audio")
                .expect("a chapter");
            assert_eq!(audio.rate, RATE, "the whole book is at one rate");
        }

        // The resampled utterance is longer in samples by the ratio of the
        // rates, which is what keeps its pitch and its pace right.
        let utterances = scored(&library, &id, 0);
        let stretched: usize = utterances
            .iter()
            .enumerate()
            .map(|(index, utterance)| {
                let made = tone_samples(&utterance.text);
                if index >= 2 {
                    (made as f64 * f64::from(RATE) / 16_000.0).round() as usize
                } else {
                    made
                }
            })
            .sum();
        let audio = library.audio(&id, 0).expect("audio").expect("a chapter");
        let pauses: usize = utterances
            .iter()
            .map(|u| ms_samples(u.pause_after_ms, RATE))
            .sum();
        // Within one seam's worth per join: the trimming and the overlaps are
        // checked exactly elsewhere.
        let seams = ms_samples(CROSSFADE_MS, RATE) * 2 * utterances.len();
        let joined = stretched + pauses;
        assert!(
            audio.samples.len() + seams >= joined && audio.samples.len() <= joined,
            "{} samples for {joined} of audio",
            audio.samples.len()
        );
    }

    #[test]
    fn clearing_a_book_takes_every_row_with_it() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");
        assert!(!library.narrated_chapters(&id).expect("chapters").is_empty());

        library.clear_narration(&id).expect("cleared");
        assert!(library.narrated_chapters(&id).expect("chapters").is_empty());
        for chapter in 0..3 {
            assert!(library.audio(&id, chapter).expect("audio").is_none());
            assert!(library.timings(&id, chapter).expect("timings").is_empty());
            assert!(library.narration(&id, chapter).expect("row").is_none());
        }
        let status = library.narration_status(&id).expect("status");
        assert_eq!(status.state, NarrationState::None);
        assert_eq!(status.done, 0);
        assert_eq!(status.total, 3);
        assert!(status.voice.is_none());
        assert!(status.message.is_none());
        assert_eq!(status.seconds, 0.0);

        // And it can be rendered again from nothing.
        let again = Tone::new();
        assert_eq!(
            studio(&again)
                .narrate(&mut library, &id, VOICE)
                .expect("narration runs")
                .state,
            NarrationState::Ready
        );
    }

    #[test]
    fn a_chapter_with_nothing_to_say_holds_no_audio() {
        let parsed = book(vec![
            chapter("Plate", "<figure><img src=\"res:plate.png\"></figure>"),
            chapter("One", "<p>The rest of the book is words.</p>"),
        ]);
        let (mut library, id) = library_with(&parsed);
        let engine = Tone::new();
        let status = studio(&engine)
            .narrate(&mut library, &id, VOICE)
            .expect("narration runs");

        assert_eq!(status.state, NarrationState::Ready);
        assert_eq!(status.done, 2, "a plate is finished the moment it is seen");
        assert!(library.audio(&id, 0).expect("audio").is_none());
        assert!(library.timings(&id, 0).expect("timings").is_empty());
        assert!(library.audio(&id, 1).expect("audio").is_some());
        assert_eq!(library.narrated_chapters(&id).expect("chapters"), vec![1]);
    }

    #[test]
    fn an_unknown_voice_fails_the_book_rather_than_the_process() {
        let (mut library, id) = library_with(&prose());
        let engine = Tone::new();
        let status = studio(&engine)
            .narrate(
                &mut library,
                &id,
                "system:com.apple.voice.compact.en-US.Samantha",
            )
            .expect("narration runs");
        assert_eq!(status.state, NarrationState::Failed);
        assert!(status
            .message
            .expect("a sentence")
            .contains("no voice on this machine"));
        assert!(library.narrated_chapters(&id).expect("chapters").is_empty());

        assert!(studio(&engine)
            .narrate(&mut library, "no-such-book", VOICE)
            .is_err());
    }

    #[test]
    fn a_seam_is_ramped_to_zero_and_costs_no_time() {
        // Two blocks that would step by 20,000 if butted together.
        let rising = vec![10_000i16; 40];
        let falling = vec![-10_000i16; 40];
        let mut run = rising.clone();
        let at = join(&mut run, &falling, 8);
        assert_eq!(at, 40, "the appended audio begins where the run ended");
        assert_eq!(
            run.len(),
            rising.len() + falling.len(),
            "a join takes nothing off either side"
        );
        assert_eq!(run[39], 0, "the outgoing side ends at silence");
        assert_eq!(run[40], 0, "the incoming side begins at silence");
        let worst = run
            .windows(2)
            .map(|pair| (i32::from(pair[0]) - i32::from(pair[1])).abs())
            .max()
            .unwrap_or_default();
        assert!(
            worst <= 10_000 / 7 + 1,
            "the step was spread over the ramp, not left as a click: {worst}"
        );

        // Ramping the tail of a run that is already silent changes nothing.
        let mut ends_at_zero = vec![10_000i16, 0, 0, 0];
        let start = join(&mut ends_at_zero, &[0, 0, 5_000, 10_000], 2);
        assert_eq!(start, 4);
        assert_eq!(ends_at_zero, vec![10_000, 0, 0, 0, 0, 0, 5_000, 10_000]);

        // Nothing joined to nothing is nothing, and neither side is dropped.
        let mut empty: Vec<i16> = Vec::new();
        assert_eq!(join(&mut empty, &[], 4), 0);
        assert!(empty.is_empty());
        assert_eq!(join(&mut empty, &[1, 2, 3], 4), 0);
        assert_eq!(empty, vec![1, 2, 3]);
        assert_eq!(join(&mut empty, &[], 4), 3);
        assert_eq!(empty, vec![1, 2, 3]);
    }

    #[test]
    fn resampling_is_linear_and_keeps_the_length_in_seconds() {
        let source = Pcm {
            samples: (0..1_000)
                .map(|at| ((at % 100) * 300 - 15_000) as i16)
                .collect(),
            rate: 16_000,
        };
        let doubled = to_rate(&source, 32_000);
        assert_eq!(doubled.rate, 32_000);
        assert_eq!(doubled.samples.len(), 2_000);
        assert!((doubled.seconds() - source.seconds()).abs() < 0.001);

        // Halfway between two input samples is the average of them, which is
        // what "linear" means.
        assert_eq!(doubled.samples[0], source.samples[0]);
        assert_eq!(
            doubled.samples[1],
            ((i32::from(source.samples[0]) + i32::from(source.samples[1])) / 2) as i16
        );

        let same = to_rate(&source, 16_000);
        assert_eq!(same.samples, source.samples);
        let rateless = to_rate(&Pcm::default(), 24_000);
        assert!(rateless.samples.is_empty());
        assert_eq!(rateless.rate, 24_000);
    }

    #[test]
    fn the_status_and_the_timings_serialise_the_way_the_interface_reads_them() {
        let sent = serde_json::to_value(NarrationStatus {
            book_id: "abc".to_string(),
            state: NarrationState::Rendering,
            done: 4,
            total: 31,
            seconds: 903.5,
            voice: Some(VOICE.to_string()),
            message: None,
        })
        .expect("a status serialises");
        assert_eq!(sent["book_id"], "abc");
        assert_eq!(sent["state"], "rendering");
        assert_eq!(sent["done"], 4);
        assert_eq!(sent["total"], 31);
        assert_eq!(sent["seconds"], 903.5);
        assert_eq!(sent["voice"], VOICE);
        assert!(sent["message"].is_null());
        assert_eq!(
            sent.as_object().expect("an object").len(),
            7,
            "exactly the fields src/types.ts declares"
        );

        for (state, name) in [
            (NarrationState::None, "none"),
            (NarrationState::Queued, "queued"),
            (NarrationState::Rendering, "rendering"),
            (NarrationState::Ready, "ready"),
            (NarrationState::Failed, "failed"),
        ] {
            assert_eq!(serde_json::to_value(state).expect("a state"), name);
        }

        let timing = serde_json::to_value(Timing {
            start: 12,
            end: 48,
            at: 3.25,
            seconds: 1.5,
        })
        .expect("a timing serialises");
        assert_eq!(timing["start"], 12);
        assert_eq!(timing["end"], 48);
        assert_eq!(timing["at"], 3.25);
        assert_eq!(timing["seconds"], 1.5);
        assert_eq!(timing.as_object().expect("an object").len(), 4);
    }
}
