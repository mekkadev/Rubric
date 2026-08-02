//! Voices that belong to somebody else.
//!
//! This is the route to a genuinely beautiful reading. The models are far
//! larger than anything that would fit on a laptop, they hold a breath before
//! an attribution, and they read Russian and English equally well. They also
//! cost money, need the network, and send the book — a paragraph at a time — to
//! a company. That is the reader's decision, so it is made the same way the
//! translation key is made: **nothing leaves this machine until a key is
//! pasted in Settings.**
//!
//! Four services, and under the covers they are one request each: a POST with a
//! key, differing only in the address, the shape of the body, and what comes
//! back. So there is one [`Ask`] built by one pure function, one sender, and
//! one decoder.
//!
//! | Service | Key | Asked for | Comes back |
//! | --- | --- | --- | --- |
//! | OpenAI | `Authorization: Bearer` | `response_format: wav` | a WAV file |
//! | ElevenLabs | `xi-api-key` | `output_format: pcm_24000` | raw samples |
//! | Azure | `Ocp-Apim-Subscription-Key` | `riff-24khz-16bit-mono-pcm` | a WAV file |
//! | Google | `?key=` | `LINEAR16` | a WAV file, in base64 |
//!
//! Every one of them is asked for raw or WAV where it offers it, so there is no
//! decoder in this product and no codec in the dependency list.
//!
//! # What is not sent
//!
//! One utterance per request, and nothing else: no book title, no reader, no
//! identifier, no history. The request carries the sentence and the voice, and
//! that is the whole of it.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;

use crate::narrate::score::Utterance;
use crate::narrate::voice::{primary, Engine, Pcm, Result, SpeechError, Voice, VoiceKind};
use crate::store::Library;

/// Prefix on every id this engine owns: `cloud:<service>:<voice>`.
pub const CLOUD_PREFIX: &str = "cloud:";

/// The most we will send in one request.
///
/// Every service here accepts more — the smallest ceiling of the four is around
/// four thousand characters — and none of them should ever be near it: an
/// [`Utterance`] is a sentence or a line of dialogue. This cap is not about
/// their limits, it is about ours. A paragraph handed over whole because
/// something upstream stopped segmenting would be billed as one request and
/// come back as one unpausable lump, and the reader pays for both.
pub const MAX_CHARS: usize = 2_000;

/// How long we will wait when a service asks us to come back later. Beyond
/// this it is not a pause, it is a refusal, and the reader should be told
/// rather than left watching a progress line that has stopped.
const MAX_RETRY_SECONDS: u64 = 30;

