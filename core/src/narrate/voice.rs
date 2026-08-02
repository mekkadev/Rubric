//! The voices, and what they all have in common.
//!
//! Three engines can speak, and they are three different kinds of thing: the
//! system voice belongs to the machine, a neural voice is a file on disk that
//! this crate runs, a cloud voice is somebody else's computer at the end of a
//! POST. What they share is small enough to write down here — a [`Voice`] the
//! reader chooses from and a [`Pcm`] that comes back — and that is the whole of
//! the [`Engine`] trait.
//!
//! Nothing in this module decides *what* is said. That was settled by
//! [`crate::narrate::score`] and [`crate::narrate::speakable`] before any voice
//! was asked, which is the point of the whole arrangement: a synthesiser reads
//! the string it is handed, so the string is where the work is. An
//! [`Utterance`] arrives here already speakable, already in one language,
//! already carrying the silence that should follow it.
//!
//! # Sample format
//!
//! One format crosses this boundary: signed 16-bit mono, at whatever rate the
//! voice produced. Mono because a narrator has one mouth; 16-bit because that
//! is what every container this product writes wants and what every engine here
//! can be asked for directly. Resampling, mixing and the silence between
//! utterances belong to whoever assembles a chapter, not here.

use std::io::Cursor;

use serde::{Deserialize, Serialize};

use crate::narrate::score::Utterance;

/* ---- What the reader chooses from --------------------------------------- */

/// Where a voice comes from, which is also what it costs. Mirrors `VoiceKind`
/// in `src/types.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceKind {
    /// Spoken by macOS, through the interface. Free, offline, and the one every
    /// reader already has.
    System,
    /// Run here, from a model file on disk. Free and offline once fetched.
    Neural,
    /// Somebody else's service, with the reader's own key. The best voices are
    /// here and so is the bill.
    Cloud,
}

/// What a voice must be fetched before it can speak. Mirrors the `download`
/// field of `Voice` in `src/types.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetch {
    /// Size of the model file, so the reader is asked with a number in front of
    /// them rather than after the fact.
    pub bytes: u64,
    pub installed: bool,
}

/// One voice, as the reader is offered it. Mirrors `Voice` in `src/types.ts`
/// field for field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voice {
    /// Unique across every engine, because the reader's setting is one string.
    /// Prefixed by the engine that owns it: `system:`, `neural:`, `cloud:`.
    pub id: String,
    pub name: String,
    /// BCP-47 tags it speaks well. A voice is never offered for a language it
    /// cannot hold — an English voice reading Russian is the worst thing this
    /// feature can do.
    pub languages: Vec<String>,
    pub kind: VoiceKind,
    /// Stated plainly to the reader: "on this Mac", "60 MB to download",
    /// "needs an OpenAI key".
    pub note: String,
    /// Set for a voice that must be fetched before it can speak.
    pub download: Option<Fetch>,
}

impl Voice {
    /// Whether this voice should be offered for a passage in `lang`.
    ///
    /// Matching is on the primary subtag and nothing else: a voice tagged
    /// `en-GB` reads an `en-US` passage — an accent is not a wrong language —
    /// and a voice tagged `ru-RU` does not go near one. An empty or unknown
    /// `lang` matches nothing, because guessing here is how a Russian chapter
    /// ends up read in English.
    pub fn speaks(&self, lang: &str) -> bool {
        let wanted = primary(lang);
        !wanted.is_empty()
            && self
                .languages
                .iter()
                .any(|held| primary(held) == wanted && !held.is_empty())
    }

    /// How well this voice fits `lang`, larger being better: an exact tag beats
    /// the same language in another region, which beats no match at all.
    fn fit(&self, lang: &str) -> u8 {
        let wanted = lang.trim().replace('_', "-").to_lowercase();
        if self
            .languages
            .iter()
            .any(|held| held.to_lowercase() == wanted)
        {
            2
        } else if self.speaks(lang) {
            1
        } else {
            0
        }
    }
}

/// The primary subtag of a BCP-47 tag, lowercased: `ru-RU` and `ru_RU` and `RU`
/// all give `ru`.
pub fn primary(tag: &str) -> String {
    tag.trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// The best voice among `voices` for a passage in `lang`, which is what the
/// reader gets when they have chosen no voice at all.
///
/// The order is the order the reader would choose in if they were asked: a
/// voice that speaks exactly this tag before one that speaks the language in
/// another region, then a voice that needs nothing fetched or paid for before
/// one that does, and ties broken by the order the engines offered them so the
/// answer does not move about between calls.
pub fn best_for<'a>(voices: &'a [Voice], lang: &str) -> Option<&'a Voice> {
    voices
        .iter()
        .filter(|voice| voice.speaks(lang))
        .enumerate()
        .max_by_key(|(order, voice)| {
            let ready = match voice.download {
                None => 2,
                Some(Fetch {
                    installed: true, ..
                }) => 1,
                Some(_) => 0,
            };
            (voice.fit(lang), ready, usize::MAX - order)
        })
        .map(|(_, voice)| voice)
}

