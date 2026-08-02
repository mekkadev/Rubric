//! Voices that run on this machine.
//!
//! A VITS model from the Piper family is one `.onnx` file of about sixty
//! megabytes and one `.onnx.json` beside it that says how to drive it. Given
//! both, a chapter can be narrated with the network off, for nothing, at
//! several times real time. That is the whole attraction, and this module is
//! the four things it takes: a registry of which models exist, a download that
//! is checked against a digest before it is installed, the inference itself,
//! and — the hard part — turning words into the symbols the model was trained
//! on.
//!
//! # The phonemes, honestly
//!
//! Piper models are trained on espeak-ng's phoneme output. espeak-ng is a C
//! library, we are not adding one, and there is no pure-Rust replacement for
//! its pronunciation dictionaries. Every model in the Piper collection — all
//! thirty-odd languages of it, checked, not assumed — declares
//! `phoneme_type: espeak`; not one accepts graphemes, so the easy route does
//! not exist. What this module does instead is stated plainly:
//!
//! * **If `espeak-ng` is installed on the machine**, we run it and every
//!   language its models cover is pronounced exactly as they were trained.
//!   Nothing is linked; it is a program, found on `PATH` or in the usual
//!   Homebrew and MacPorts places, and if it is absent nothing breaks.
//! * **Otherwise, Russian only**, from [`ru`] below: a grapheme-to-phoneme
//!   written against espeak-ng's own Russian output. Russian orthography is
//!   regular enough for this to be worth doing — palatalisation, voicing
//!   assimilation, final devoicing and the iotated vowels all follow from the
//!   spelling. **Stress does not.** Russian stress is lexical and unpredictable
//!   from spelling, and it is the thing the whole reading hangs on, because
//!   vowel reduction is driven by it: a narrator that does not know where the
//!   stress falls gives every vowel its full value and reads like a metronome.
//!   So it comes from four places, in order: an acute accent if the book prints
//!   one, the letter `ё`, a word with only one vowel and therefore no choice,
//!   and [`stress`] — 872,742 word forms from Wiktionary, a megabyte compiled
//!   into the binary. When none of them settles it the word is given its
//!   unreduced vowels and no stress mark, which is audibly even but is not the
//!   wrong word.
//! * **Every other language**, with no espeak-ng on the machine, is not
//!   offered at all. A voice that would mispronounce a book is worse than no
//!   voice, so [`Neural::voices`] does not list it and no reader can pick it
//!   and find out later.

use std::collections::HashMap;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::narrate::score::Utterance;
use crate::narrate::voice::{primary, Engine, Fetch, Pcm, Result, SpeechError, Voice, VoiceKind};

/// Prefix on every id this engine owns.
pub const NEURAL_PREFIX: &str = "neural:";

/// Where the models are published. Pinned to a tag, not to a branch: the
/// digests below were taken from this revision and only hold for it.
const RELEASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/";

/// The most we will read from the network for one file, a little above the
/// largest model in the registry. A model that grew is a model that changed,
/// and the digest would refuse it anyway.
const MAX_MODEL_BYTES: u64 = 256 * 1024 * 1024;

/// The most metadata we will read. The `.onnx.json` files are five kilobytes.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/* ---- The registry -------------------------------------------------------- */

/// One model that can be installed, and everything needed to fetch it and to
/// know it arrived intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// Piper's own name for the voice, which is also the filename stem and the
    /// part of the [`Voice::id`] after `neural:`.
    pub id: &'static str,
    /// What the reader sees.
    pub name: &'static str,
    /// BCP-47 tags, the first being the one it was trained on.
    pub languages: &'static [&'static str],
    /// Path under [`RELEASE`] of the `.onnx` file.
    pub path: &'static str,
    pub bytes: u64,
    /// Lowercase hex SHA-256 of the `.onnx` file.
    pub sha256: &'static str,
    /// SHA-256 of the `.onnx.json` beside it. The metadata decides the sample
    /// rate, the scales and every phoneme id, so it is checked exactly as
    /// carefully as the weights.
    pub config_sha256: &'static str,
}

impl Model {
    pub fn url(&self) -> String {
        format!("{RELEASE}{}", self.path)
    }

    pub fn config_url(&self) -> String {
        format!("{RELEASE}{}.json", self.path)
    }

    /// The voice id the reader's settings hold.
    pub fn voice_id(&self) -> String {
        format!("{NEURAL_PREFIX}{}", self.id)
    }

    /// Whether this model can be driven with nothing but what is in this crate.
    /// See the module documentation for why the answer is `ru` and nothing
    /// else.
    pub fn speaks_without_espeak(&self) -> bool {
        self.languages
            .first()
            .is_some_and(|tag| primary(tag) == "ru")
    }

    fn file(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.onnx", self.id))
    }

    fn config_file(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.onnx.json", self.id))
    }

    fn installed(&self, dir: &Path) -> bool {
        self.file(dir).is_file() && self.config_file(dir).is_file()
    }
}

/// Every model Rubric offers.
///
/// Deliberately short. The Piper collection runs to hundreds of voices and a
/// list of hundreds is not a choice, it is a chore; these are the ones worth
/// a reader's sixty megabytes in the two languages this product is built
/// around. Sizes and digests are the published files' own, at [`RELEASE`].
pub const REGISTRY: &[Model] = &[
    Model {
        id: "ru_RU-irina-medium",
        name: "Irina",
        languages: &["ru-RU"],
        path: "ru/ru_RU/irina/medium/ru_RU-irina-medium.onnx",
        bytes: 63_201_294,
        sha256: "8ff38212d23da300bbe3705c645e6e5b9475f0bfde01558eb17813e22acaaaaa",
        config_sha256: "c2ec28bb38e2b59e93b959b3e40348c1afebbd272f30fed5d41205d08e98a9d7",
    },
    Model {
        id: "ru_RU-ruslan-medium",
        name: "Ruslan",
        languages: &["ru-RU"],
        path: "ru/ru_RU/ruslan/medium/ru_RU-ruslan-medium.onnx",
        bytes: 63_201_294,
        sha256: "72a5f88e0b20928064eb45d88e1daa21f8af62d18613580d32cbb4aed48dcf7f",
        config_sha256: "706a4fb17bc304abd07809b552deae615e64dcbffbfbd09854ba37ca59e88117",
    },
    Model {
        id: "ru_RU-denis-medium",
        name: "Denis",
        languages: &["ru-RU"],
        path: "ru/ru_RU/denis/medium/ru_RU-denis-medium.onnx",
        bytes: 63_201_294,
        sha256: "15fab56e11a097858ee115545d0f697fc2a316c41a291a5362349fb870411b0a",
        config_sha256: "831c860dac0b5073eaa81610a0a638ec23d90a6cf8e5f871b4485c2cec3767c8",
    },
    Model {
        id: "ru_RU-dmitri-medium",
        name: "Dmitri",
        languages: &["ru-RU"],
        path: "ru/ru_RU/dmitri/medium/ru_RU-dmitri-medium.onnx",
        bytes: 63_201_294,
        sha256: "f073356ebc4bd0f80c5af58df2953a5988bd5bdab1eb38635ce960b071fbefcb",
        config_sha256: "667ef3117bc642c2892dff7690d8bdc8ca4228aeaa783b2dc1416df632855e0d",
    },
    Model {
        id: "en_US-lessac-medium",
        name: "Lessac",
        languages: &["en-US"],
        path: "en/en_US/lessac/medium/en_US-lessac-medium.onnx",
        bytes: 63_201_294,
        sha256: "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f",
        config_sha256: "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0",
    },
    Model {
        id: "en_US-amy-medium",
        name: "Amy",
        languages: &["en-US"],
        path: "en/en_US/amy/medium/en_US-amy-medium.onnx",
        bytes: 63_201_294,
        sha256: "b3a6e47b57b8c7fbe6a0ce2518161a50f59a9cdd8a50835c02cb02bdd6206c18",
        config_sha256: "95a23eb4d42909d38df73bb9ac7f45f597dbfcde2d1bf9526fdeaf5466977d77",
    },
    Model {
        id: "en_US-ryan-high",
        name: "Ryan",
        languages: &["en-US"],
        path: "en/en_US/ryan/high/en_US-ryan-high.onnx",
        bytes: 120_786_792,
        sha256: "b3990d7606e183ec8dbfba70a4607074f162de1a0c412e0180d1ff60bb154eca",
        config_sha256: "c6d3b98f08315cb4bebf0d49d50fc4ff491b503c64b940cd3d5ca28543b48011",
    },
    Model {
        id: "en_GB-alan-medium",
        name: "Alan",
        languages: &["en-GB"],
        path: "en/en_GB/alan/medium/en_GB-alan-medium.onnx",
        bytes: 63_201_294,
        sha256: "0a309668932205e762801f1efc2736cd4b0120329622adf62be09e56339d3330",
        config_sha256: "c0f0d124e5895c00e7c03b35dcc8287f319a6998a365b182deb5c8e752ee8c1e",
    },
    Model {
        id: "en_GB-jenny_dioco-medium",
        name: "Jenny",
        languages: &["en-GB"],
        path: "en/en_GB/jenny_dioco/medium/en_GB-jenny_dioco-medium.onnx",
        bytes: 63_201_294,
        sha256: "469c630d209e139dd392a66bf4abde4ab86390a0269c1e47b4e5d7ce81526b01",
        config_sha256: "a9a7a93a317c9a3cb6563e37eb057df9ef09c06188a8a4341b0fcb58cba54dd4",
    },
    Model {
        id: "en_GB-cori-high",
        name: "Cori",
        languages: &["en-GB"],
        path: "en/en_GB/cori/high/en_GB-cori-high.onnx",
        bytes: 114_219_352,
        sha256: "470b4dd634c98f8a4850d7626ffc3dfc90774628eeef6605a6dd8f88f30a5903",
        config_sha256: "9e7fb5b5671612c22f3c81cbe46c1ae87b031a4632bcb509e499dad6f1e2adec",
    },
];