const BASE64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/* ---- The four services -------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Service {
    OpenAi,
    ElevenLabs,
    Azure,
    Google,
}

pub const SERVICES: [Service; 4] = [
    Service::OpenAi,
    Service::ElevenLabs,
    Service::Azure,
    Service::Google,
];

impl Service {
    /// The part of a voice id between `cloud:` and the voice's own name.
    pub fn slug(self) -> &'static str {
        match self {
            Service::OpenAi => "openai",
            Service::ElevenLabs => "elevenlabs",
            Service::Azure => "azure",
            Service::Google => "google",
        }
    }

    /// What the reader is told to go and sign up for.
    pub fn name(self) -> &'static str {
        match self {
            Service::OpenAi => "OpenAI",
            Service::ElevenLabs => "ElevenLabs",
            Service::Azure => "Azure",
            Service::Google => "Google",
        }
    }

    /// Where the reader's key is kept: one row in the library's settings table,
    /// under the name the interface already shows them.
    pub fn key_setting(self) -> String {
        format!("voice.{}.key", self.slug())
    }

    /// Azure is the one that needs a second thing: its endpoint is per region.
    /// The region may be pasted on its own row, or in front of the key with a
    /// colon between, because that is how it is written on the portal page the
    /// reader copies from.
    pub fn region_setting(self) -> String {
        format!("voice.{}.region", self.slug())
    }

    fn of_slug(slug: &str) -> Option<Service> {
        SERVICES.into_iter().find(|service| service.slug() == slug)
    }
}

/// One voice a service offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloudVoice {
    pub service: Service,
    /// What the service calls it in a request. For ElevenLabs that is an
    /// opaque identifier, not a name.
    pub key: &'static str,
    pub name: &'static str,
    pub languages: &'static [&'static str],
}

impl CloudVoice {
    const fn new(
        service: Service,
        key: &'static str,
        name: &'static str,
        languages: &'static [&'static str],
    ) -> CloudVoice {
        CloudVoice {
            service,
            key,
            name,
            languages,
        }
    }

    pub fn id(&self) -> String {
        format!("{CLOUD_PREFIX}{}:{}", self.service.slug(), self.key)
    }
}

const EN_RU: &[&str] = &["en-US", "en-GB", "ru-RU"];
const EN_US: &[&str] = &["en-US"];
const EN_GB: &[&str] = &["en-GB"];
const RU_RU: &[&str] = &["ru-RU"];

/// The voices on offer.
///
/// Short on purpose, again: these services publish hundreds between them and a
/// reader choosing a narrator does not want a catalogue. OpenAI's and
/// ElevenLabs' models are multilingual and the same voice reads both languages;
/// Azure's and Google's are per language, and are listed as what they are.
pub const CATALOGUE: &[CloudVoice] = &[
    // OpenAI, gpt-4o-mini-tts. One multilingual model, ten voices.
    CloudVoice::new(Service::OpenAi, "alloy", "Alloy", EN_RU),
    CloudVoice::new(Service::OpenAi, "ballad", "Ballad", EN_RU),
    CloudVoice::new(Service::OpenAi, "coral", "Coral", EN_RU),
    CloudVoice::new(Service::OpenAi, "fable", "Fable", EN_RU),
    CloudVoice::new(Service::OpenAi, "onyx", "Onyx", EN_RU),
    CloudVoice::new(Service::OpenAi, "sage", "Sage", EN_RU),
    // ElevenLabs, eleven_multilingual_v2. The key is the voice id.
    CloudVoice::new(Service::ElevenLabs, "21m00Tcm4TlvDq8ikWAM", "Rachel", EN_RU),
    CloudVoice::new(Service::ElevenLabs, "pNInz6obpgDQGcFmaJgB", "Adam", EN_RU),
    CloudVoice::new(Service::ElevenLabs, "ErXwobaYiN019PkySvjV", "Antoni", EN_RU),
    CloudVoice::new(Service::ElevenLabs, "EXAVITQu4vr4xnSDxMaL", "Bella", EN_RU),
    CloudVoice::new(Service::ElevenLabs, "VR6AewLTigWG4xSOukaG", "Arnold", EN_RU),
    // Azure, one voice per language.
    CloudVoice::new(Service::Azure, "en-US-AriaNeural", "Aria", EN_US),
    CloudVoice::new(Service::Azure, "en-US-GuyNeural", "Guy", EN_US),
    CloudVoice::new(Service::Azure, "en-GB-SoniaNeural", "Sonia", EN_GB),
    CloudVoice::new(Service::Azure, "en-GB-RyanNeural", "Ryan", EN_GB),
    CloudVoice::new(Service::Azure, "ru-RU-SvetlanaNeural", "Svetlana", RU_RU),
    CloudVoice::new(Service::Azure, "ru-RU-DmitryNeural", "Dmitry", RU_RU),
    // Google.
    CloudVoice::new(Service::Google, "en-US-Neural2-C", "Neural2 C", EN_US),
    CloudVoice::new(Service::Google, "en-US-Neural2-D", "Neural2 D", EN_US),
    CloudVoice::new(Service::Google, "en-GB-Neural2-A", "Neural2 A", EN_GB),
    CloudVoice::new(Service::Google, "ru-RU-Wavenet-A", "Wavenet A", RU_RU),
    CloudVoice::new(Service::Google, "ru-RU-Wavenet-D", "Wavenet D", RU_RU),
];

/// The voice a `cloud:` id names, if any.
pub fn voice_for(voice_id: &str) -> Option<&'static CloudVoice> {
    let rest = voice_id.strip_prefix(CLOUD_PREFIX)?;
    let (slug, key) = rest.split_once(':')?;
    let service = Service::of_slug(slug)?;
    CATALOGUE
        .iter()
        .find(|voice| voice.service == service && voice.key == key)
}

/* ---- What a request looks like ------------------------------------------ */

/// What comes back, and therefore how it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// A WAV file, header and all.
    Wav,
    /// Signed 16-bit little-endian samples with no header, at this rate.
    Raw { rate: u32 },
    /// A JSON object with a WAV file inside it, base64 encoded.
    Base64Wav,
}

/// One request, built and not yet sent. Separating this from the sending is
/// what lets the shapes below be tested without a network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub url: String,
    /// Sorted, so a test can read them and two runs cannot disagree.
    pub headers: BTreeMap<String, String>,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub container: Container,
}

impl Ask {
    /// The body as text, for a test that wants to read it.
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// The reader's keys, as they were pasted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys {
    pub openai: Option<String>,
    pub elevenlabs: Option<String>,
    /// Azure wants a region as well as a key; see [`Service::region_setting`].
    pub azure: Option<String>,
    pub azure_region: Option<String>,
    pub google: Option<String>,
}