/* ---- The voice a reader gets without choosing one ------------------------ */

/// A voice, and why it was the one chosen.
///
/// The reason is a whole sentence because it is shown to the reader as one: a
/// default that cannot say why it is the default is indistinguishable from an
/// arbitrary one, and the reader's next question is always *why this voice*.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    pub voice: Voice,
    /// Plain, specific, and true: "Svetlana reads Russian, and you have already
    /// given ElevenLabs a key."
    pub reason: String,
}

/// The voice a book is narrated in when the reader has chosen none.
///
/// The order is the order of quality a reader would find for themselves, and
/// each step is a fact about this machine rather than a preference:
///
/// 1. **a cloud voice**, if one is on offer at all — [`crate::narrate::cloud`]
///    lists a service's voices only when its key has been pasted, so a cloud
///    voice being here *is* the key being here. These are the best readings
///    this product can produce.
/// 2. **a neural voice already downloaded**, which is free, offline, and very
///    nearly as good.
/// 3. **the best voice this Mac already has**, which every reader has and which
///    needs nothing.
/// 4. and, only if none of those exist for the language, **a neural voice that
///    would have to be downloaded** — said plainly, because a voice that needs
///    sixty megabytes is still a better answer than a reader being told the
///    machine cannot read their book when it can.
///
/// Every step draws from voices that hold the book's language and no others.
/// That filter is [`Voice::speaks`], it is applied to the candidates before any
/// of the ordering above is considered, and it is applied again to the answer:
/// **an English voice reading a Russian book is the worst thing this feature
/// can do, and there is no path through this function that produces one.**
/// A book with no language on it gets no voice, for the same reason — guessing
/// is how a Russian chapter ends up read in English.
pub fn default_for(voices: &[Voice], lang: &str) -> Option<Chosen> {
    let language = language_name(lang);
    let speaking: Vec<Voice> = voices
        .iter()
        .filter(|voice| voice.speaks(lang))
        .cloned()
        .collect();

    let of_kind = |kind: VoiceKind, installed: bool| -> Vec<Voice> {
        speaking
            .iter()
            .filter(|voice| {
                voice.kind == kind
                    && match voice.download {
                        None => installed,
                        Some(fetch) => fetch.installed == installed,
                    }
            })
            .cloned()
            .collect()
    };

    let steps: [(Vec<Voice>, &str); 4] = [
        (
            of_kind(VoiceKind::Cloud, true),
            "reads {language}, and the service it belongs to already has your key.",
        ),
        (
            of_kind(VoiceKind::Neural, true),
            "reads {language}, is already on this Mac, and costs nothing to run.",
        ),
        (
            of_kind(VoiceKind::System, true),
            "reads {language} and is already installed on this Mac.",
        ),
        (
            of_kind(VoiceKind::Neural, false),
            "reads {language}. Nothing else here does, so it would have to be \
             downloaded first.",
        ),
    ];

    for (candidates, sentence) in steps {
        let Some(voice) = best_for(&candidates, lang) else {
            continue;
        };
        // The filter above already settled this. It is checked again because
        // the cost of being wrong is a book read in the wrong language, and the
        // cost of checking is one comparison.
        if !voice.speaks(lang) {
            continue;
        }
        return Some(Chosen {
            reason: format!(
                "{} {}",
                voice.name,
                sentence.replace("{language}", &language)
            ),
            voice: voice.clone(),
        });
    }
    None
}

/// What to call a language in a sentence a reader reads.
///
/// The two this product is built around, and the handful its voices otherwise
/// cover. Anything else is named by its tag, which is honest and is better than
/// a wrong name.
fn language_name(tag: &str) -> String {
    match primary(tag).as_str() {
        "en" => "English".to_string(),
        "ru" => "Russian".to_string(),
        "de" => "German".to_string(),
        "fr" => "French".to_string(),
        "es" => "Spanish".to_string(),
        "it" => "Italian".to_string(),
        "pl" => "Polish".to_string(),
        "uk" => "Ukrainian".to_string(),
        _ => tag.trim().to_string(),
    }
}

/* ---- What comes back ---------------------------------------------------- */

/// Signed 16-bit mono audio, at the rate the voice produced it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pcm {
    pub samples: Vec<i16>,
    pub rate: u32,
}