/// The model a voice id names, if any.
pub fn model_for(voice_id: &str) -> Option<&'static Model> {
    let id = voice_id.strip_prefix(NEURAL_PREFIX)?;
    REGISTRY.iter().find(|model| model.id == id)
}

/* ---- What the metadata says --------------------------------------------- */

/// The `.onnx.json` beside a model, which is the only place the sample rate,
/// the scales and the phoneme ids are written down.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub audio: Audio,
    #[serde(default)]
    pub inference: Inference,
    /// `espeak` for every model published so far. `text` would mean the model
    /// takes lowercased codepoints and needs no phonemiser at all; the branch
    /// is here because the format allows it, and it is driven if it ever shows
    /// up.
    #[serde(default)]
    pub phoneme_type: PhonemeType,
    #[serde(default)]
    pub espeak: Espeak,
    /// Symbol to model input id. Piper writes a list per symbol; every model in
    /// the collection uses lists of one.
    #[serde(default)]
    pub phoneme_id_map: HashMap<String, Vec<i64>>,
    #[serde(default = "one")]
    pub num_speakers: i64,
}

fn one() -> i64 {
    1
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Audio {
    pub sample_rate: u32,
}

impl Default for Audio {
    fn default() -> Audio {
        Audio {
            sample_rate: 22_050,
        }
    }
}

/// The three scales the metadata names, and the only knobs a VITS model has.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Inference {
    /// How much variation in the acoustic detail. Higher is more expressive and
    /// less steady.
    pub noise_scale: f32,
    /// How long each phoneme is held. Above one is slower.
    pub length_scale: f32,
    /// How much variation in the phoneme durations, which is what stops a
    /// reading from sounding metronomic.
    pub noise_w: f32,
}