impl Keys {
    /// Read every key out of the library in one go.
    ///
    /// A settings table that cannot be read is treated as a settings table with
    /// no keys in it, which is the same as a reader who has not pasted any:
    /// the engine offers nothing and nothing is sent. A narration is not the
    /// place to raise a database error.
    pub fn from_library(library: &Library) -> Keys {
        let read = |name: String| {
            library
                .setting(&name)
                .ok()
                .flatten()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let azure = read(Service::Azure.key_setting());
        // "westeurope:abcd…" is how the portal page is copied, so it is
        // accepted written that way as well as on two rows.
        let (azure_region, azure) = match azure {
            Some(value) => match value.split_once(':') {
                Some((region, key)) if !region.is_empty() && !key.is_empty() => (
                    Some(region.trim().to_string()),
                    Some(key.trim().to_string()),
                ),
                _ => (read(Service::Azure.region_setting()), Some(value)),
            },
            None => (None, None),
        };
        Keys {
            openai: read(Service::OpenAi.key_setting()),
            elevenlabs: read(Service::ElevenLabs.key_setting()),
            azure,
            azure_region,
            google: read(Service::Google.key_setting()),
        }
    }

    /// The key for a service, if the reader has given us one that can be used.
    /// Azure without a region cannot be used, and says so here rather than at
    /// the moment of synthesis.
    pub fn of(&self, service: Service) -> Option<&str> {
        match service {
            Service::OpenAi => self.openai.as_deref(),
            Service::ElevenLabs => self.elevenlabs.as_deref(),
            Service::Azure => match (&self.azure, &self.azure_region) {
                (Some(key), Some(region)) if !region.is_empty() => Some(key),
                _ => None,
            },
            Service::Google => self.google.as_deref(),
        }
    }

    fn region(&self) -> &str {
        self.azure_region.as_deref().unwrap_or_default()
    }
}

/// Build the request for one passage, without sending it.
///
/// `text` is clamped to [`MAX_CHARS`] on a word boundary before it goes
/// anywhere, so the caller cannot spend a reader's allowance on a mis-segmented
/// chapter.
pub fn request_for(voice: &CloudVoice, text: &str, lang: &str, keys: &Keys) -> Result<Ask> {
    let key = keys.of(voice.service).ok_or(SpeechError::NoKey {
        service: voice.service.name(),
    })?;
    let passage = clamp(text);
    let mut headers = BTreeMap::new();

    Ok(match voice.service {
        Service::OpenAi => {
            headers.insert("Authorization".to_string(), format!("Bearer {key}"));
            Ask {
                url: "https://api.openai.com/v1/audio/speech".to_string(),
                headers,
                content_type: "application/json",
                body: json(&serde_json::json!({
                    "model": "gpt-4o-mini-tts",
                    "voice": voice.key,
                    "input": passage,
                    "response_format": "wav",
                })),
                container: Container::Wav,
            }
        }
        Service::ElevenLabs => {
            headers.insert("xi-api-key".to_string(), key.to_string());
            headers.insert("Accept".to_string(), "audio/pcm".to_string());
            Ask {
                url: format!(
                    "https://api.elevenlabs.io/v1/text-to-speech/{}?output_format=pcm_24000",
                    voice.key
                ),
                headers,
                content_type: "application/json",
                body: json(&serde_json::json!({
                    "text": passage,
                    "model_id": "eleven_multilingual_v2",
                })),
                container: Container::Raw { rate: 24_000 },
            }
        }
        Service::Azure => {
            headers.insert("Ocp-Apim-Subscription-Key".to_string(), key.to_string());
            headers.insert(
                "X-Microsoft-OutputFormat".to_string(),
                "riff-24khz-16bit-mono-pcm".to_string(),
            );
            let tag = language_of(voice, lang);
            Ask {
                url: format!(
                    "https://{}.tts.speech.microsoft.com/cognitiveservices/v1",
                    keys.region()
                ),
                headers,
                content_type: "application/ssml+xml",
                body: format!(
                    "<speak version=\"1.0\" xmlns=\"http://www.w3.org/2001/10/synthesis\" \
                     xml:lang=\"{tag}\"><voice name=\"{}\">{}</voice></speak>",
                    voice.key,
                    escape(&passage)
                )
                .into_bytes(),
                container: Container::Wav,
            }
        }
        Service::Google => Ask {
            url: format!(
                "https://texttospeech.googleapis.com/v1/text:synthesize?key={}",
                percent_encoding::utf8_percent_encode(key, percent_encoding::NON_ALPHANUMERIC)
            ),
            headers,
            content_type: "application/json",
            body: json(&serde_json::json!({
                "input": { "text": passage },
                "voice": {
                    "languageCode": language_of(voice, lang),
                    "name": voice.key,
                },
                "audioConfig": {
                    "audioEncoding": "LINEAR16",
                    "sampleRateHertz": 24_000,
                },
            })),
            container: Container::Base64Wav,
        },
    })
}

fn json(value: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec())
}