impl Pcm {
    /// How long this is, in seconds. Zero when the rate is unknown rather than
    /// a division by zero.
    pub fn seconds(&self) -> f64 {
        if self.rate == 0 {
            return 0.0;
        }
        self.samples.len() as f64 / f64::from(self.rate)
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Silence of `ms` milliseconds. This is what a pause is made of, and the
    /// pauses are most of the difference between a robot and a reader.
    pub fn silence(ms: u32, rate: u32) -> Pcm {
        let count = (u64::from(rate) * u64::from(ms) / 1_000) as usize;
        Pcm {
            samples: vec![0; count],
            rate,
        }
    }

    /// Append `other`, which must already be at this rate. A mismatch is
    /// refused rather than resampled: silently changing pitch is worse than
    /// saying so.
    pub fn append(&mut self, other: &Pcm) -> Result<()> {
        if self.samples.is_empty() && self.rate == 0 {
            self.rate = other.rate;
        }
        if other.rate != self.rate && !other.samples.is_empty() {
            return Err(SpeechError::RateMismatch {
                had: self.rate,
                got: other.rate,
            });
        }
        self.samples.extend_from_slice(&other.samples);
        Ok(())
    }

    /// Take a model's `f32` waveform, in the −1..1 the VITS family produces,
    /// and clamp it into 16-bit. Clamping rather than wrapping: a sample past
    /// full scale should be loud, not inverted.
    pub fn from_f32(samples: &[f32], rate: u32) -> Pcm {
        Pcm {
            samples: samples
                .iter()
                .map(|sample| {
                    let scaled = sample * f32::from(i16::MAX);
                    if scaled.is_nan() {
                        0
                    } else {
                        scaled.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
                    }
                })
                .collect(),
            rate,
        }
    }

    /// Take raw little-endian signed 16-bit samples, which is what the cloud
    /// services hand back when asked for a container-free stream. An odd
    /// trailing byte is a truncated response, not a sample.
    pub fn from_s16le(bytes: &[u8], rate: u32) -> Result<Pcm> {
        if !bytes.len().is_multiple_of(2) {
            return Err(SpeechError::Undecodable {
                detail: "the audio ended in the middle of a sample".to_string(),
            });
        }
        Ok(Pcm {
            samples: bytes
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                .collect(),
            rate,
        })
    }

    /// Read a WAV container. Every service here is asked for one where it
    /// offers one, so this is the only decoder the product needs and there is
    /// no codec anywhere in the crate.
    ///
    /// Anything with more than one channel is folded down to mono by averaging,
    /// because a narrator has one mouth and the rest of the pipeline is mono.
    pub fn from_wav(bytes: &[u8]) -> Result<Pcm> {
        let undecodable = |detail: String| SpeechError::Undecodable { detail };
        let reader = hound::WavReader::new(Cursor::new(bytes))
            .map_err(|error| undecodable(error.to_string()))?;
        let spec = reader.spec();
        let channels = spec.channels.max(1) as usize;
        let rate = spec.sample_rate;

        let mono = match (spec.sample_format, spec.bits_per_sample) {
            (hound::SampleFormat::Float, _) => {
                let samples = reader
                    .into_samples::<f32>()
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| undecodable(error.to_string()))?;
                return Ok(Pcm::from_f32(&fold(&samples, channels), rate));
            }
            (hound::SampleFormat::Int, 8) => {
                let samples = reader
                    .into_samples::<i8>()
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| undecodable(error.to_string()))?;
                let widened: Vec<i16> = samples.iter().map(|s| i16::from(*s) << 8).collect();
                fold(&widened, channels)
            }
            (hound::SampleFormat::Int, 16) => {
                let samples = reader
                    .into_samples::<i16>()
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| undecodable(error.to_string()))?;
                fold(&samples, channels)
            }
            (hound::SampleFormat::Int, bits @ (24 | 32)) => {
                let samples = reader
                    .into_samples::<i32>()
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| undecodable(error.to_string()))?;
                let shift = bits - 16;
                let narrowed: Vec<i16> = samples
                    .iter()
                    .map(|sample| (sample >> shift).clamp(i32::from(i16::MIN), i32::from(i16::MAX)))
                    .map(|sample| sample as i16)
                    .collect();
                fold(&narrowed, channels)
            }
            (_, bits) => {
                return Err(undecodable(format!(
                    "{bits}-bit audio is not something we can read"
                )))
            }
        };
        Ok(Pcm {
            samples: mono,
            rate,
        })
    }
}

/// Interleaved frames down to mono. Averaging in a wider type so two loud
/// channels do not wrap round to silence.
fn fold<T>(samples: &[T], channels: usize) -> Vec<T>
where
    T: Copy + Into<f64> + Bounded,
{
    if channels <= 1 {
        return samples.to_vec();
    }
    samples
        .chunks_exact(channels)
        .map(|frame| {
            let sum: f64 = frame.iter().map(|s| (*s).into()).sum();
            T::from_f64(sum / channels as f64)
        })
        .collect()
}

/// The narrow bit of arithmetic [`fold`] needs and the standard library does
/// not offer: back from the wide average to the sample type, saturating.
trait Bounded {
    fn from_f64(value: f64) -> Self;
}