impl Default for Inference {
    fn default() -> Inference {
        Inference {
            noise_scale: 0.667,
            length_scale: 1.0,
            noise_w: 0.8,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Espeak {
    /// The espeak-ng voice name, `ru` or `en-us`. Handed straight to the
    /// binary when there is one.
    #[serde(default)]
    pub voice: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhonemeType {
    #[default]
    Espeak,
    Text,
}

impl Config {
    /// Read a `.onnx.json`. Nothing here may panic: this is a file off the
    /// network.
    pub fn parse(json: &str) -> Result<Config> {
        let config: Config = serde_json::from_str(json).map_err(|error| SpeechError::Broken {
            detail: format!("the voice's metadata could not be read: {error}"),
        })?;
        if config.phoneme_id_map.is_empty() {
            return Err(SpeechError::Broken {
                detail: "the voice's metadata lists no phonemes".to_string(),
            });
        }
        if config.audio.sample_rate == 0 {
            return Err(SpeechError::Broken {
                detail: "the voice's metadata gives no sample rate".to_string(),
            });
        }
        Ok(config)
    }

    fn id(&self, symbol: &str) -> Option<i64> {
        self.phoneme_id_map.get(symbol)?.first().copied()
    }

    /// Phoneme symbols to model input ids, in Piper's own arrangement: begin,
    /// then every symbol with a pad between, then end. Symbols the model does
    /// not know are dropped rather than mapped to something else.
    pub fn ids(&self, phonemes: &str) -> Vec<i64> {
        let mut ids = Vec::with_capacity(phonemes.chars().count() * 2 + 2);
        let pad = self.id("_");
        if let Some(bos) = self.id("^") {
            ids.push(bos);
        }
        if let Some(pad) = pad {
            ids.push(pad);
        }
        for symbol in phonemes.chars() {
            let mut buffer = [0u8; 4];
            if let Some(id) = self.id(symbol.encode_utf8(&mut buffer)) {
                ids.push(id);
                if let Some(pad) = pad {
                    ids.push(pad);
                }
            }
        }
        if let Some(eos) = self.id("$") {
            ids.push(eos);
        }
        ids
    }
}

/* ---- Installing --------------------------------------------------------- */

/// Where models live under the application's support directory. The shell knows
/// the real path; this is the leaf it appends.
pub const VOICES_FOLDER: &str = "voices";

/// Check bytes against a digest written as hex.
///
/// This is the whole reason a digest is in the registry: a model is a program
/// we are about to run, arriving over somebody else's CDN, and sixty megabytes
/// truncated by a dropped connection looks exactly like sixty megabytes that
/// were tampered with. Both are refused the same way.
pub fn digest_matches(bytes: &[u8], expected: &str) -> bool {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    same(&hasher.finalize(), expected)
}

/// The same check for a file, which is read a piece at a time rather than into
/// memory: a model is a hundred megabytes and there is no reason for all of it
/// to be resident at once.
fn file_digest_matches(path: &Path, expected: &str) -> Result<bool> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(same(&hasher.finalize(), expected))
}

/// Compare a digest with the hex it is written as in the registry. Constant
/// nothing, deliberately plain: this is an integrity check, not a secret.
fn same(actual: &[u8], expected: &str) -> bool {
    let expected = expected.trim();
    if expected.len() != actual.len() * 2 {
        return false;
    }
    expected
        .as_bytes()
        .chunks_exact(2)
        .zip(actual.iter())
        .all(|(hex, byte)| {
            let text = std::str::from_utf8(hex).unwrap_or("??");
            u8::from_str_radix(text, 16).is_ok_and(|value| value == *byte)
        })
}

/// Fetch a model into `dir`, with the reader's consent already given.
///
/// Resumable: the download goes to a `.part` file beside its destination and a
/// second attempt asks the server to continue from where the first stopped.
/// A server that ignores the range starts the file again rather than producing
/// a file that is half one download and half another.
///
/// Nothing is installed until the digest matches. On a mismatch the partial
/// file is removed, so a corrupt download cannot be resumed into place.
pub fn install(model: &Model, dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;

    let config_bytes = get(&model.config_url(), MAX_CONFIG_BYTES)?;
    if !digest_matches(&config_bytes, model.config_sha256) {
        return Err(SpeechError::Corrupt);
    }
    // Parsed before it is written: metadata we cannot read is not metadata.
    let text = String::from_utf8_lossy(&config_bytes);
    Config::parse(&text)?;

    let weights = model.file(dir);
    let partial = weights.with_extension("onnx.part");
    resume(&model.url(), &partial, model.bytes)?;

    if !file_digest_matches(&partial, model.sha256)? {
        let _ = fs::remove_file(&partial);
        return Err(SpeechError::Corrupt);
    }

    write_atomically(&model.config_file(dir), &config_bytes)?;
    fs::rename(&partial, &weights)?;
    Ok(())
}

/// Remove an installed model. The reader gets their sixty megabytes back.
pub fn uninstall(model: &Model, dir: &Path) -> Result<()> {
    for path in [
        model.file(dir),
        model.config_file(dir),
        model.file(dir).with_extension("onnx.part"),
    ] {
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Continue `path` from however much of it is already there.
fn resume(url: &str, path: &Path, expected: u64) -> Result<()> {
    let have = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    if have >= expected {
        // Already the full length; the digest decides whether it is the right
        // full length.
        return Ok(());
    }

    let mut request = crate::fetch::agent().get(url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = request.call().map_err(unreachable)?;
    let continued = response.status().as_u16() == 206;

    let mut file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(continued)
        .truncate(!continued)
        .open(path)?;

    let allowance = MAX_MODEL_BYTES.saturating_sub(if continued { have } else { 0 });
    let mut reader = response.body_mut().with_config().limit(allowance).reader();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| SpeechError::Unreachable {
                detail: error.to_string(),
            })?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
    }
    file.flush()?;
    Ok(())
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    crate::fetch::agent()
        .get(url)
        .call()
        .map_err(unreachable)?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(unreachable)
}

fn unreachable(error: ureq::Error) -> SpeechError {
    let detail = match error {
        ureq::Error::StatusCode(404) => "the voice is no longer published there".to_string(),
        ureq::Error::StatusCode(code) => format!("the download answered {code}"),
        ureq::Error::BodyExceedsLimit(_) => {
            "the file was larger than the voice it claims to be".to_string()
        }
        _ => "the download could not be reached".to_string(),
    };
    SpeechError::Unreachable { detail }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = path.with_extension("writing");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

/* ---- The engine --------------------------------------------------------- */

/// The models on this machine, and the runtime that drives them.
///
/// Sessions are opened once and kept: loading sixty megabytes of weights takes
/// long enough that doing it per utterance would halve the speed of a
/// narration. The lock is around the whole session because ONNX Runtime's own
/// `Run` wants exclusive use of it, and a book is narrated one chapter at a
/// time anyway.
pub struct Neural {
    dir: PathBuf,
    espeak: Option<PathBuf>,
    /// Multiplies every model's own `length_scale`. One is the model's speed;
    /// above one is slower.
    pace: f32,
    open: Mutex<HashMap<String, Loaded>>,
}

struct Loaded {
    session: ort::session::Session,
    config: Config,
}

impl Neural {
    /// The engine, reading models from `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Neural {
        Neural {
            dir: dir.into(),
            espeak: espeak::binary(),
            pace: 1.0,
            open: Mutex::new(HashMap::new()),
        }
    }

    /// Set the reading speed from the reader's words-per-minute setting, taking
    /// the default 190 as the model's own pace. A model has no idea what a word
    /// is, so this is a stretch of every phoneme and nothing cleverer.
    pub fn paced(mut self, words_per_minute: u16) -> Neural {
        let wpm = f32::from(words_per_minute.clamp(60, 400));
        self.pace = 190.0 / wpm;
        self
    }

    /// Where this engine keeps its models.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether espeak-ng was found, which is what decides how many languages
    /// this engine offers.
    pub fn has_espeak(&self) -> bool {
        self.espeak.is_some()
    }

    /// Fetch a model. The reader has already been shown the size and said yes.
    pub fn install(&self, voice_id: &str) -> Result<()> {
        let model =
            model_for(voice_id).ok_or_else(|| SpeechError::NoSuchVoice(voice_id.to_string()))?;
        install(model, &self.dir)
    }

    pub fn uninstall(&self, voice_id: &str) -> Result<()> {
        let model =
            model_for(voice_id).ok_or_else(|| SpeechError::NoSuchVoice(voice_id.to_string()))?;
        if let Ok(mut open) = self.open.lock() {
            open.remove(model.id);
        }
        uninstall(model, &self.dir)
    }

    /// Which models this engine is willing to offer, and why.
    fn offered(&self) -> impl Iterator<Item = &'static Model> + '_ {
        REGISTRY
            .iter()
            .filter(|model| self.espeak.is_some() || model.speaks_without_espeak())
    }

    /// The phonemes for one passage, by whichever route this machine has.
    fn phonemes(&self, text: &str, lang: &str, config: &Config) -> Result<String> {
        if config.phoneme_type == PhonemeType::Text {
            return Ok(text.to_lowercase());
        }
        if let Some(binary) = &self.espeak {
            let voice = if config.espeak.voice.is_empty() {
                lang
            } else {
                &config.espeak.voice
            };
            return espeak::phonemise(binary, voice, text);
        }
        if primary(lang) == "ru" {
            let (phonemes, dropped) = ru::phonemise(text);
            if dropped {
                return Err(SpeechError::NoPhonemes {
                    language: lang.to_string(),
                });
            }
            return Ok(phonemes);
        }
        Err(SpeechError::NoPhonemes {
            language: lang.to_string(),
        })
    }

    /// Open a model, or return the one already open.
    fn load(&self, model: &Model) -> Result<()> {
        let mut open = self.open.lock().map_err(|_| SpeechError::Broken {
            detail: "the voice was left in an unusable state".to_string(),
        })?;
        if open.contains_key(model.id) {
            return Ok(());
        }
        if !model.installed(&self.dir) {
            return Err(SpeechError::NotInstalled {
                name: model.name.to_string(),
            });
        }

        let json = fs::read_to_string(model.config_file(&self.dir))?;
        let config = Config::parse(&json)?;
        let session = ort::session::Session::builder()
            .and_then(|mut builder| builder.commit_from_file(model.file(&self.dir)))
            .map_err(|error| SpeechError::Broken {
                detail: error.to_string(),
            })?;
        open.insert(model.id.to_string(), Loaded { session, config });
        Ok(())
    }
}

impl Engine for Neural {
    fn voices(&self) -> Vec<Voice> {
        self.offered()
            .map(|model| {
                let installed = model.installed(&self.dir);
                Voice {
                    id: model.voice_id(),
                    name: model.name.to_string(),
                    languages: model.languages.iter().map(|l| (*l).to_string()).collect(),
                    kind: VoiceKind::Neural,
                    note: if installed {
                        "on this Mac".to_string()
                    } else {
                        format!("{} MB to download", model.bytes.div_ceil(1_000_000))
                    },
                    download: Some(Fetch {
                        bytes: model.bytes,
                        installed,
                    }),
                }
            })
            .collect()
    }

    fn speak(&self, utterance: &Utterance, voice: &str) -> Result<Pcm> {
        let model = model_for(voice).ok_or_else(|| SpeechError::NoSuchVoice(voice.to_string()))?;
        if !self.offered().any(|offered| offered.id == model.id) {
            return Err(SpeechError::NoPhonemes {
                language: model
                    .languages
                    .first()
                    .copied()
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        let spoken = primary(model.languages.first().copied().unwrap_or_default());
        if !utterance.lang.is_empty() && primary(&utterance.lang) != spoken {
            return Err(SpeechError::WrongLanguage {
                name: model.name.to_string(),
                language: utterance.lang.clone(),
            });
        }

        self.load(model)?;
        let mut open = self.open.lock().map_err(|_| SpeechError::Broken {
            detail: "the voice was left in an unusable state".to_string(),
        })?;
        let loaded = open
            .get_mut(model.id)
            .ok_or_else(|| SpeechError::NotInstalled {
                name: model.name.to_string(),
            })?;

        let language = if utterance.lang.is_empty() {
            model.languages.first().copied().unwrap_or_default()
        } else {
            &utterance.lang
        };
        let phonemes = self.phonemes(&utterance.text, language, &loaded.config)?;
        let ids = loaded.config.ids(&phonemes);
        if ids.len() < 3 {
            // Nothing sayable in this passage: no sound, rather than a noise.
            return Ok(Pcm {
                samples: Vec::new(),
                rate: loaded.config.audio.sample_rate,
            });
        }
        infer(loaded, &ids, self.pace)
    }
}

/// One forward pass: phoneme ids in, waveform out.
fn infer(loaded: &mut Loaded, ids: &[i64], pace: f32) -> Result<Pcm> {
    let broken = |detail: String| SpeechError::Broken { detail };
    let scales = loaded.config.inference;
    let count = ids.len() as i64;

    let input = ort::value::Tensor::from_array(([1usize, ids.len()], ids.to_vec()))
        .map_err(|error| broken(error.to_string()))?;
    let lengths = ort::value::Tensor::from_array(([1usize], vec![count]))
        .map_err(|error| broken(error.to_string()))?;
    let scale_values = vec![
        scales.noise_scale,
        scales.length_scale * pace,
        scales.noise_w,
    ];
    let scale_tensor = ort::value::Tensor::from_array(([3usize], scale_values))
        .map_err(|error| broken(error.to_string()))?;

    let takes_speaker = loaded
        .session
        .inputs()
        .iter()
        .any(|input| input.name() == "sid");

    let outputs = if takes_speaker {
        let speaker = ort::value::Tensor::from_array(([1usize], vec![0i64]))
            .map_err(|error| broken(error.to_string()))?;
        loaded.session.run(ort::inputs![
            "input" => input,
            "input_lengths" => lengths,
            "scales" => scale_tensor,
            "sid" => speaker,
        ])
    } else {
        loaded.session.run(ort::inputs![
            "input" => input,
            "input_lengths" => lengths,
            "scales" => scale_tensor,
        ])
    }
    .map_err(|error| broken(error.to_string()))?;

    let value = outputs
        .get("output")
        .or_else(|| outputs.get("wav"))
        .ok_or_else(|| broken("the voice returned no audio".to_string()))?;
    let (_, samples) = value
        .try_extract_tensor::<f32>()
        .map_err(|error| broken(error.to_string()))?;

    Ok(Pcm::from_f32(samples, loaded.config.audio.sample_rate))
}

/* ---- espeak-ng, if the machine happens to have it ------------------------ */

/// Driving the `espeak-ng` **program**, when one is installed.
///
/// Not a dependency and not linked: the crate has no idea whether it exists,
/// asks once at startup, and carries on without it. When it is there, every
/// language in the registry is pronounced as the models were trained; when it
/// is not, only Russian is offered.
pub mod espeak {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use crate::narrate::voice::{Result, SpeechError};

    /// Places a Mac keeps it, in the order they are worth trying: Homebrew on
    /// Apple silicon, Homebrew on Intel, MacPorts, then a system install.
    const PLACES: &[&str] = &[
        "/opt/homebrew/bin/espeak-ng",
        "/usr/local/bin/espeak-ng",
        "/opt/local/bin/espeak-ng",
        "/usr/bin/espeak-ng",
    ];

    /// Find the binary, or decide there is none. Called once, when the engine
    /// is built.
    pub fn binary() -> Option<PathBuf> {
        for place in PLACES {
            let path = Path::new(place);
            if path.is_file() {
                return Some(path.to_path_buf());
            }
        }
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join("espeak-ng"))
            .find(|candidate| candidate.is_file())
    }

    /// Phonemise one passage. The text goes in on standard input so that no
    /// amount of punctuation in a book can turn into an argument.
    pub fn phonemise(binary: &Path, voice: &str, text: &str) -> Result<String> {
        let mut child = Command::new(binary)
            .arg("-q")
            .arg("--ipa")
            .arg("-v")
            .arg(voice)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| SpeechError::Broken {
                detail: format!("espeak-ng would not start: {error}"),
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write as _;
            // A broken pipe here is espeak exiting early; the status below says
            // so more usefully than this write does.
            let _ = stdin.write_all(text.as_bytes());
        }
        let finished = child
            .wait_with_output()
            .map_err(|error| SpeechError::Broken {
                detail: format!("espeak-ng did not finish: {error}"),
            })?;
        if !finished.status.success() {
            return Err(SpeechError::Broken {
                detail: "espeak-ng could not read that passage".to_string(),
            });
        }

        let out = String::from_utf8_lossy(&finished.stdout);
        Ok(out
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" "))
    }
}

/* ---- Russian, without espeak-ng ------------------------------------------ */

/// The stress dictionary, which is a file of its own because it is three
/// hundred lines and a megabyte of data, and a part of this module because it
/// exists for exactly one caller: [`ru`], below.
#[path = "stress.rs"]
pub mod stress;

/// Russian spelling to the phonemes a Piper model was trained on.
///
/// Written against espeak-ng's own Russian output, which is what the models
/// heard, and tested against passages recorded from it. What follows from the
/// spelling is done properly:
///
/// * palatalisation before `е ё и ю я ь`, with `ж ш ц` always hard and
///   `ч щ й` always soft;
/// * regressive voicing assimilation through a consonant cluster, with `в` not
///   voicing what precedes it;
/// * devoicing at the end of a word, through a final cluster;
/// * the iotated vowels, at the start of a word, after a vowel and after
///   `ь ъ`;
/// * the handful of spellings Russian does not read as written: `что`, the
///   genitive `-ого/-его`, and `-тся/-ться`.
///
/// What does **not** follow from the spelling is stress, and with it vowel
/// reduction. See [`stress`] for the three places it can come from and what
/// happens when none of them answers.
pub mod ru {
    /// Vowels, in the order their properties are indexed.
    const VOWELS: &str = "аеёиоуыэюя";
    /// Vowels that soften the consonant in front of them.
    const SOFTENING: &str = "еёиюя";
    /// Consonants that never soften, whatever follows.
    const ALWAYS_HARD: &str = "жшц";

    /// One letter of a word, resolved.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Unit {
        Vowel { ch: char, iotated: bool },
        Cons { ch: char, soft: bool, voiced: bool },
    }

    /// Phonemise a passage. Returns the phonemes and whether anything had to be
    /// dropped for want of a pronunciation — a Latin word left in a Russian
    /// sentence, most often — so the caller can refuse rather than quietly read
    /// half a sentence.
    ///
    /// A word is phonemised knowing the word before it, because that is what
    /// tells `за́мок` from `замо́к`: see [`super::stress`]. Only the word
    /// immediately before, and only across a space — a comma or a full stop
    /// ends the run, since a preposition on the far side of a clause boundary
    /// governs nothing here.
    pub fn phonemise(text: &str) -> (String, bool) {
        let mut out = String::new();
        let mut dropped = false;
        let mut word = String::new();
        let mut before: Option<String> = None;

        for ch in text.chars().chain(std::iter::once(' ')) {
            if is_word_char(ch) {
                word.push(ch);
                continue;
            }
            if !word.is_empty() {
                match word_phonemes(&word, before.as_deref()) {
                    Some(phonemes) => out.push_str(&phonemes),
                    None => dropped = true,
                }
                before = Some(word.to_lowercase());
                word.clear();
            }
            if let Some(mark) = punctuation(ch) {
                out.push_str(mark);
                if mark != " " {
                    before = None;
                }
            }
        }
        (squeeze(&out), dropped)
    }

    /// Anything that is part of a word rather than between words. Deliberately
    /// wider than Cyrillic: a Latin word or a bare figure left in a Russian
    /// sentence has to be *noticed* so it can be reported, and a run of letters
    /// silently turned into spaces would not be.
    fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '\u{0301}'
    }

    fn is_cyrillic(ch: char) -> bool {
        matches!(ch, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
    }

    /// Punctuation the models were trained with. Anything else is a space:
    /// a symbol the model has no id for would be dropped by the id map anyway,
    /// and a word boundary is the safer thing to leave behind.
    fn punctuation(ch: char) -> Option<&'static str> {
        Some(match ch {
            ',' | ';' => ",",
            '.' => ".",
            '!' => "!",
            '?' => "?",
            ':' => ":",
            '"' | '«' | '»' | '“' | '”' => "\"",
            '(' | '[' => "(",
            ')' | ']' => ")",
            '\'' | '’' => "'",
            // A dash between clauses is a breath, and a comma is how this
            // phoneme set spells one. A hyphen inside a word is only a word
            // boundary — `кто-то` is two words to say and one to read.
            '—' | '–' => ",",
            '-' => " ",
            '…' => "...",
            _ if ch.is_whitespace() => " ",
            _ => " ",
        })
    }

    fn squeeze(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut last_space = true;
        for ch in text.chars() {
            if ch == ' ' {
                if !last_space {
                    out.push(' ');
                }
                last_space = true;
            } else {
                out.push(ch);
                last_space = false;
            }
        }
        out.trim().to_string()
    }

    /// One word, and the word before it. `None` when there is nothing Cyrillic
    /// in it to pronounce.
    fn word_phonemes(raw: &str, before: Option<&str>) -> Option<String> {
        let lower = raw.to_lowercase();
        if !lower.chars().any(is_cyrillic) {
            return None;
        }
        let accent = marked_vowel(&lower);
        let letters: String = lower.chars().filter(|c| is_cyrillic(*c)).collect();
        let placed = accent.or_else(|| stress(&letters, before));
        let spelling = respell(&letters);
        Some(render(&units(&spelling), placed))
    }

    /// The vowel a printed acute marks, counted in vowels. Books that set
    /// stress — dictionaries, verse, anything for learners — settle the
    /// question themselves, and nothing else needs to be consulted.
    fn marked_vowel(word: &str) -> Option<usize> {
        let mut index = 0usize;
        let mut previous_was_vowel = false;
        for ch in word.chars() {
            if ch == '\u{0301}' && previous_was_vowel {
                return Some(index - 1);
            }
            if VOWELS.contains(ch) {
                index += 1;
                previous_was_vowel = true;
            } else {
                previous_was_vowel = false;
            }
        }
        None
    }

    /// Which vowel of a word is stressed, counted from zero.
    ///
    /// Three answers and one refusal: `ё` is always stressed, a word with one
    /// vowel has no choice, and [`super::stress`] is the dictionary — Wiktionary's
    /// Russian, whole paradigms and all. `before` is the word in front of this
    /// one, which is how a homograph is settled where it can be settled;
    /// see that module for what happens when it cannot.
    ///
    /// Anything the dictionary does not hold returns `None`, and [`render`]
    /// then leaves the vowels unreduced and prints no stress mark — the model
    /// reads the word evenly, which is wrong the way a foreigner is wrong, not
    /// wrong the way a different word is wrong.
    pub fn stress(word: &str, before: Option<&str>) -> Option<usize> {
        let vowels: Vec<char> = word.chars().filter(|c| VOWELS.contains(*c)).collect();
        if vowels.is_empty() {
            return None;
        }
        if let Some(at) = vowels.iter().position(|c| *c == 'ё') {
            return Some(at);
        }
        if vowels.len() == 1 {
            return Some(0);
        }
        super::stress::look_up(word, super::stress::expected(before))
    }

    /// The spellings Russian does not read as written. Short on purpose: every
    /// entry is a rule with no exceptions worth the bytes, and a longer list
    /// would be a pronunciation dictionary, which is the thing we do not have.
    fn respell(word: &str) -> String {
        let fixed = match word {
            "что" | "чтоб" => return word.replacen("ч", "ш", 1),
            "чтобы" => return "штобы".to_string(),
            "конечно" => return "конешно".to_string(),
            "скучно" => return "скушно".to_string(),
            "сегодня" => return "севодня".to_string(),
            other => other,
        };
        // The genitive ending, which is written with г and said with в.
        let mut out = fixed.to_string();
        if out.chars().count() > 3 {
            for ending in ["ого", "его"] {
                if out.ends_with(ending) {
                    let head = out.len() - ending.len();
                    out = format!("{}{}во", &out[..head], ending.chars().next().unwrap_or('о'));
                    break;
                }
            }
        }
        // Reflexive -тся / -ться, which is said as a long ц.
        if out.ends_with("ться") {
            let head = out.len() - "ться".len();
            out = format!("{}цца", &out[..head]);
        } else if out.ends_with("тся") {
            let head = out.len() - "тся".len();
            out = format!("{}цца", &out[..head]);
        }
        out
    }

    /// Resolve every letter into a unit: which consonants are soft, which
    /// vowels carry a `j`, and which obstruents have taken their neighbour's
    /// voicing.
    fn units(word: &str) -> Vec<Unit> {
        let letters: Vec<char> = word.chars().collect();
        let mut units: Vec<Unit> = Vec::with_capacity(letters.len());

        for (at, ch) in letters.iter().copied().enumerate() {
            let next = letters.get(at + 1).copied();
            if ch == 'ь' || ch == 'ъ' {
                if ch == 'ь' {
                    if let Some(Unit::Cons { soft, .. }) = units.last_mut() {
                        *soft = true;
                    }
                }
                continue;
            }
            if VOWELS.contains(ch) {
                let previous = letters[..at]
                    .iter()
                    .rev()
                    .find(|c| **c != '\u{0301}')
                    .copied();
                let iotated = match ch {
                    'е' | 'ё' | 'ю' | 'я' => match previous {
                        None => true,
                        Some(p) => VOWELS.contains(p) || p == 'ь' || p == 'ъ',
                    },
                    'и' => previous == Some('ь'),
                    _ => false,
                };
                units.push(Unit::Vowel { ch, iotated });
                continue;
            }
            if !is_cyrillic(ch) {
                continue;
            }
            let soft = match ch {
                'ч' | 'щ' | 'й' => true,
                _ if ALWAYS_HARD.contains(ch) => false,
                _ => next.is_some_and(|n| SOFTENING.contains(n) || n == 'ь'),
            };
            units.push(Unit::Cons {
                ch,
                soft,
                voiced: voiced_by_spelling(ch),
            });
        }

        assimilate(&mut units);
        units
    }

    /// Voicing runs backwards through a cluster and off the end of the word.
    fn assimilate(units: &mut [Unit]) {
        // The end of a word devoices whatever is standing there.
        let mut imposed = Some(false);
        for unit in units.iter_mut().rev() {
            match unit {
                Unit::Vowel { .. } => imposed = None,
                Unit::Cons { ch, voiced, .. } => match kind(*ch) {
                    // Sonorants neither devoice nor voice their neighbours.
                    Kind::Sonorant => imposed = None,
                    // х ц ч щ have no voiced partner, so they cannot take a
                    // neighbour's voicing — but they still impose their own:
                    // `вход` is said with an f.
                    Kind::VoicelessOnly => imposed = Some(false),
                    Kind::Paired => {
                        let resolved = imposed.unwrap_or(*voiced);
                        *voiced = resolved;
                        // в is the exception every grammar names: it takes the
                        // voicing of what follows, and imposes none on what
                        // precedes — `свой` keeps its s.
                        imposed = if *ch == 'в' && resolved {
                            None
                        } else {
                            Some(resolved)
                        };
                    }
                },
            }
        }
    }

    /// What a consonant does to the voicing of the one before it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Paired,
        VoicelessOnly,
        Sonorant,
    }

    fn kind(ch: char) -> Kind {
        match ch {
            'б' | 'п' | 'в' | 'ф' | 'г' | 'к' | 'д' | 'т' | 'ж' | 'ш' | 'з' | 'с' => {
                Kind::Paired
            }
            'х' | 'ц' | 'ч' | 'щ' => Kind::VoicelessOnly,
            _ => Kind::Sonorant,
        }
    }

    fn voiced_by_spelling(ch: char) -> bool {
        matches!(ch, 'б' | 'в' | 'г' | 'д' | 'ж' | 'з')
    }

    /// The consonant symbols, in the voicing they ended up with.
    fn consonant(ch: char, voiced: bool) -> &'static str {
        match (ch, voiced) {
            ('б', true) => "b",
            ('б', false) | ('п', false) => "p",
            ('п', true) => "b",
            ('в', true) => "v",
            ('в', false) | ('ф', false) => "f",
            ('ф', true) => "v",
            ('г', true) => "ɡ",
            ('г', false) | ('к', false) => "k",
            ('к', true) => "ɡ",
            ('д', true) => "d",
            ('д', false) | ('т', false) => "t",
            ('т', true) => "d",
            ('ж', true) => "ʒ",
            ('ж', false) | ('ш', false) => "ʃ",
            ('ш', true) => "ʒ",
            ('з', true) => "z",
            ('з', false) | ('с', false) => "s",
            ('с', true) => "z",
            ('й', _) => "j",
            ('л', _) => "ɭ",
            ('м', _) => "m",
            ('н', _) => "n",
            ('р', _) => "r",
            ('х', _) => "x",
            ('ц', _) => "ts",
            ('ч', _) => "tʃ",
            ('щ', _) => "ɕ",
            _ => "",
        }
    }

    /// Whether a consonant's softness is written with a following `ʲ`. `щ` and
    /// `й` are soft by their own symbol and take no mark; `ц ж ш` are never
    /// soft at all.
    fn marks_softness(ch: char) -> bool {
        !matches!(ch, 'щ' | 'й' | 'ц' | 'ж' | 'ш')
    }

    /// Put the phonemes of one word together.
    fn render(units: &[Unit], stress_at: Option<usize>) -> String {
        let reduced = stress_at.is_some();
        let total = units
            .iter()
            .filter(|u| matches!(u, Unit::Vowel { .. }))
            .count();
        let mut out = String::new();
        let mut vowel_index = 0usize;

        for (at, unit) in units.iter().enumerate() {
            match *unit {
                Unit::Cons { ch, soft, voiced } => {
                    // Soft voiced з has its own symbol in this inventory and
                    // takes no mark; soft с keeps the ʲ. That asymmetry is
                    // espeak-ng's, and it is what the models heard.
                    if soft && voiced && matches!(ch, 'з' | 'с') {
                        out.push('ʑ');
                    } else {
                        out.push_str(consonant(ch, voiced));
                        if soft && marks_softness(ch) {
                            out.push('ʲ');
                        }
                    }
                }
                Unit::Vowel { ch, iotated } => {
                    let stressed = stress_at == Some(vowel_index);
                    let hushed = matches!(
                        units.get(at.wrapping_sub(1)),
                        Some(Unit::Cons {
                            ch: 'ж' | 'ш' | 'ц',
                            ..
                        })
                    ) && at > 0;
                    let last = vowel_index + 1 == total
                        && units[at + 1..]
                            .iter()
                            .all(|u| matches!(u, Unit::Vowel { .. }));
                    let pretonic = stress_at.is_some_and(|s| vowel_index < s);

                    // Where the stress mark goes relative to a word's opening
                    // `j`: before it for я and ю, after it for е and ё. Not a
                    // rule anyone would derive — it is what espeak-ng prints,
                    // and the models were trained on what espeak-ng printed.
                    let before_j = iotated && at == 0 && matches!(ch, 'я' | 'ю');
                    if stressed && before_j {
                        out.push('ˈ');
                    }
                    if iotated {
                        out.push('j');
                    }
                    if stressed && !before_j {
                        out.push('ˈ');
                    }
                    out.push_str(vowel(
                        ch,
                        Shape {
                            stressed,
                            pretonic,
                            last,
                            hushed,
                            iotated,
                            reduced,
                        },
                    ));
                    vowel_index += 1;
                }
            }
        }
        out
    }

    /// Everything the realisation of a vowel depends on.
    #[derive(Debug, Clone, Copy)]
    struct Shape {
        stressed: bool,
        pretonic: bool,
        /// The last vowel of the word, where unstressed `а` is not reduced.
        last: bool,
        /// After `ж ш ц`, which are hard whatever is written after them.
        hushed: bool,
        iotated: bool,
        /// Whether the stress is known at all. When it is not, nothing is
        /// reduced.
        reduced: bool,
    }

    /// One vowel letter, as it is actually said.
    ///
    /// The reduction is espeak-ng's: unstressed `о` is always `ʌ`, unstressed
    /// `а` is `a` before the stress and at the end of a word and `ʌ` between
    /// them, and `е и я` fall to `i` before the stress and `ɪ` after it.
    fn vowel(ch: char, shape: Shape) -> &'static str {
        if !shape.reduced {
            // Stress unknown: full vowels, and the model reads them evenly.
            return match ch {
                'а' | 'я' => "a",
                'о' => "o",
                'у' | 'ю' => "u",
                'ы' => "y",
                'э' => "ɛ",
                'е' => "e",
                'ё' => "ɵ",
                'и' => {
                    if shape.hushed {
                        "y"
                    } else {
                        "i"
                    }
                }
                _ => "",
            };
        }
        match ch {
            'а' => {
                if shape.stressed {
                    "ɑ"
                } else if shape.pretonic || shape.last {
                    "a"
                } else {
                    "ʌ"
                }
            }
            'я' => {
                if shape.stressed {
                    if shape.iotated {
                        "a"
                    } else {
                        "ɑ"
                    }
                } else if shape.pretonic {
                    "a"
                } else {
                    "ʌ"
                }
            }
            'о' => {
                if shape.stressed {
                    "o"
                } else {
                    "ʌ"
                }
            }
            'у' | 'ю' => "u",
            'ы' => "y",
            'э' => "ɛ",
            'ё' => "ɵ",
            'е' => {
                if shape.hushed {
                    if shape.stressed {
                        "ɛ"
                    } else {
                        "y"
                    }
                } else if shape.stressed {
                    "e"
                } else if shape.iotated || shape.last {
                    // At the end of a word it falls further than it does in
                    // the middle of one, and an opening j pulls it down too.
                    "ɪ"
                } else {
                    "i"
                }
            }
            'и' => {
                if shape.hushed {
                    "y"
                } else if !shape.stressed && shape.last {
                    "ɪ"
                } else {
                    "i"
                }
            }
            _ => "",
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn say(word: &str) -> String {
            phonemise(word).0
        }

        /// The Pushkin the interface's own fixture sets, which is the first
        /// Russian a reader of this product ever sees.
        const ONEGIN: &str = "Мой дядя самых честных правил, \
             Когда не в шутку занемог, \
             Он уважать себя заставил И лучше выдумать не мог. \
             Так думал молодой повеса, летя в пыли на почтовых, всевышней \
             волею Зевеса наследник всех своих родных. Друзья Людмилы и \
             Руслана! С героем моего романа без предисловий, сей же час \
             позвольте познакомить вас.";

        /// Ordinary modern prose, written for this test rather than quoted, so
        /// that the measurement is not taken twice on the same century.
        const PROSE: &str = "Утром она открыла окно и долго стояла, глядя на \
             мокрую улицу. Дождь кончился ночью, и теперь по крышам домов \
             ползли низкие облака. В комнате пахло старыми книгами и остывшим \
             чаем. Она подумала, что сегодня надо будет зайти на почту, \
             отправить письмо сестре и купить хлеба, потому что вчера про \
             хлеб она забыла. Часы на стене показывали половину девятого. \
             Где-то за стеной сосед двигал мебель, и от этого казалось, что \
             дом медленно просыпается вокруг неё.";

        /// How many of the words in a passage the narrator can place the stress
        /// in, counting exactly what [`stress`] counts.
        fn coverage(text: &str) -> (usize, usize) {
            let mut total = 0usize;
            let mut placed = 0usize;
            let mut before: Option<String> = None;
            for raw in text.split(|c: char| !is_word_char(c)) {
                if raw.is_empty() {
                    continue;
                }
                let lower = raw.to_lowercase();
                if !lower.chars().any(is_cyrillic) {
                    continue;
                }
                let letters: String = lower.chars().filter(|c| is_cyrillic(*c)).collect();
                // `в`, `с`, `к` and their kind have no vowel to stress, so they
                // are not part of the question and are not counted in it.
                if !letters.chars().any(|c| VOWELS.contains(c)) {
                    before = Some(lower);
                    continue;
                }
                total += 1;
                if marked_vowel(&lower).is_some() || stress(&letters, before.as_deref()).is_some() {
                    placed += 1;
                }
                before = Some(lower);
            }
            (placed, total)
        }

        /// What share of a real page of Russian the dictionary actually
        /// answers for. This is the number the whole exercise was for, so it is
        /// measured rather than asserted about in the abstract, and printed
        /// with `--nocapture` so it can be read.
        #[test]
        fn most_of_a_page_of_russian_resolves_to_a_stress() {
            for (name, text) in [("Onegin", ONEGIN), ("prose", PROSE)] {
                let (placed, total) = coverage(text);
                let share = placed as f64 * 100.0 / total as f64;
                println!("{name}: {placed} of {total} words, {share:.1}%");
                assert!(total > 40, "{name} is too short to measure");
                // Measured at 95.8% for the Onegin fixture — the two words it
                // misses are `всевышней` and `Зевеса`, neither of which
                // Wiktionary holds — and 100% for the prose. The floor sits
                // below both, so this test reports a number rather than
                // defending one.
                assert!(share > 93.0, "{name} covered only {share:.1}%");
            }
        }

        /// Given the stress, the phonemes match espeak-ng's own Russian
        /// output, which is what the models were trained on. Every reference on
        /// the right was recorded from espeak-ng 1.51; every word on the left
        /// is written with its accent so that the test is about the segmental
        /// rules — palatalisation, voicing, iotation, reduction — and not about
        /// how much of Russian the word list happens to cover.
        #[test]
        fn given_the_stress_the_phonemes_are_the_ones_the_models_heard() {
            for (written, expected) in [
                ("сто\u{301}л", "stˈoɭ"),
                ("го\u{301}д", "ɡˈot"),
                ("зу\u{301}б", "zˈup"),
                ("но\u{301}ж", "nˈoʃ"),
                ("вхо\u{301}д", "fxˈot"),
                ("мо\u{301}зг", "mˈosk"),
                ("ле\u{301}с", "ɭʲˈes"),
                ("ми\u{301}р", "mʲˈir"),
                ("са\u{301}д", "sˈɑt"),
                ("дру\u{301}г", "drˈuk"),
                ("вода\u{301}", "vʌdˈɑ"),
                ("нога\u{301}", "nʌɡˈɑ"),
                ("окно\u{301}", "ʌknˈo"),
                ("ма\u{301}ма", "mˈɑma"),
                ("кни\u{301}га", "knʲˈiɡa"),
                ("доро\u{301}га", "dʌrˈoɡa"),
                ("коро\u{301}ва", "kʌrˈova"),
                ("голова\u{301}", "ɡʌɭʌvˈɑ"),
                ("хорошо\u{301}", "xʌrʌʃˈo"),
                ("молоко\u{301}", "mʌɭʌkˈo"),
                ("го\u{301}род", "ɡˈorʌt"),
                ("ко\u{301}мната", "kˈomnʌta"),
                ("маши\u{301}на", "maʃˈyna"),
                ("жена\u{301}", "ʒynˈɑ"),
                ("цена\u{301}", "tsynˈɑ"),
                ("ци\u{301}рк", "tsˈyrk"),
                ("щу\u{301}ка", "ɕˈuka"),
                ("ёлка", "jˈɵɭka"),
                ("мину\u{301}та", "mʲinˈuta"),
                ("кото\u{301}рый", "kʌtˈoryj"),
                ("сестра\u{301}", "sʲistrˈɑ"),
                ("весна\u{301}", "vʲisnˈɑ"),
                ("письмо\u{301}", "pʲisʲmˈo"),
                ("рабо\u{301}та", "rabˈota"),
                ("рабо\u{301}тать", "rabˈotʌtʲ"),
                ("се\u{301}сть", "sʲˈestʲ"),
                ("ве\u{301}сь", "vʲˈesʲ"),
                ("зима\u{301}", "ʑimˈɑ"),
                ("земля\u{301}", "ʑimɭʲˈɑ"),
                ("язы\u{301}к", "jazˈyk"),
                ("пятно\u{301}", "pʲatnˈo"),
                ("часы\u{301}", "tʃʲasˈy"),
                ("чужо\u{301}й", "tʃʲuʒˈoj"),
                ("ше\u{301}сть", "ʃˈɛstʲ"),
                ("оте\u{301}ц", "ʌtʲˈets"),
                ("ю\u{301}бка", "ˈjupka"),
                ("е\u{301}сли", "jˈesɭʲɪ"),
                ("э\u{301}тот", "ˈɛtʌt"),
                ("мы\u{301}ло", "mˈyɭʌ"),
                ("что\u{301}", "ʃtˈo"),
                ("сего\u{301}дня", "sʲivˈodnʲʌ"),
            ] {
                assert_eq!(say(written), expected, "{written}");
            }
        }

        /// The same, for words the dictionary knows the stress of without being
        /// told: the accent is not printed and the answer is still right.
        #[test]
        fn the_dictionary_supplies_the_stress_for_the_words_it_holds() {
            for (written, expected) in [
                ("книга", "knʲˈiɡa"),
                ("город", "ɡˈorʌt"),
                ("комната", "kˈomnʌta"),
                ("машина", "maʃˈyna"),
                ("минута", "mʲinˈuta"),
                ("который", "kʌtˈoryj"),
                ("сестра", "sʲistrˈɑ"),
                ("письмо", "pʲisʲmˈo"),
                ("работа", "rabˈota"),
                ("работать", "rabˈotʌtʲ"),
                ("дорога", "dʌrˈoɡa"),
                ("голова", "ɡʌɭʌvˈɑ"),
                ("хорошо", "xʌrʌʃˈo"),
                ("земля", "ʑimɭʲˈɑ"),
                ("сегодня", "sʲivˈodnʲʌ"),
            ] {
                assert_eq!(say(written), expected, "{written}");
            }
            // And single-syllable words need neither dictionary nor accent.
            assert_eq!(say("что"), "ʃtˈo");
            assert_eq!(say("стол"), "stˈoɭ");
        }

        /// A homograph is settled by the word in front of it where that word
        /// settles anything, and takes the commoner reading where it does not.
        /// The stress mark is where the difference is audible.
        #[test]
        fn a_homograph_is_read_by_the_company_it_keeps() {
            // пропасть: a verb on its own, a noun after a preposition, and the
            // stress mark moves with the meaning.
            assert_eq!(say("пропасть"), "prʌpˈɑstʲ", "пропа́сть, to vanish");
            assert_eq!(say("в пропасть"), "f prˈopʌstʲ", "про́пасть, the abyss");

            // вести: the news after a preposition, the verb after a pronoun.
            assert_eq!(say("без вести"), "bʲˈes vʲˈestʲɪ", "ве́сти, news");
            assert_eq!(say("он вести"), "ˈon vʲistʲˈi", "вести́, to lead");

            // село and потом, the same way round.
            assert_eq!(say("в село"), "f sʲiɭˈo", "село́, the village");
            assert_eq!(say("потом"), "pʌtˈom", "пото́м, afterwards");
            assert_eq!(say("с потом"), "s pˈotʌm", "по́том, with sweat");

            // A comma between them is a clause boundary, so the preposition
            // governs nothing across it and the commoner reading stands.
            assert_eq!(say("без, пропасть"), "bʲˈes, prʌpˈɑstʲ");

            // Two nouns, which nothing in the sentence can tell apart: за́мок,
            // the castle, because that is the reading written down as commoner
            // in tools/stress.py. The same either way, which is the point.
            assert_eq!(say("замок"), "zˈɑmʌk");
            assert_eq!(say("в замок"), "f zˈɑmʌk");
            assert_eq!(say("мука"), "mˈuka", "му́ка, the torment");
        }

        #[test]
        fn a_word_with_no_known_stress_is_read_evenly_rather_than_wrongly() {
            // Not in the dictionary, more than one vowel, no ё: nothing claims to
            // know where the stress is, so nothing is reduced and no mark is
            // printed.
            let said = say("Мнемозина");
            assert!(!said.contains('ˈ'), "{said}");
            assert!(!said.contains('ʌ'), "no reduction without stress: {said}");
            assert_eq!(said, "mnʲemoʑina");

            // And the moment the book prints the accent, it is used: espeak-ng
            // says mnʲimˈoʑina for this word, and with the stress known the
            // vowels agree with it.
            assert_eq!(say("Мнемо́зина"), "mnʲimˈoʑina");
        }

        #[test]
        fn the_printed_accent_and_the_letter_yo_both_settle_the_stress() {
            assert_eq!(marked_vowel("молоко́"), Some(2));
            assert_eq!(marked_vowel("мо́локо"), Some(0));
            assert_eq!(marked_vowel("молоко"), None);
            assert_eq!(stress("ёлка", None), Some(0), "ё is always stressed");
            assert_eq!(stress("стол", None), Some(0), "one vowel, no choice");
            assert_eq!(stress("книга", None), Some(0), "from the dictionary");
            assert_eq!(stress("молоко", None), Some(2), "and so is this");
            assert_eq!(stress("гдж", None), None, "no vowels at all");
            assert_eq!(
                stress("мнемозина", None),
                None,
                "a word nobody has written down"
            );

            // A printed accent overrules the dictionary, because a book that
            // sets the stress has already answered the question.
            assert_eq!(say("мо́локо"), "mˈoɭʌkʌ");
            assert_eq!(say("молоко"), "mʌɭʌkˈo");
        }

        #[test]
        fn voicing_runs_backwards_and_falls_off_the_end_of_the_word() {
            assert_eq!(say("сдать"), "zdˈɑtʲ", "с before д is voiced");
            assert_eq!(say("отби́ть"), "ʌdbʲˈitʲ", "т before б is voiced");
            assert_eq!(say("свой"), "svˈoj", "в voices nothing in front of it");
            assert_eq!(say("вслух"), "fsɭˈux", "but is devoiced by what follows");
            assert_eq!(
                say("вход"),
                "fxˈot",
                "including by х, which has no voiced pair"
            );
            assert!(
                say("поезд").ends_with("st"),
                "a final cluster devoices whole"
            );
        }

        #[test]
        fn softness_follows_the_vowel_after_it_and_the_soft_sign() {
            assert_eq!(say("мать"), "mˈɑtʲ");
            assert_eq!(say("мат"), "mˈɑt");
            assert_eq!(say("жить"), "ʒˈytʲ", "ж is hard whatever follows");
            assert_eq!(say("цирк"), "tsˈyrk", "and so is ц");
            assert_eq!(say("чай"), "tʃʲˈɑj", "ч is soft whatever follows");
        }

        #[test]
        fn a_word_with_nothing_cyrillic_in_it_is_reported_rather_than_dropped() {
            let (said, dropped) = phonemise("Он читал Wordsworth вслух.");
            assert!(dropped, "the English word has no pronunciation here");
            assert!(!said.contains('w'), "{said}");

            let (clean, none) = phonemise("Он читал вслух.");
            assert!(!none);
            assert!(clean.ends_with('.'), "{clean}");
        }

        #[test]
        fn punctuation_survives_because_it_is_what_the_pauses_are_made_of() {
            let said = phonemise("Да, — сказал он… «Нет!»").0;
            assert!(said.contains(','), "{said}");
            assert!(said.contains("..."), "{said}");
            assert!(said.contains('!'), "{said}");
            assert!(said.contains('"'), "{said}");
            assert!(!said.contains("  "), "no double spaces: {said}");
        }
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

    /// A `.onnx.json` of the shape every Piper voice publishes, cut down to the
    /// symbols the tests need.
    const METADATA: &str = r#"{
        "audio": { "sample_rate": 22050, "quality": "medium" },
        "espeak": { "voice": "ru" },
        "inference": { "noise_scale": 0.667, "length_scale": 1, "noise_w": 0.8 },
        "phoneme_type": "espeak",
        "phoneme_map": {},
        "phoneme_id_map": {
            "_": [0], "^": [1], "$": [2], " ": [3], ".": [10],
            "a": [14], "b": [15], "d": [17], "i": [21], "k": [23],
            "o": [27], "t": [32], "ˈ": [120]
        },
        "num_symbols": 256,
        "num_speakers": 1,
        "language": { "code": "ru_RU", "family": "ru" }
    }"#;

    #[test]
    fn the_registry_is_coherent() {
        assert!(!REGISTRY.is_empty());
        for model in REGISTRY {
            assert!(!model.id.is_empty());
            assert!(!model.name.is_empty());
            assert!(!model.languages.is_empty(), "{}", model.id);
            assert_eq!(model.sha256.len(), 64, "{}", model.id);
            assert_eq!(model.config_sha256.len(), 64, "{}", model.id);
            assert!(
                model
                    .sha256
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase()),
                "{} has a digest that is not lowercase hex",
                model.id
            );
            assert!(model.bytes > 1_000_000, "{}", model.id);
            assert!(model.bytes < MAX_MODEL_BYTES, "{}", model.id);
            assert!(model.path.ends_with(".onnx"), "{}", model.id);
            assert!(model.url().starts_with("https://"), "{}", model.id);
            assert!(model.config_url().ends_with(".onnx.json"), "{}", model.id);
            assert!(
                model.path.contains(model.id),
                "the file is named after the voice: {}",
                model.id
            );
        }

        let mut ids: Vec<&str> = REGISTRY.iter().map(|m| m.id).collect();
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count, "two models share an id");

