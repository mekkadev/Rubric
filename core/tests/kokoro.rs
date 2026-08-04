//! Speaks a line through a real Kokoro install and writes it to a WAV, so the
//! result can be listened to rather than only asserted about.
//!
//! Wants the network and about 92 MB of disk, so it is ignored by default:
//!
//!     VOICES=/tmp/voices cargo test -p rubric-core --test kokoro -- --ignored --nocapture

use rubric_core::narrate::neural::{Neural, REGISTRY};
use rubric_core::narrate::score::{Utterance, UtteranceKind};
use rubric_core::narrate::voice::Engine;

const LINE: &str = "They were indeed a queer-looking party that assembled on the bank: the \
                    birds with draggled feathers, the animals with their fur clinging close to \
                    them, and all dripping wet, cross, and uncomfortable.";

fn utterance(text: &str, lang: &str) -> Utterance {
    Utterance {
        text: text.to_string(),
        lang: lang.to_string(),
        start: 0,
        end: text.chars().count(),
        emphasis: false,
        kind: UtteranceKind::Prose,
        pause_after_ms: 0,
    }
}

#[test]
#[ignore]
fn speaks() {
    let dir = std::path::PathBuf::from(
        std::env::var("VOICES").expect("set VOICES to a directory to install into"),
    );
    let engine = Neural::new(&dir);

    let wanted: Vec<_> = REGISTRY
        .iter()
        .filter(|model| model.id.starts_with("kokoro-"))
        .take(2)
        .collect();
    assert!(!wanted.is_empty(), "kokoro is in the registry");

    for model in wanted {
        let started = std::time::Instant::now();
        engine.install(&model.voice_id()).expect("install");
        println!("{:<20} installed in {:?}", model.id, started.elapsed());

        let started = std::time::Instant::now();
        let pcm = engine
            .speak(&utterance(LINE, model.languages[0]), &model.voice_id())
            .expect("speak");
        let took = started.elapsed();

        assert!(!pcm.samples.is_empty(), "{} produced no audio", model.id);
        assert_eq!(pcm.rate, 24_000, "kokoro speaks at 24 kHz");

        let peak = pcm
            .samples
            .iter()
            .map(|s| i32::from(*s).abs())
            .max()
            .unwrap_or(0);
        let seconds = pcm.seconds();
        println!(
            "{:<20} {:.2}s of audio in {:.2}s ({:.1}x real time), peak {peak}",
            model.id,
            seconds,
            took.as_secs_f64(),
            seconds / took.as_secs_f64(),
        );

        // A line of that length is several seconds of speech in any voice, and
        // a model that loaded but said nothing would still return samples.
        assert!(seconds > 4.0, "{} said too little: {seconds:.2}s", model.id);
        assert!(peak > 1_000, "{} is silent", model.id);

        write_wav(
            &dir.join(format!("{}.wav", model.id)),
            &pcm.samples,
            pcm.rate,
        );
    }
}

/// Long enough to cross Kokoro's 510-token limit, so the piecing is exercised
/// rather than assumed.
#[test]
#[ignore]
fn speaks_past_the_token_limit() {
    let dir = std::path::PathBuf::from(
        std::env::var("VOICES").expect("set VOICES to a directory to install into"),
    );
    let engine = Neural::new(&dir);
    let model = REGISTRY
        .iter()
        .find(|model| model.id.starts_with("kokoro-"))
        .expect("a kokoro voice");
    engine.install(&model.voice_id()).expect("install");

    let long = [LINE; 6].join(" ");
    let short = engine
        .speak(&utterance(LINE, model.languages[0]), &model.voice_id())
        .expect("speak the short line");
    let whole = engine
        .speak(&utterance(&long, model.languages[0]), &model.voice_id())
        .expect("speak the long line");

    println!(
        "one line {:.2}s, six lines {:.2}s",
        short.seconds(),
        whole.seconds()
    );
    // Six times the text is more than four times the audio unless pieces were
    // dropped at the seams.
    assert!(
        whole.seconds() > short.seconds() * 4.0,
        "the long line lost pieces: {:.2}s against {:.2}s",
        whole.seconds(),
        short.seconds()
    );
    write_wav(&dir.join("kokoro-long.wav"), &whole.samples, whole.rate);
}

fn write_wav(path: &std::path::Path, samples: &[i16], rate: u32) {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, out).expect("write the wav");
    println!("wrote {}", path.display());
}