impl Bounded for i16 {
    fn from_f64(value: f64) -> i16 {
        value
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
    }
}

impl Bounded for f32 {
    fn from_f64(value: f64) -> f32 {
        value as f32
    }
}

/* ---- What can go wrong -------------------------------------------------- */

/// Why a voice did not speak.
///
/// Narration has its own vocabulary of refusals and none of them belong in
/// [`crate::Error`], which is about books and files. Every message here is
/// written to be shown to a reader unchanged: lowercase, specific, and it says
/// what they can do about it where there is anything to do.
#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    /// The system voices are spoken by `speechSynthesis` in the interface. This
    /// engine describes them; it has never had a way to render them and does
    /// not pretend to.
    #[error("this voice is spoken by the interface, not by the engine")]
    SpokenByTheInterface,

    #[error("no voice on this machine is called {0}")]
    NoSuchVoice(String),

    #[error("{service} needs a key: paste one in Settings, under Voices")]
    NoKey { service: &'static str },

    #[error("{name} has not been downloaded yet")]
    NotInstalled { name: String },

    #[error("{name} cannot read {language}")]
    WrongLanguage { name: String, language: String },

    /// The one honest answer when a model wants espeak-ng phonemes and we have
    /// no way to make them. See [`crate::narrate::neural`] for exactly which
    /// languages this covers and which it does not.
    #[error("nothing here can turn {language} into the sounds this voice was trained on")]
    NoPhonemes { language: String },

    #[error("the voice could not be reached: {detail}")]
    Unreachable { detail: String },

    #[error("{service} refused: {detail}")]
    Refused {
        service: &'static str,
        detail: String,
    },

    #[error("the download did not arrive intact; nothing was installed")]
    Corrupt,

    #[error("the audio that came back could not be read: {detail}")]
    Undecodable { detail: String },

    #[error("the voice could not be started: {detail}")]
    Broken { detail: String },

    #[error("audio at {got} Hz cannot be joined to audio at {had} Hz")]
    RateMismatch { had: u32, got: u32 },

    #[error("could not write to the voices folder: {0}")]
    Io(#[from] std::io::Error),
}

/// Result alias for everything a voice does.
pub type Result<T> = std::result::Result<T, SpeechError>;

/* ---- The trait ---------------------------------------------------------- */

/// One source of voices.
///
/// `voices` is asked often — every time the settings sheet opens — so it must
/// be cheap and must never reach the network. It also answers the question the
/// reader actually has, which is *what can this machine do right now*: an
/// engine that cannot speak offers nothing rather than offering something that
/// fails when it is finally asked.
pub trait Engine {
    fn voices(&self) -> Vec<Voice>;

    /// Say one utterance in one voice.
    ///
    /// The silence in [`Utterance::pause_after_ms`] is *not* rendered here.
    /// Whoever assembles a chapter appends it with [`Pcm::silence`], because
    /// only they know the rate everything is being joined at.
    fn speak(&self, utterance: &Utterance, voice: &str) -> Result<Pcm>;
}

/* ---- The system voices -------------------------------------------------- */

/// Prefix on every id this engine owns.
pub const SYSTEM_PREFIX: &str = "system:";

/// One voice as `speechSynthesis` reported it to the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    /// `SpeechSynthesisVoice.voiceURI`, which is what the interface will hand
    /// back when it is time to speak.
    pub uri: String,
    pub name: String,
    /// `SpeechSynthesisVoice.lang`, a BCP-47 tag.
    pub lang: String,
    /// `SpeechSynthesisVoice.localService`. A remote one is Apple's server
    /// voice: it is not offered, because a book read aloud must work with the
    /// network off.
    pub local: bool,
}

/// The macOS voices, described.
///
/// **This engine does not synthesise.** WKWebView's `speechSynthesis` does,
/// inside the interface, and there is no route from Rust to it. What this is
/// for is the one thing the engine can honestly do: put the system voices in
/// the same list as the neural and cloud ones, so the reader chooses from a
/// list rather than from three lists, and hand the chosen id straight back to
/// the interface to speak. [`Engine::speak`] therefore always refuses, and says
/// why.
#[derive(Debug, Clone, Default)]
pub struct System {
    voices: Vec<Voice>,
}

impl System {
    /// The voices the interface actually found, which is the only accurate
    /// answer: what a Mac has installed depends on what its owner downloaded in
    /// System Settings, and nothing in Rust can see that list.
    ///
    /// Voices that are not local are dropped — Apple's server voices need the
    /// network, and an audiobook does not.
    pub fn from_shell(reported: &[Reported]) -> System {
        System {
            voices: reported
                .iter()
                .filter(|voice| voice.local && !voice.uri.trim().is_empty())
                .map(|voice| Voice {
                    id: format!("{SYSTEM_PREFIX}{}", voice.uri),
                    name: voice.name.clone(),
                    languages: vec![voice.lang.clone()],
                    kind: VoiceKind::System,
                    note: "on this Mac".to_string(),
                    download: None,
                })
                .collect(),
        }
    }