        assert!(REGISTRY.iter().any(|m| m.speaks_without_espeak()));
        assert!(REGISTRY.iter().any(|m| !m.speaks_without_espeak()));
    }

    #[test]
    fn a_voice_id_names_exactly_one_model() {
        let found = model_for("neural:ru_RU-irina-medium").expect("Irina is in the registry");
        assert_eq!(found.name, "Irina");
        assert_eq!(found.voice_id(), "neural:ru_RU-irina-medium");
        assert!(
            model_for("ru_RU-irina-medium").is_none(),
            "the prefix is part of it"
        );
        assert!(model_for("neural:nobody").is_none());
        assert!(model_for("cloud:openai:alloy").is_none());
        assert!(model_for("").is_none());
    }

    #[test]
    fn a_corrupt_download_is_refused_by_the_digest() {
        // The digest of a file we have here, computed the way install() does.
        let good = b"a model, for the sake of argument";
        let mut hasher = Sha256::new();
        hasher.update(good);
        let digest = hasher.finalize();
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();

        assert!(digest_matches(good, &hex));
        assert!(digest_matches(good, &format!("  {hex}  ")), "trimmed");
        assert!(
            !digest_matches(b"a model, for the sake of argumenu", &hex),
            "one byte different is a different file"
        );
        assert!(!digest_matches(&good[..good.len() - 1], &hex), "truncated");
        assert!(!digest_matches(b"", &hex));
        assert!(!digest_matches(good, ""), "no digest is not a match");
        assert!(!digest_matches(good, &hex[..63]), "short digest");
        assert!(!digest_matches(good, &format!("{hex}00")), "long digest");
        assert!(
            !digest_matches(good, &hex.replace('a', "z")),
            "a digest that is not hex matches nothing"
        );
        assert!(
            digest_matches(good, &hex.to_uppercase()),
            "the same digest written in capitals is the same digest"
        );

        // The registry's own digests are checked the same way, against a file
        // that is obviously not the model: nothing here reaches the network.
        for model in REGISTRY {
            assert!(
                !digest_matches(b"not a model", model.sha256),
                "{}",
                model.id
            );
            assert!(!digest_matches(b"", model.config_sha256), "{}", model.id);
        }
    }

    #[test]
    fn metadata_parses_into_the_scales_the_model_names() {
        let config = Config::parse(METADATA).expect("a Piper config");
        assert_eq!(config.audio.sample_rate, 22_050);
        assert!((config.inference.noise_scale - 0.667).abs() < 1e-6);
        assert!((config.inference.length_scale - 1.0).abs() < 1e-6);
        assert!((config.inference.noise_w - 0.8).abs() < 1e-6);
        assert_eq!(config.phoneme_type, PhonemeType::Espeak);
        assert_eq!(config.espeak.voice, "ru");
        assert_eq!(config.num_speakers, 1);

        // A config with no phoneme_type is espeak, which is what the older
        // voices publish.
        let older =
            Config::parse(r#"{"audio":{"sample_rate":16000},"phoneme_id_map":{"_":[0],"a":[1]}}"#)
                .expect("an older config");
        assert_eq!(older.phoneme_type, PhonemeType::Espeak);
        assert_eq!(older.audio.sample_rate, 16_000);
        assert!(
            (older.inference.length_scale - 1.0).abs() < 1e-6,
            "defaults stand in"
        );
    }

    #[test]
    fn metadata_we_cannot_use_is_refused_rather_than_guessed_at() {
        for broken in [
            "",
            "not json at all",
            r#"{"audio":{"sample_rate":22050}}"#,
            r#"{"audio":{"sample_rate":0},"phoneme_id_map":{"a":[1]}}"#,
            r#"{"phoneme_id_map":{}}"#,
        ] {
            let refusal = Config::parse(broken).expect_err("nothing usable in it");
            assert!(matches!(refusal, SpeechError::Broken { .. }), "{broken}");
        }
    }

    #[test]
    fn phonemes_become_ids_in_pipers_own_arrangement() {
        let config = Config::parse(METADATA).expect("a config");
        // ^ _ then each symbol followed by _ then $.
        assert_eq!(config.ids("dad"), vec![1, 0, 17, 0, 14, 0, 17, 0, 2]);
        assert_eq!(
            config.ids(""),
            vec![1, 0, 2],
            "nothing to say is still framed"
        );
        assert_eq!(
            config.ids("dʒd"),
            vec![1, 0, 17, 0, 17, 0, 2],
            "a symbol the model does not know is dropped, never guessed"
        );
        assert_eq!(config.ids("ˈot"), vec![1, 0, 120, 0, 27, 0, 32, 0, 2]);
    }

    #[test]
    fn an_engine_offers_only_what_it_can_actually_pronounce() {
        let dir = std::env::temp_dir().join("rubric-voices-that-are-not-there");
        let engine = Neural::new(&dir);
        let offered = engine.voices();

        assert!(!offered.is_empty(), "Russian is always on offer");
        assert!(offered.iter().all(|v| v.kind == VoiceKind::Neural));
        assert!(offered.iter().all(|v| v.id.starts_with(NEURAL_PREFIX)));
        assert!(offered.iter().all(|v| v.download.is_some()));
        for voice in &offered {
            let fetch = voice.download.expect("a neural voice is a download");
            assert!(
                !fetch.installed,
                "nothing is installed in a folder that is not there"
            );
            assert!(voice.note.ends_with("MB to download"), "{}", voice.note);
        }

        if engine.has_espeak() {
            assert!(
                offered.iter().any(|v| v.speaks("en")),
                "with espeak-ng here, English is honest"
            );
        } else {
            assert!(
                offered.iter().all(|v| v.speaks("ru")),
                "without it, only Russian is offered"
            );
        }
    }

    #[test]
    fn a_voice_that_is_not_installed_says_so_rather_than_failing_obscurely() {
        let dir = std::env::temp_dir().join("rubric-voices-that-are-not-there");
        let engine = Neural::new(&dir);

        let refusal = engine
            .speak(
                &utterance("Он сказал: да.", "ru"),
                "neural:ru_RU-irina-medium",
            )
            .expect_err("nothing is installed");
        let sentence = refusal.to_string();
        assert!(sentence.contains("Irina"), "{sentence}");
        assert!(sentence.contains("downloaded"), "{sentence}");

        let unknown = engine
            .speak(&utterance("hello", "en"), "neural:nobody")
            .expect_err("no such voice");
        assert!(matches!(unknown, SpeechError::NoSuchVoice(_)));

        let wrong = engine
            .speak(
                &utterance("Hello there.", "en"),
                "neural:ru_RU-irina-medium",
            )
            .expect_err("a Russian voice does not read English");
        assert!(
            matches!(wrong, SpeechError::WrongLanguage { .. }),
            "{wrong}"
        );
        assert!(wrong.to_string().contains("cannot read"), "{wrong}");
    }

    #[test]
    fn the_reading_pace_stretches_the_models_own_length_scale() {
        let dir = std::env::temp_dir().join("rubric-voices-that-are-not-there");
        assert!((Neural::new(&dir).pace - 1.0).abs() < 1e-6);
        // The default setting is 190 wpm, which is the model's own speed.
        assert!((Neural::new(&dir).paced(190).pace - 1.0).abs() < 1e-6);
        assert!(Neural::new(&dir).paced(320).pace < 1.0, "faster is shorter");
        assert!(Neural::new(&dir).paced(120).pace > 1.0, "slower is longer");
        assert!(
            Neural::new(&dir).paced(0).pace.is_finite(),
            "no division by nothing"
        );
    }

    #[test]
    fn installing_a_voice_nobody_has_heard_of_is_refused_without_a_request() {
        let dir = std::env::temp_dir().join("rubric-voices-that-are-not-there");
        let engine = Neural::new(&dir);
        let refusal = engine.install("neural:nobody").expect_err("no such model");
        assert!(matches!(refusal, SpeechError::NoSuchVoice(_)));
        assert!(!dir.exists(), "and nothing was created on the way");
    }

    /// The one check that cannot be done without the network and a real model,
    /// and therefore the one check that is never part of a test run.
    ///
    /// It fetches a sixty-megabyte voice, verifies it against the digest in the
    /// registry above, opens it in ONNX Runtime and reads a sentence of
    /// Russian. Run it by hand when the registry or the inference changes:
    ///
    /// ```text
    /// cargo test -p rubric-core -- --ignored --nocapture installs_a_voice
    /// ```
    ///
    /// `RUBRIC_VOICES` names the folder to keep the model in, so a second run
    /// does not download it again.
    #[test]
    #[ignore = "downloads a voice and runs it; not part of a test run"]
    fn installs_a_voice_and_reads_a_sentence_with_it() {
        let dir = std::env::var_os("RUBRIC_VOICES")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("rubric-voices"));
        let engine = Neural::new(&dir);
        let id = "neural:ru_RU-irina-medium";
        let model = model_for(id).expect("Irina is in the registry");

        if !model.installed(&dir) {
            engine.install(id).expect("the voice installs and verifies");
        }
        assert!(model.installed(&dir));

        let said = engine
            .speak(&utterance("Здра́вствуйте. Меня́ зову́т Ири́на.", "ru"), id)
            .expect("a sentence is read");
        assert_eq!(said.rate, 22_050);
        assert!(said.seconds() > 1.0, "{} seconds", said.seconds());
        assert!(
            said.samples.iter().any(|sample| sample.abs() > 1_000),
            "the audio is not silence"
        );
        println!("{:.2} seconds of Irina", said.seconds());
    }

    /// The English half of the same claim, and the reason it is a separate
    /// test: it only means anything on a machine that has espeak-ng, and most
    /// do not.
    #[test]
    #[ignore = "downloads a voice and runs it; not part of a test run"]
    fn with_espeak_here_an_english_voice_reads_english() {
        let dir = std::env::var_os("RUBRIC_VOICES")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("rubric-voices"));
        let engine = Neural::new(&dir);
        if !engine.has_espeak() {
            println!("no espeak-ng here, so no English voice is offered either");
            assert!(engine.voices().iter().all(|voice| voice.speaks("ru")));
            return;
        }

        let id = "neural:en_GB-alan-medium";
        let model = model_for(id).expect("Alan is in the registry");
        if !model.installed(&dir) {
            engine.install(id).expect("the voice installs and verifies");
        }
        let said = engine
            .speak(
                &utterance("It was a bright cold day in April.", "en-GB"),
                id,
            )
            .expect("a sentence is read");
        assert_eq!(said.rate, 22_050);
        assert!(said.seconds() > 1.0, "{} seconds", said.seconds());
        println!("{:.2} seconds of Alan", said.seconds());
    }

    /// espeak-ng is a program, not a dependency: where it is absent this does
    /// nothing, which is exactly what the engine does.
    #[test]
    fn espeak_is_driven_when_the_machine_happens_to_have_it() {
        let Some(binary) = espeak::binary() else {
            return;
        };
        let said = espeak::phonemise(&binary, "ru", "Здравствуйте, мир.").expect("phonemes");
        assert!(!said.is_empty(), "espeak-ng said nothing");
        assert!(said.contains('ˈ'), "and it marks the stress: {said}");
        assert!(!said.contains('\n'), "one line, whatever it did: {said}");

        let english = espeak::phonemise(&binary, "en-us", "Hello.").expect("phonemes");
        assert_ne!(english, said, "a different language is different sounds");
    }
}