/// The language tag to ask in: the passage's own when the voice holds it,
/// otherwise the voice's first, because a request with a tag the voice does not
/// have is refused by Azure and ignored by Google.
fn language_of(voice: &CloudVoice, lang: &str) -> String {
    let wanted = primary(lang);
    voice
        .languages
        .iter()
        .find(|held| primary(held) == wanted)
        .or_else(|| voice.languages.first())
        .map(|held| (*held).to_string())
        .unwrap_or_default()
}

/// Cut a passage down to what we will send, ending on a word so the request
/// does not stop mid-syllable.
fn clamp(text: &str) -> String {
    if text.chars().count() <= MAX_CHARS {
        return text.to_string();
    }
    let end = text
        .char_indices()
        .nth(MAX_CHARS)
        .map_or(text.len(), |(at, _)| at);
    let head = &text[..end];
    match head.rfind(char::is_whitespace) {
        Some(space) if space > 0 => head[..space].to_string(),
        _ => head.to_string(),
    }
}

/// XML escaping for the one service that takes a document rather than a field.
/// A book is full of ampersands and angle brackets and every one of them would
/// otherwise be markup.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // A control character in a book is a scanning artefact, and it
            // makes the whole document unparseable.
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/* ---- The engine --------------------------------------------------------- */

/// The cloud voices the reader has actually paid for.
#[derive(Debug, Clone, Default)]
pub struct Cloud {
    keys: Keys,
}

impl Cloud {
    pub fn new(keys: Keys) -> Cloud {
        Cloud { keys }
    }

    /// The engine, with the keys read out of the reader's own library.
    pub fn from_library(library: &Library) -> Cloud {
        Cloud::new(Keys::from_library(library))
    }

    /// Which services this machine is configured for.
    pub fn configured(&self) -> Vec<Service> {
        SERVICES
            .into_iter()
            .filter(|service| self.keys.of(*service).is_some())
            .collect()
    }
}

impl Engine for Cloud {
    /// Only the voices there is a key for.
    ///
    /// A service with no key offers nothing at all rather than offering a voice
    /// that fails the first time it is asked. The reader should meet the
    /// sentence about the key in Settings, where the key goes, and not four
    /// hours into a narration.
    fn voices(&self) -> Vec<Voice> {
        CATALOGUE
            .iter()
            .filter(|voice| self.keys.of(voice.service).is_some())
            .map(|voice| Voice {
                id: voice.id(),
                name: voice.name.to_string(),
                languages: voice.languages.iter().map(|l| (*l).to_string()).collect(),
                kind: VoiceKind::Cloud,
                note: format!("{}, billed to your key", voice.service.name()),
                download: None,
            })
            .collect()
    }

    fn speak(&self, utterance: &Utterance, voice: &str) -> Result<Pcm> {
        let found = voice_for(voice).ok_or_else(|| SpeechError::NoSuchVoice(voice.to_string()))?;
        if !utterance.lang.is_empty()
            && !found
                .languages
                .iter()
                .any(|held| primary(held) == primary(&utterance.lang))
        {
            return Err(SpeechError::WrongLanguage {
                name: found.name.to_string(),
                language: utterance.lang.clone(),
            });
        }
        if utterance.text.trim().is_empty() {
            return Ok(Pcm::default());
        }

        let ask = request_for(found, &utterance.text, &utterance.lang, &self.keys)?;
        let bytes = send(&ask, found.service)?;
        decode(&bytes, ask.container)
    }
}

/// Send one request, retrying once if the service asks us to wait.
///
/// Once, not repeatedly: a narration is thousands of requests and a service
/// that is rate-limiting us wants us to slow down, not to try harder. The
/// second refusal is reported to the reader, and whatever is driving the
/// narration can decide whether to carry on.
fn send(ask: &Ask, service: Service) -> Result<Vec<u8>> {
    match attempt(ask, service)? {
        Answer::Audio(bytes) => Ok(bytes),
        Answer::WaitThen(seconds) => {
            std::thread::sleep(Duration::from_secs(seconds));
            match attempt(ask, service)? {
                Answer::Audio(bytes) => Ok(bytes),
                Answer::WaitThen(_) => Err(SpeechError::Refused {
                    service: service.name(),
                    detail: "too many at once; it is still asking us to wait".to_string(),
                }),
            }
        }
    }
}

enum Answer {
    Audio(Vec<u8>),
    WaitThen(u64),
}