    /// The voices a Mac has before its owner downloads any, used when the
    /// interface has not reported yet — the first settings sheet, a test, the
    /// engine asked from a command line. It is a description of a stock system
    /// and is stated as one; [`System::from_shell`] replaces it the moment the
    /// interface knows better.
    pub fn stock() -> System {
        System {
            voices: STOCK
                .iter()
                .map(|(uri, name, lang)| Voice {
                    id: format!("{SYSTEM_PREFIX}{uri}"),
                    name: (*name).to_string(),
                    languages: vec![(*lang).to_string()],
                    kind: VoiceKind::System,
                    note: "on this Mac".to_string(),
                    download: None,
                })
                .collect(),
        }
    }

    /// Whether `id` names a voice this engine describes.
    pub fn owns(id: &str) -> bool {
        id.starts_with(SYSTEM_PREFIX)
    }
}

/// Voices macOS installs itself, in the two languages this product is built
/// around. Every one is `com.apple.voice.compact.*`, which is the set that is
/// present without the reader downloading anything.
const STOCK: &[(&str, &str, &str)] = &[
    (
        "com.apple.voice.compact.en-US.Samantha",
        "Samantha",
        "en-US",
    ),
    ("com.apple.voice.compact.en-GB.Daniel", "Daniel", "en-GB"),
    ("com.apple.voice.compact.en-AU.Karen", "Karen", "en-AU"),
    ("com.apple.voice.compact.en-IE.Moira", "Moira", "en-IE"),
    ("com.apple.voice.compact.en-IN.Rishi", "Rishi", "en-IN"),
    ("com.apple.voice.compact.en-ZA.Tessa", "Tessa", "en-ZA"),
    ("com.apple.voice.compact.ru-RU.Milena", "Milena", "ru-RU"),
];

impl Engine for System {
    fn voices(&self) -> Vec<Voice> {
        self.voices.clone()
    }

    fn speak(&self, _utterance: &Utterance, voice: &str) -> Result<Pcm> {
        if !System::owns(voice) {
            return Err(SpeechError::NoSuchVoice(voice.to_string()));
        }
        Err(SpeechError::SpokenByTheInterface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::narrate::score::UtteranceKind;

    fn utterance(text: &str, lang: &str) -> Utterance {
        Utterance {
            text: text.to_string(),
            lang: lang.to_string(),
            start: 0,
            end: text.chars().count(),
            emphasis: false,
            kind: UtteranceKind::Prose,
            pause_after_ms: 250,
        }
    }

    fn voice(id: &str, languages: &[&str], download: Option<Fetch>) -> Voice {
        Voice {
            id: id.to_string(),
            name: id.to_string(),
            languages: languages.iter().map(|l| (*l).to_string()).collect(),
            kind: VoiceKind::Neural,
            note: String::new(),
            download,
        }
    }

    #[test]
    fn the_system_engine_describes_and_refuses_to_speak() {
        let described = System::stock();
        let voices = described.voices();
        assert!(!voices.is_empty());
        assert!(voices.iter().all(|v| v.kind == VoiceKind::System));
        assert!(voices.iter().all(|v| v.download.is_none()));
        assert!(voices.iter().all(|v| v.id.starts_with(SYSTEM_PREFIX)));
        assert!(
            voices.iter().any(|v| v.speaks("ru")),
            "a Mac reads Russian out of the box, and so must the list"
        );

        let refusal = described
            .speak(&utterance("Он сказал: да.", "ru"), &voices[0].id)
            .expect_err("this engine never synthesises");
        let sentence = refusal.to_string();
        assert!(sentence.contains("spoken by the interface"), "{sentence}");
        assert!(!sentence.contains("TODO"), "{sentence}");

        // And an id belonging to somebody else is refused as that, not as a
        // claim about the interface.
        let stranger = described
            .speak(&utterance("hello", "en"), "neural:ru_RU-irina-medium")
            .expect_err("not ours");
        assert!(matches!(stranger, SpeechError::NoSuchVoice(_)));
    }

    #[test]
    fn only_the_voices_the_interface_found_are_offered() {
        let reported = [
            Reported {
                uri: "com.apple.voice.compact.ru-RU.Milena".to_string(),
                name: "Milena".to_string(),
                lang: "ru-RU".to_string(),
                local: true,
            },
            Reported {
                uri: "com.apple.eloquence.en-US.Eddy".to_string(),
                name: "Eddy".to_string(),
                lang: "en-US".to_string(),
                local: true,
            },
            Reported {
                uri: "com.apple.voice.server.en-US.Nicky".to_string(),
                name: "Nicky".to_string(),
                lang: "en-US".to_string(),
                local: false,
            },
            Reported {
                uri: "  ".to_string(),
                name: "nameless".to_string(),
                lang: "en".to_string(),
                local: true,
            },
        ];
        let described = System::from_shell(&reported).voices();
        assert_eq!(described.len(), 2, "the server voice and the blank are out");
        assert_eq!(described[0].name, "Milena");
        assert_eq!(
            described[0].id,
            "system:com.apple.voice.compact.ru-RU.Milena"
        );
        assert_eq!(described[1].name, "Eddy");
        assert!(described.iter().all(|v| v.note == "on this Mac"));

        assert!(System::from_shell(&[]).voices().is_empty());
    }

    #[test]
    fn a_voice_is_offered_only_for_a_language_it_holds() {
        let english = voice("neural:alan", &["en-GB"], None);
        assert!(english.speaks("en"));
        assert!(english.speaks("en-US"), "an accent is not a wrong language");
        assert!(english.speaks("EN_gb"));
        assert!(!english.speaks("ru"));
        assert!(!english.speaks(""), "an unknown language matches nothing");
        assert!(!english.speaks("   "));

        let both = voice("cloud:openai:alloy", &["en-US", "ru-RU"], None);
        assert!(both.speaks("ru-RU") && both.speaks("en"));
        assert!(!both.speaks("de"));
    }

    #[test]
    fn the_best_voice_prefers_the_exact_tag_then_the_one_already_here() {
        let voices = [
            voice(
                "a",
                &["en-US"],
                Some(Fetch {
                    bytes: 60,
                    installed: false,
                }),
            ),
            voice("b", &["en-GB"], None),
            voice("c", &["en-US"], None),
            voice("d", &["ru-RU"], None),
        ];
        let best = best_for(&voices, "en-US").expect("an English voice");
        assert_eq!(best.id, "c", "exact tag, and nothing to fetch");

        let british = best_for(&voices, "en-GB").expect("a British voice");
        assert_eq!(british.id, "b");

        assert_eq!(best_for(&voices, "ru").expect("Russian").id, "d");
        assert!(best_for(&voices, "de").is_none(), "no German, so no voice");
        assert!(best_for(&voices, "").is_none());
        assert!(best_for(&[], "en").is_none());

        // Everything uninstalled: still an answer, and always the same one.
        let waiting = [
            voice(
                "x",
                &["ru-RU"],
                Some(Fetch {
                    bytes: 60,
                    installed: false,
                }),
            ),
            voice(
                "y",
                &["ru-RU"],
                Some(Fetch {
                    bytes: 60,
                    installed: false,
                }),
            ),
        ];
        assert_eq!(best_for(&waiting, "ru").expect("a voice").id, "x");
    }

    fn kinded(id: &str, kind: VoiceKind, languages: &[&str], installed: Option<bool>) -> Voice {
        Voice {
            id: id.to_string(),
            name: id.to_string(),
            languages: languages.iter().map(|l| (*l).to_string()).collect(),
            kind,
            note: String::new(),
            download: installed.map(|installed| Fetch {
                bytes: 63_201_294,
                installed,
            }),
        }
    }

    /// A machine with one of everything, in the order the settings sheet builds
    /// it: system, then neural, then cloud.
    fn everything() -> Vec<Voice> {
        vec![
            kinded("system:Samantha", VoiceKind::System, &["en-US"], None),
            kinded("system:Milena", VoiceKind::System, &["ru-RU"], None),
            kinded("neural:alan", VoiceKind::Neural, &["en-GB"], Some(true)),
            kinded("neural:irina", VoiceKind::Neural, &["ru-RU"], Some(true)),
            kinded("neural:ruslan", VoiceKind::Neural, &["ru-RU"], Some(false)),
            kinded("cloud:aria", VoiceKind::Cloud, &["en-US"], None),
            kinded("cloud:svetlana", VoiceKind::Cloud, &["ru-RU"], None),
        ]
    }

    #[test]
    fn the_default_voice_is_the_best_this_machine_has_for_the_book() {
        let all = everything();

        let russian = default_for(&all, "ru").expect("something reads Russian");
        assert_eq!(
            russian.voice.id, "cloud:svetlana",
            "a key is here, so cloud"
        );
        assert!(russian.reason.contains("Russian"), "{}", russian.reason);
        assert!(
            russian.reason.starts_with("cloud:svetlana"),
            "{}",
            russian.reason
        );

        // No keys pasted: the downloaded neural voice, not the system one.
        let offline: Vec<Voice> = all
            .iter()
            .filter(|voice| voice.kind != VoiceKind::Cloud)
            .cloned()
            .collect();
        let chosen = default_for(&offline, "ru").expect("a voice");
        assert_eq!(chosen.voice.id, "neural:irina");
        assert!(
            chosen.reason.contains("already on this Mac"),
            "{}",
            chosen.reason
        );

        // Nothing downloaded either: what the Mac came with.
        let stock: Vec<Voice> = offline
            .iter()
            .filter(|voice| voice.kind == VoiceKind::System)
            .cloned()
            .collect();
        assert_eq!(
            default_for(&stock, "ru").expect("a voice").voice.id,
            "system:Milena"
        );

        // And a machine with only a voice that must be fetched says so rather
        // than pretending it cannot read the book.
        let waiting = vec![kinded(
            "neural:ruslan",
            VoiceKind::Neural,
            &["ru-RU"],
            Some(false),
        )];
        let last = default_for(&waiting, "ru").expect("a voice");
        assert_eq!(last.voice.id, "neural:ruslan");
        assert!(last.reason.contains("downloaded first"), "{}", last.reason);
    }

    /// The one thing this function must never do, checked the way it would
    /// actually fail: a machine full of English voices and a Russian book.
    #[test]
    fn the_default_for_a_russian_book_is_never_an_english_voice() {
        let mostly_english = vec![
            kinded("cloud:aria", VoiceKind::Cloud, &["en-US"], None),
            kinded("cloud:guy", VoiceKind::Cloud, &["en-GB"], None),
            kinded("system:Samantha", VoiceKind::System, &["en-US"], None),
            kinded("system:Daniel", VoiceKind::System, &["en-GB"], None),
            kinded("neural:alan", VoiceKind::Neural, &["en-GB"], Some(true)),
            kinded("neural:amy", VoiceKind::Neural, &["en-US"], Some(true)),
            kinded("neural:ruslan", VoiceKind::Neural, &["ru-RU"], Some(false)),
        ];
        let chosen = default_for(&mostly_english, "ru").expect("one voice reads Russian");
        assert_eq!(chosen.voice.id, "neural:ruslan");
        assert!(chosen.voice.speaks("ru"));

        for tag in ["ru", "ru-RU", "RU", "ru_ru"] {
            let chosen = default_for(&mostly_english, tag).expect("a Russian voice");
            assert!(
                chosen
                    .voice
                    .languages
                    .iter()
                    .all(|held| primary(held) == "ru"),
                "{tag} chose {}",
                chosen.voice.id
            );
        }

        // With no Russian voice at all, nothing is offered. Silence is the
        // right answer; an English voice reading Russian is not.
        let english_only: Vec<Voice> = mostly_english
            .iter()
            .filter(|voice| voice.speaks("en"))
            .cloned()
            .collect();
        assert!(default_for(&english_only, "ru").is_none());

        // And a book whose language nobody wrote down gets no voice either.
        assert!(default_for(&everything(), "").is_none());
        assert!(default_for(&everything(), "   ").is_none());
        assert!(default_for(&everything(), "de").is_none());
        assert!(default_for(&[], "ru").is_none());
    }

    /// Whatever the machine holds, the answer speaks the book's language. The
    /// shapes below are every combination of kind, region and installed state
    /// that [`default_for`] can be handed.
    #[test]
    fn no_arrangement_of_voices_produces_one_that_cannot_read_the_book() {
        let pool = [
            kinded("a", VoiceKind::System, &["en-US"], None),
            kinded("b", VoiceKind::System, &["ru-RU"], None),
            kinded("c", VoiceKind::Neural, &["en-GB"], Some(true)),
            kinded("d", VoiceKind::Neural, &["ru-RU"], Some(false)),
            kinded("e", VoiceKind::Cloud, &["en-US", "ru-RU"], None),
            kinded("f", VoiceKind::Cloud, &["en-US"], None),
            kinded("g", VoiceKind::Neural, &[], Some(true)),
            kinded("h", VoiceKind::System, &[""], None),
        ];
        for mask in 0..(1u32 << pool.len()) {
            let voices: Vec<Voice> = pool
                .iter()
                .enumerate()
                .filter(|(at, _)| mask & (1 << at) != 0)
                .map(|(_, voice)| voice.clone())
                .collect();
            for tag in ["ru", "ru-RU", "en", "en-GB", "de", ""] {
                if let Some(chosen) = default_for(&voices, tag) {
                    assert!(
                        chosen.voice.speaks(tag),
                        "{tag} chose {} out of {mask:b}",
                        chosen.voice.id
                    );
                    assert!(chosen.reason.contains(&chosen.voice.name));
                    assert!(chosen.reason.ends_with('.'), "{}", chosen.reason);
                }
            }
        }
    }

    #[test]
    fn a_voice_serialises_the_way_the_interface_reads_it() {
        let sent = serde_json::to_value(Voice {
            id: "neural:ru_RU-irina-medium".to_string(),
            name: "Irina".to_string(),
            languages: vec!["ru-RU".to_string()],
            kind: VoiceKind::Neural,
            note: "60 MB to download".to_string(),
            download: Some(Fetch {
                bytes: 63_201_294,
                installed: false,
            }),
        })
        .expect("a voice serialises");

        assert_eq!(sent["id"], "neural:ru_RU-irina-medium");
        assert_eq!(sent["kind"], "neural");
        assert_eq!(sent["languages"][0], "ru-RU");
        assert_eq!(sent["download"]["bytes"], 63_201_294u64);
        assert_eq!(sent["download"]["installed"], false);
        assert_eq!(
            sent.as_object().expect("an object").len(),
            6,
            "exactly the fields src/types.ts declares"
        );

        let none = serde_json::to_value(Voice {
            download: None,
            ..serde_json::from_value::<Voice>(sent).expect("round trip")
        })
        .expect("serialises");
        assert!(none["download"].is_null(), "null, as the interface expects");
    }

    #[test]
    fn silence_and_seconds_are_measured_at_the_rate_they_were_made_at() {
        let quarter = Pcm::silence(250, 22_050);
        assert_eq!(quarter.samples.len(), 5_512);
        assert!((quarter.seconds() - 0.25).abs() < 0.001);
        assert!(quarter.samples.iter().all(|s| *s == 0));

        assert_eq!(Pcm::silence(0, 22_050).samples.len(), 0);
        assert_eq!(Pcm::default().seconds(), 0.0, "no rate is not a division");
    }

    #[test]
    fn audio_joins_only_to_audio_at_the_same_rate() {
        let mut run = Pcm::default();
        run.append(&Pcm {
            samples: vec![1, 2, 3],
            rate: 22_050,
        })
        .expect("the first piece sets the rate");
        run.append(&Pcm::silence(10, 22_050)).expect("same rate");
        assert_eq!(run.rate, 22_050);
        assert_eq!(run.samples.len(), 3 + 220);

        let wrong = run.append(&Pcm {
            samples: vec![4],
            rate: 24_000,
        });
        let sentence = wrong.expect_err("rates do not mix").to_string();
        assert!(
            sentence.contains("24000") && sentence.contains("22050"),
            "{sentence}"
        );
        assert_eq!(run.samples.len(), 223, "and nothing was joined");
    }

    #[test]
    fn a_model_waveform_is_clamped_rather_than_wrapped() {
        let loud = Pcm::from_f32(&[0.0, 1.0, -1.0, 2.5, -2.5, f32::NAN], 22_050);
        assert_eq!(
            loud.samples,
            vec![0, i16::MAX, i16::MIN + 1, i16::MAX, i16::MIN, 0]
        );
        assert_eq!(loud.rate, 22_050);
    }

    #[test]
    fn raw_little_endian_samples_are_read_and_a_half_sample_is_refused() {
        let read =
            Pcm::from_s16le(&[0x00, 0x00, 0xFF, 0x7F, 0x01, 0x80], 24_000).expect("whole samples");
        assert_eq!(read.samples, vec![0, i16::MAX, i16::MIN + 1]);
        assert_eq!(read.rate, 24_000);

        let truncated = Pcm::from_s16le(&[0x00, 0x00, 0x01], 24_000);
        assert!(matches!(
            truncated.expect_err("half a sample"),
            SpeechError::Undecodable { .. }
        ));
    }

    /// Written with hound so the fixture cannot disagree with the decoder about
    /// what a WAV file is.
    fn wav(spec: hound::WavSpec, samples: &[i16]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut out, spec).expect("a writer");
            for sample in samples {
                writer.write_sample(*sample).expect("a sample");
            }
            writer.finalize().expect("finalised");
        }
        out.into_inner()
    }