fn attempt(ask: &Ask, service: Service) -> Result<Answer> {
    let mut request = crate::fetch::agent()
        .post(&ask.url)
        // The status is wanted, not an error: a 429 carries the one header that
        // says what to do about it.
        .config()
        .http_status_as_error(false)
        .build()
        .header("Content-Type", ask.content_type);
    for (name, value) in &ask.headers {
        request = request.header(name, value);
    }

    let mut response = request
        .send(&ask.body)
        .map_err(|error| SpeechError::Unreachable {
            detail: match error {
                ureq::Error::Timeout(_) => "it did not answer in time".to_string(),
                _ => format!("{} could not be reached", service.name()),
            },
        })?;

    let status = response.status().as_u16();
    if status == 429 {
        let wait = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(2)
            .clamp(1, MAX_RETRY_SECONDS);
        return Ok(Answer::WaitThen(wait));
    }
    if !(200..300).contains(&status) {
        return Err(SpeechError::Refused {
            service: service.name(),
            detail: refusal(status),
        });
    }

    let bytes = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| SpeechError::Unreachable {
            detail: format!("{} stopped part way through", service.name()),
        })?;
    Ok(Answer::Audio(bytes))
}

/// What a status code means to a reader, in words they can act on.
fn refusal(status: u16) -> String {
    match status {
        400 => "it would not read that passage".to_string(),
        401 | 403 => "the key was not accepted".to_string(),
        404 => "that voice is not on this account".to_string(),
        413 => "the passage was too long to send".to_string(),
        402 | 429 => "this key's allowance is used up".to_string(),
        500..=599 => "the service is having trouble; try again later".to_string(),
        other => format!("it answered {other}"),
    }
}

/// What came back, read into samples.
pub fn decode(bytes: &[u8], container: Container) -> Result<Pcm> {
    match container {
        Container::Wav => Pcm::from_wav(bytes),
        Container::Raw { rate } => Pcm::from_s16le(bytes, rate),
        Container::Base64Wav => {
            #[derive(Deserialize)]
            struct Wrapped {
                #[serde(default)]
                audio_content: String,
            }
            let text = std::str::from_utf8(bytes).map_err(|_| SpeechError::Undecodable {
                detail: "the answer was not text".to_string(),
            })?;
            // Google writes it as audioContent; serde is told the shape rather
            // than the crate acquiring a rename attribute for one field.
            let value: serde_json::Value =
                serde_json::from_str(text).map_err(|error| SpeechError::Undecodable {
                    detail: error.to_string(),
                })?;
            let wrapped = Wrapped {
                audio_content: value
                    .get("audioContent")
                    .and_then(|it| it.as_str())
                    .unwrap_or_default()
                    .to_string(),
            };
            if wrapped.audio_content.is_empty() {
                return Err(SpeechError::Undecodable {
                    detail: "there was no audio in the answer".to_string(),
                });
            }
            let decoded = BASE64
                .decode(wrapped.audio_content.as_bytes())
                .map_err(|error| SpeechError::Undecodable {
                    detail: error.to_string(),
                })?;
            Pcm::from_wav(&decoded)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::narrate::score::UtteranceKind;

    /// Every test in this module runs with the network off. The only paths that
    /// would reach it are [`send`] and [`attempt`], and nothing here calls
    /// them: the request is built and read, and the answer is a fixture.
    fn keys() -> Keys {
        Keys {
            openai: Some("sk-test".to_string()),
            elevenlabs: Some("xi-test".to_string()),
            azure: Some("az-test".to_string()),
            azure_region: Some("westeurope".to_string()),
            google: Some("gg-test".to_string()),
        }
    }

    fn voice(id: &str) -> &'static CloudVoice {
        voice_for(id).expect("a voice in the catalogue")
    }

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

    #[test]
    fn the_catalogue_is_coherent() {
        assert!(!CATALOGUE.is_empty());
        let mut ids: Vec<String> = CATALOGUE.iter().map(CloudVoice::id).collect();
        ids.sort();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count, "two voices share an id");

        for voice in CATALOGUE {
            assert!(!voice.name.is_empty());
            assert!(!voice.key.is_empty());
            assert!(!voice.languages.is_empty(), "{}", voice.name);
            assert!(voice.id().starts_with(CLOUD_PREFIX));
            assert_eq!(voice_for(&voice.id()), Some(voice));
        }
        for service in SERVICES {
            assert!(
                CATALOGUE.iter().any(|v| v.service == service),
                "{} offers nothing",
                service.name()
            );
            assert_eq!(
                service.key_setting(),
                format!("voice.{}.key", service.slug())
            );
        }
        assert!(voice_for("cloud:openai:nobody").is_none());
        assert!(voice_for("cloud:nowhere:alloy").is_none());
        assert!(voice_for("neural:ru_RU-irina-medium").is_none());
        assert!(voice_for("cloud:alloy").is_none());
    }

    #[test]
    fn with_no_key_the_engine_offers_nothing_and_sends_nothing() {
        let empty = Cloud::default();
        assert!(empty.voices().is_empty(), "no key, no voices");
        assert!(empty.configured().is_empty());

        let refusal = empty
            .speak(&utterance("Hello.", "en"), "cloud:openai:alloy")
            .expect_err("nothing is configured");
        let sentence = refusal.to_string();
        assert!(sentence.contains("OpenAI"), "{sentence}");
        assert!(sentence.contains("Settings"), "{sentence}");
        assert!(!sentence.contains("API"), "no jargon: {sentence}");

        // And with one key, only that service's voices.
        let one = Cloud::new(Keys {
            openai: Some("sk-test".to_string()),
            ..Keys::default()
        });
        let offered = one.voices();
        assert!(!offered.is_empty());
        assert!(offered.iter().all(|v| v.id.starts_with("cloud:openai:")));
        assert!(offered.iter().all(|v| v.kind == VoiceKind::Cloud));
        assert!(offered.iter().all(|v| v.download.is_none()));
        assert_eq!(one.configured(), vec![Service::OpenAi]);
    }

    #[test]
    fn azure_without_a_region_is_not_configured() {
        let half = Keys {
            azure: Some("az-test".to_string()),
            ..Keys::default()
        };
        assert!(
            half.of(Service::Azure).is_none(),
            "a key alone is not enough"
        );
        assert!(Cloud::new(half).voices().is_empty());

        let whole = Keys {
            azure: Some("az-test".to_string()),
            azure_region: Some("westeurope".to_string()),
            ..Keys::default()
        };
        assert_eq!(whole.of(Service::Azure), Some("az-test"));
        assert!(!Cloud::new(whole).voices().is_empty());
    }

    #[test]
    fn a_key_pasted_with_its_region_in_front_is_read_as_both() {
        let mut library = Library::open_in_memory().expect("a library");
        library
            .set_setting(&Service::Azure.key_setting(), " northeurope:az-test ")
            .expect("a key");
        let read = Keys::from_library(&library);
        assert_eq!(read.azure.as_deref(), Some("az-test"));
        assert_eq!(read.azure_region.as_deref(), Some("northeurope"));

        // Or on two rows, which is the other way the reader may have it.
        let mut apart = Library::open_in_memory().expect("a library");
        apart
            .set_setting(&Service::Azure.key_setting(), "az-test")
            .expect("a key");
        apart
            .set_setting(&Service::Azure.region_setting(), "eastus")
            .expect("a region");
        let read = Keys::from_library(&apart);
        assert_eq!(read.of(Service::Azure), Some("az-test"));
        assert_eq!(read.azure_region.as_deref(), Some("eastus"));

        // An empty row is not a key.
        let mut blank = Library::open_in_memory().expect("a library");
        blank
            .set_setting(&Service::OpenAi.key_setting(), "   ")
            .expect("a blank");
        assert!(Keys::from_library(&blank).of(Service::OpenAi).is_none());
        assert!(
            Keys::from_library(&Library::open_in_memory().expect("a library"))
                .of(Service::Google)
                .is_none()
        );
    }

    #[test]
    fn an_openai_request_is_built_the_way_openai_reads_it() {
        let ask = request_for(voice("cloud:openai:fable"), "Он сказал: да.", "ru", &keys())
            .expect("a request");
        assert_eq!(ask.url, "https://api.openai.com/v1/audio/speech");
        assert_eq!(ask.content_type, "application/json");
        assert_eq!(
            ask.headers.get("Authorization").map(String::as_str),
            Some("Bearer sk-test")
        );
        assert_eq!(ask.container, Container::Wav);

        let body: serde_json::Value = serde_json::from_slice(&ask.body).expect("the body is JSON");
        assert_eq!(body["model"], "gpt-4o-mini-tts");
        assert_eq!(body["voice"], "fable");
        assert_eq!(body["input"], "Он сказал: да.");
        assert_eq!(
            body["response_format"], "wav",
            "a container we can read without a decoder"
        );
        assert_eq!(
            body.as_object().expect("an object").len(),
            4,
            "nothing about the reader or the book goes with it"
        );
    }

    #[test]
    fn an_elevenlabs_request_asks_for_raw_samples() {
        let ask = request_for(
            voice("cloud:elevenlabs:21m00Tcm4TlvDq8ikWAM"),
            "Yes.",
            "en",
            &keys(),
        )
        .expect("a request");
        assert_eq!(
            ask.url,
            "https://api.elevenlabs.io/v1/text-to-speech/21m00Tcm4TlvDq8ikWAM?output_format=pcm_24000"
        );
        assert_eq!(
            ask.headers.get("xi-api-key").map(String::as_str),
            Some("xi-test")
        );
        assert!(
            !ask.headers.contains_key("Authorization"),
            "not a bearer token"
        );
        assert_eq!(ask.container, Container::Raw { rate: 24_000 });

        let body: serde_json::Value = serde_json::from_slice(&ask.body).expect("JSON");
        assert_eq!(body["text"], "Yes.");
        assert_eq!(body["model_id"], "eleven_multilingual_v2");
        assert_eq!(body.as_object().expect("an object").len(), 2);
    }

    #[test]
    fn an_azure_request_is_ssml_with_the_book_escaped_into_it() {
        let ask = request_for(
            voice("cloud:azure:ru-RU-SvetlanaNeural"),
            "«Да, — сказал он, — & <нет>».",
            "ru-RU",
            &keys(),
        )
        .expect("a request");
        assert_eq!(
            ask.url,
            "https://westeurope.tts.speech.microsoft.com/cognitiveservices/v1"
        );
        assert_eq!(ask.content_type, "application/ssml+xml");
        assert_eq!(
            ask.headers
                .get("Ocp-Apim-Subscription-Key")
                .map(String::as_str),
            Some("az-test")
        );
        assert_eq!(
            ask.headers
                .get("X-Microsoft-OutputFormat")
                .map(String::as_str),
            Some("riff-24khz-16bit-mono-pcm"),
            "a WAV container, so no decoder is needed"
        );
        assert_eq!(ask.container, Container::Wav);

        let body = ask.body_text();
        assert!(body.starts_with("<speak version=\"1.0\""), "{body}");
        assert!(body.contains("xml:lang=\"ru-RU\""), "{body}");
        assert!(
            body.contains("<voice name=\"ru-RU-SvetlanaNeural\">"),
            "{body}"
        );
        assert!(body.ends_with("</voice></speak>"), "{body}");
        assert!(
            body.contains("&amp;") && body.contains("&lt;нет&gt;"),
            "{body}"
        );
        assert!(
            !body.contains("<нет>"),
            "a book full of angle brackets is not markup: {body}"
        );
    }

    #[test]
    fn a_google_request_names_the_language_and_asks_for_linear16() {
        let ask = request_for(voice("cloud:google:ru-RU-Wavenet-A"), "Да.", "ru", &keys())
            .expect("a request");
        assert_eq!(
            ask.url, "https://texttospeech.googleapis.com/v1/text:synthesize?key=gg%2Dtest",
            "the key goes in the address, so it is escaped for one"
        );
        assert!(ask.headers.is_empty(), "no key in a header as well");
        assert_eq!(ask.container, Container::Base64Wav);

        let body: serde_json::Value = serde_json::from_slice(&ask.body).expect("JSON");
        assert_eq!(body["input"]["text"], "Да.");
        assert_eq!(body["voice"]["name"], "ru-RU-Wavenet-A");
        assert_eq!(body["voice"]["languageCode"], "ru-RU");
        assert_eq!(body["audioConfig"]["audioEncoding"], "LINEAR16");
        assert_eq!(body["audioConfig"]["sampleRateHertz"], 24_000);
    }

    #[test]
    fn a_multilingual_voice_is_asked_in_the_language_of_the_passage() {
        let english = request_for(voice("cloud:google:en-US-Neural2-C"), "Yes.", "ru", &keys())
            .expect("a request");
        let body: serde_json::Value = serde_json::from_slice(&english.body).expect("JSON");
        assert_eq!(
            body["voice"]["languageCode"], "en-US",
            "a voice that does not hold Russian is still asked in its own language"
        );

        let azure = request_for(
            voice("cloud:azure:en-GB-SoniaNeural"),
            "Yes.",
            "en-US",
            &keys(),
        )
        .expect("a request");
        assert!(
            azure.body_text().contains("xml:lang=\"en-GB\""),
            "the tag the voice actually holds"
        );
    }

    #[test]
    fn no_request_is_built_without_the_key_it_needs() {
        let none = Keys::default();
        for voice in CATALOGUE {
            let refusal =
                request_for(voice, "Hello.", "en", &none).expect_err("no key, no request");
            assert!(
                matches!(refusal, SpeechError::NoKey { .. }),
                "{}",
                voice.name
            );
            assert!(
                refusal.to_string().contains(voice.service.name()),
                "the reader is told which key: {refusal}"
            );
        }
    }

    #[test]
    fn a_passage_longer_than_we_will_send_is_cut_on_a_word() {
        let long = "слово ".repeat(2_000);
        let ask =
            request_for(voice("cloud:openai:alloy"), &long, "ru", &keys()).expect("a request");
        let body: serde_json::Value = serde_json::from_slice(&ask.body).expect("JSON");
        let sent = body["input"].as_str().expect("text");
        assert!(
            sent.chars().count() <= MAX_CHARS,
            "{}",
            sent.chars().count()
        );
        assert!(sent.ends_with("слово"), "the request ends on a word");

        assert_eq!(clamp("Curiouser."), "Curiouser.");
        assert_eq!(clamp(&"д".repeat(MAX_CHARS * 2)).chars().count(), MAX_CHARS);
    }

    #[test]
    fn a_voice_is_not_asked_to_read_a_language_it_does_not_hold() {
        let cloud = Cloud::new(keys());
        let refusal = cloud
            .speak(
                &utterance("Он сказал: да.", "ru"),
                "cloud:azure:en-US-AriaNeural",
            )
            .expect_err("Aria does not read Russian");
        assert!(
            matches!(refusal, SpeechError::WrongLanguage { .. }),
            "{refusal}"
        );
        assert!(refusal.to_string().contains("Aria"), "{refusal}");

        let unknown = cloud
            .speak(&utterance("Yes.", "en"), "cloud:openai:nobody")
            .expect_err("no such voice");
        assert!(matches!(unknown, SpeechError::NoSuchVoice(_)));

        // Nothing to say goes nowhere at all.
        let nothing = cloud
            .speak(&utterance("   ", "en"), "cloud:openai:alloy")
            .expect("silence is not a failure");
        assert!(nothing.is_empty());
    }

    #[test]
    fn what_comes_back_is_read_by_the_container_it_was_asked_for() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = std::io::Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut wav, spec).expect("a writer");
            for sample in [0i16, 1000, -1000] {
                writer.write_sample(sample).expect("a sample");
            }
            writer.finalize().expect("finalised");
        }
        let wav = wav.into_inner();

        let read = decode(&wav, Container::Wav).expect("a WAV answer");
        assert_eq!(read.rate, 24_000);
        assert_eq!(read.samples, vec![0, 1000, -1000]);

        let raw = decode(&[0x00, 0x00, 0xE8, 0x03], Container::Raw { rate: 24_000 })
            .expect("raw samples");
        assert_eq!(raw.samples, vec![0, 1000]);
        assert_eq!(raw.rate, 24_000);

        let wrapped = format!("{{\"audioContent\":\"{}\"}}", BASE64.encode(&wav));
        let unwrapped = decode(wrapped.as_bytes(), Container::Base64Wav).expect("Google's answer");
        assert_eq!(unwrapped.samples, vec![0, 1000, -1000]);
    }

    #[test]
    fn an_answer_that_is_not_audio_is_refused_with_a_sentence() {
        for (bytes, container) in [
            (b"{\"error\":\"nope\"}".to_vec(), Container::Wav),
            (b"{}".to_vec(), Container::Base64Wav),
            (b"not json".to_vec(), Container::Base64Wav),
            (
                b"{\"audioContent\":\"not base64!!\"}".to_vec(),
                Container::Base64Wav,
            ),
            (vec![0x01], Container::Raw { rate: 24_000 }),
        ] {
            let refusal = decode(&bytes, container).expect_err("not audio");
            assert!(
                matches!(refusal, SpeechError::Undecodable { .. }),
                "{refusal}"
            );
        }
    }

    #[test]
    fn a_refusal_reaches_the_reader_as_a_sentence() {
        for (status, expected) in [
            (401u16, "the key was not accepted"),
            (403, "the key was not accepted"),
            (402, "this key's allowance is used up"),
            (404, "that voice is not on this account"),
            (503, "the service is having trouble"),
            (418, "it answered 418"),
        ] {
            let sentence = refusal(status);
            assert!(sentence.contains(expected), "{status}: {sentence}");
        }
        let whole = SpeechError::Refused {
            service: Service::ElevenLabs.name(),
            detail: refusal(401),
        }
        .to_string();
        assert_eq!(whole, "ElevenLabs refused: the key was not accepted");
    }

    #[test]
    fn a_book_full_of_markup_characters_stays_text() {
        assert_eq!(escape("a & b"), "a &amp; b");
        assert_eq!(escape("<i>да</i>"), "&lt;i&gt;да&lt;/i&gt;");
        assert_eq!(
            escape("\"quoted\" and 'quoted'"),
            "&quot;quoted&quot; and &apos;quoted&apos;"
        );
        assert_eq!(
            escape("a\u{0007}b"),
            "a b",
            "a control character is not markup"
        );
        assert_eq!(escape("«Да»"), "«Да»", "and a guillemet is not either");
    }
}