    #[test]
    fn a_wav_container_is_read_and_folded_to_mono() {
        let mono = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let read = Pcm::from_wav(&wav(mono, &[0, 100, -100, i16::MAX])).expect("a WAV file");
        assert_eq!(read.rate, 24_000);
        assert_eq!(read.samples, vec![0, 100, -100, i16::MAX]);

        let stereo = hound::WavSpec {
            channels: 2,
            ..mono
        };
        let folded = Pcm::from_wav(&wav(stereo, &[100, 200, -100, -300])).expect("stereo");
        assert_eq!(folded.samples, vec![150, -200], "averaged, not interleaved");
        assert_eq!(folded.rate, 24_000);

        // Two channels at full scale average to full scale, not to silence.
        let loud = Pcm::from_wav(&wav(stereo, &[i16::MAX, i16::MAX])).expect("stereo");
        assert_eq!(loud.samples, vec![i16::MAX]);
    }

    #[test]
    fn something_that_is_not_a_wav_file_is_refused_with_a_sentence() {
        let refusal =
            Pcm::from_wav(b"{\"error\":\"quota exceeded\"}").expect_err("JSON is not audio");
        let sentence = refusal.to_string();
        assert!(
            sentence.starts_with("the audio that came back"),
            "{sentence}"
        );
        assert!(Pcm::from_wav(&[]).is_err(), "and neither is nothing");
    }
}
