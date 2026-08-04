//! Voices that run on this machine, from two collections.
//!
//! **Piper** is a VITS model per voice: one `.onnx` file of about sixty
//! megabytes plus the `.onnx.json` that says how to drive it. It covers both
//! languages and is the only one that speaks Russian.
//!
//! **Kokoro** is one 92 MB network shared by every voice it offers, steered by
//! a half-megabyte style vector per voice — so the first voice is a download
//! and the ninth is an afterthought. It is markedly less flat than Piper over
//! a chapter, and it speaks no Russian at all.
//!
//! Every model in the Piper collection declares `phoneme_type: espeak` — none
//! accepts graphemes — so phonemes come from one of two places:
//!
//! * If the `espeak-ng` **program** is installed, it is run, and every language
//!   its models cover is pronounced as they were trained. Nothing is linked; if
//!   it is absent nothing breaks.
//! * Otherwise Russian only, from [`ru`]: a grapheme-to-phoneme written against
//!   espeak-ng's own Russian output. Palatalisation, voicing assimilation, final
//!   devoicing and the iotated vowels all follow from the spelling. Stress does
//!   not — it is lexical — and vowel reduction depends on it, so it comes from
//!   an acute accent in the book, the letter `ё`, a single-vowel word, or
//!   [`stress`]. When none answers, the word keeps unreduced vowels and no
//!   stress mark: audibly even, but not the wrong word.
//!
//! Any other language without espeak-ng is not offered at all —
//! [`Neural::voices`] does not list it.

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

/// Pinned to a tag, not a branch: the digests below were taken from this
/// revision and hold only for it.
const RELEASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/";

/// A little above the largest model in the registry; a model that grew is one
/// that changed, and the digest would refuse it anyway.
const MAX_MODEL_BYTES: u64 = 256 * 1024 * 1024;

/// The most metadata we will read. The `.onnx.json` files are five kilobytes.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// Which collection a model comes from. The two are shaped differently enough
/// that almost every step below asks: Piper ships one self-contained `.onnx`
/// per voice with its metadata beside it, while every Kokoro voice is the same
/// 92 MB network driven by a half-megabyte style vector of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Piper,
    Kokoro,
}

/// One installable model, with what it takes to fetch it and know it arrived
/// intact.
///
/// The two file slots below are named for Piper, which had them first. Kokoro
/// uses the same two and means something else by each: the big one is the
/// network every Kokoro voice shares, the small one is this voice's style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub family: Family,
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
    /// The metadata decides the sample rate, the scales and every phoneme id,
    /// so it is checked as carefully as the weights.
    pub config_sha256: &'static str,
}

impl Model {
    /// The big file: a Piper voice's own weights, or the one network every
    /// Kokoro voice runs on.
    pub fn url(&self) -> String {
        match self.family {
            Family::Piper => format!("{RELEASE}{}", self.path),
            Family::Kokoro => format!("{KOKORO_RELEASE}{KOKORO_MODEL}"),
        }
    }

    /// The small file: Piper's metadata, or this Kokoro voice's style vector.
    pub fn config_url(&self) -> String {
        match self.family {
            Family::Piper => format!("{RELEASE}{}.json", self.path),
            Family::Kokoro => format!("{KOKORO_RELEASE}{}", self.path),
        }
    }

    /// The voice id the reader's settings hold.
    pub fn voice_id(&self) -> String {
        format!("{NEURAL_PREFIX}{}", self.id)
    }

    /// Whether this model can be driven with nothing but this crate; see the
    /// module documentation for why that is `ru` alone. Kokoro speaks no
    /// Russian and is phonemised by espeak-ng or not at all.
    pub fn speaks_without_espeak(&self) -> bool {
        self.family == Family::Piper
            && self
                .languages
                .first()
                .is_some_and(|tag| primary(tag) == "ru")
    }

    /// Every Kokoro voice names the same file on purpose: the network is
    /// downloaded once and the second voice costs half a megabyte.
    fn file(&self, dir: &Path) -> PathBuf {
        match self.family {
            Family::Piper => dir.join(format!("{}.onnx", self.id)),
            Family::Kokoro => dir.join(KOKORO_FILE),
        }
    }

    fn config_file(&self, dir: &Path) -> PathBuf {
        match self.family {
            Family::Piper => dir.join(format!("{}.onnx.json", self.id)),
            // The id already begins with `kokoro-`; naming it again would
            // stutter.
            Family::Kokoro => dir.join(format!("{}.style", self.id)),
        }
    }

    fn installed(&self, dir: &Path) -> bool {
        self.file(dir).is_file() && self.config_file(dir).is_file()
    }

    /// What this voice still has to fetch. A Kokoro voice arriving after the
    /// first is the style vector alone.
    fn download_bytes(&self, dir: &Path) -> u64 {
        match self.family {
            Family::Piper => self.bytes,
            Family::Kokoro if self.file(dir).is_file() => KOKORO_STYLE_BYTES,
            Family::Kokoro => self.bytes + KOKORO_STYLE_BYTES,
        }
    }
}

/// Kokoro is one network shared by every voice it offers, published as ONNX
/// under Apache-2.0. The eight-bit build is the one taken: the mixed-precision
/// `q8f16` file is 6 MB smaller and segfaults this ONNX Runtime on load, and
/// `fp32` is three and a half times the download for no audible gain.
const KOKORO_RELEASE: &str =
    "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main/";
const KOKORO_MODEL: &str = "onnx/model_quantized.onnx";

/// What the shared network is called once it is here.
const KOKORO_FILE: &str = "kokoro.onnx";

/// Kokoro speaks at 24 kHz; Piper's models say so in their metadata, and this
/// one has none to say it in.
const KOKORO_RATE: u32 = 24_000;

/// A style is 510 rows of 256 floats: one row per possible token count, so a
/// short line and a long one are spoken with the phrasing each deserves.
const KOKORO_STYLE_ROWS: usize = 510;
const KOKORO_STYLE_WIDTH: usize = 256;
const KOKORO_STYLE_BYTES: u64 = (KOKORO_STYLE_ROWS * KOKORO_STYLE_WIDTH * 4) as u64;

/// The network takes at most this many tokens at once; anything longer is
/// spoken in pieces and joined.
const KOKORO_MAX_TOKENS: usize = KOKORO_STYLE_ROWS;

/// Kokoro's own symbol table, taken from the model's `config.json`. Sparse:
/// the ids are the training vocabulary's, not this list's order.
const KOKORO_VOCAB: &[(char, i64)] = &[
    (';', 1),
    (':', 2),
    (',', 3),
    ('.', 4),
    ('!', 5),
    ('?', 6),
    ('—', 9),
    ('…', 10),
    ('"', 11),
    ('(', 12),
    (')', 13),
    ('“', 14),
    ('”', 15),
    (' ', 16),
    ('̃', 17),
    ('ʣ', 18),
    ('ʥ', 19),
    ('ʦ', 20),
    ('ʨ', 21),
    ('ᵝ', 22),
    ('ꭧ', 23),
    ('A', 24),
    ('I', 25),
    ('O', 31),
    ('Q', 33),
    ('S', 35),
    ('T', 36),
    ('W', 39),
    ('Y', 41),
    ('ᵊ', 42),
    ('a', 43),
    ('b', 44),
    ('c', 45),
    ('d', 46),
    ('e', 47),
    ('f', 48),
    ('h', 50),
    ('i', 51),
    ('j', 52),
    ('k', 53),
    ('l', 54),
    ('m', 55),
    ('n', 56),
    ('o', 57),
    ('p', 58),
    ('q', 59),
    ('r', 60),
    ('s', 61),
    ('t', 62),
    ('u', 63),
    ('v', 64),
    ('w', 65),
    ('x', 66),
    ('y', 67),
    ('z', 68),
    ('ɑ', 69),
    ('ɐ', 70),
    ('ɒ', 71),
    ('æ', 72),
    ('β', 75),
    ('ɔ', 76),
    ('ɕ', 77),
    ('ç', 78),
    ('ɖ', 80),
    ('ð', 81),
    ('ʤ', 82),
    ('ə', 83),
    ('ɚ', 85),
    ('ɛ', 86),
    ('ɜ', 87),
    ('ɟ', 90),
    ('ɡ', 92),
    ('ɥ', 99),
    ('ɨ', 101),
    ('ɪ', 102),
    ('ʝ', 103),
    ('ɯ', 110),
    ('ɰ', 111),
    ('ŋ', 112),
    ('ɳ', 113),
    ('ɲ', 114),
    ('ɴ', 115),
    ('ø', 116),
    ('ɸ', 118),
    ('θ', 119),
    ('œ', 120),
    ('ɹ', 123),
    ('ɾ', 125),
    ('ɻ', 126),
    ('ʁ', 128),
    ('ɽ', 129),
    ('ʂ', 130),
    ('ʃ', 131),
    ('ʈ', 132),
    ('ʧ', 133),
    ('ʊ', 135),
    ('ʋ', 136),
    ('ʌ', 138),
    ('ɣ', 139),
    ('ɤ', 140),
    ('χ', 142),
    ('ʎ', 143),
    ('ʒ', 147),
    ('ʔ', 148),
    ('ˈ', 156),
    ('ˌ', 157),
    ('ː', 158),
    ('ʰ', 162),
    ('ʲ', 164),
    ('↓', 169),
    ('→', 171),
    ('↗', 172),
    ('↘', 173),
    ('ᵻ', 177),
];

/// Every model Rubric offers. Sizes and digests are the published files' own,
/// at [`RELEASE`].
pub const REGISTRY: &[Model] = &[
    Model {
        family: Family::Piper,
        id: "ru_RU-irina-medium",
        name: "Irina",
        languages: &["ru-RU"],
        path: "ru/ru_RU/irina/medium/ru_RU-irina-medium.onnx",
        bytes: 63_201_294,
        sha256: "8ff38212d23da300bbe3705c645e6e5b9475f0bfde01558eb17813e22acaaaaa",
        config_sha256: "c2ec28bb38e2b59e93b959b3e40348c1afebbd272f30fed5d41205d08e98a9d7",
    },
    Model {
        family: Family::Piper,
        id: "ru_RU-ruslan-medium",
        name: "Ruslan",
        languages: &["ru-RU"],
        path: "ru/ru_RU/ruslan/medium/ru_RU-ruslan-medium.onnx",
        bytes: 63_201_294,
        sha256: "72a5f88e0b20928064eb45d88e1daa21f8af62d18613580d32cbb4aed48dcf7f",
        config_sha256: "706a4fb17bc304abd07809b552deae615e64dcbffbfbd09854ba37ca59e88117",
    },
    Model {
        family: Family::Piper,
        id: "ru_RU-denis-medium",
        name: "Denis",
        languages: &["ru-RU"],
        path: "ru/ru_RU/denis/medium/ru_RU-denis-medium.onnx",
        bytes: 63_201_294,
        sha256: "15fab56e11a097858ee115545d0f697fc2a316c41a291a5362349fb870411b0a",
        config_sha256: "831c860dac0b5073eaa81610a0a638ec23d90a6cf8e5f871b4485c2cec3767c8",
    },
    Model {
        family: Family::Piper,
        id: "ru_RU-dmitri-medium",
        name: "Dmitri",
        languages: &["ru-RU"],
        path: "ru/ru_RU/dmitri/medium/ru_RU-dmitri-medium.onnx",
        bytes: 63_201_294,
        sha256: "f073356ebc4bd0f80c5af58df2953a5988bd5bdab1eb38635ce960b071fbefcb",
        config_sha256: "667ef3117bc642c2892dff7690d8bdc8ca4228aeaa783b2dc1416df632855e0d",
    },
    Model {
        family: Family::Piper,
        id: "en_US-lessac-medium",
        name: "Lessac",
        languages: &["en-US"],
        path: "en/en_US/lessac/medium/en_US-lessac-medium.onnx",
        bytes: 63_201_294,
        sha256: "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f",
        config_sha256: "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0",
    },
    Model {
        family: Family::Piper,
        id: "en_US-amy-medium",
        name: "Amy",
        languages: &["en-US"],
        path: "en/en_US/amy/medium/en_US-amy-medium.onnx",
        bytes: 63_201_294,
        sha256: "b3a6e47b57b8c7fbe6a0ce2518161a50f59a9cdd8a50835c02cb02bdd6206c18",
        config_sha256: "95a23eb4d42909d38df73bb9ac7f45f597dbfcde2d1bf9526fdeaf5466977d77",
    },
    Model {
        family: Family::Piper,
        id: "en_US-ryan-high",
        name: "Ryan",
        languages: &["en-US"],
        path: "en/en_US/ryan/high/en_US-ryan-high.onnx",
        bytes: 120_786_792,
        sha256: "b3990d7606e183ec8dbfba70a4607074f162de1a0c412e0180d1ff60bb154eca",
        config_sha256: "c6d3b98f08315cb4bebf0d49d50fc4ff491b503c64b940cd3d5ca28543b48011",
    },
    Model {
        family: Family::Piper,
        id: "en_GB-alan-medium",
        name: "Alan",
        languages: &["en-GB"],
        path: "en/en_GB/alan/medium/en_GB-alan-medium.onnx",
        bytes: 63_201_294,
        sha256: "0a309668932205e762801f1efc2736cd4b0120329622adf62be09e56339d3330",
        config_sha256: "c0f0d124e5895c00e7c03b35dcc8287f319a6998a365b182deb5c8e752ee8c1e",
    },
    Model {
        family: Family::Piper,
        id: "en_GB-jenny_dioco-medium",
        name: "Jenny",
        languages: &["en-GB"],
        path: "en/en_GB/jenny_dioco/medium/en_GB-jenny_dioco-medium.onnx",
        bytes: 63_201_294,
        sha256: "469c630d209e139dd392a66bf4abde4ab86390a0269c1e47b4e5d7ce81526b01",
        config_sha256: "a9a7a93a317c9a3cb6563e37eb057df9ef09c06188a8a4341b0fcb58cba54dd4",
    },
    Model {
        family: Family::Piper,
        id: "en_GB-cori-high",
        name: "Cori",
        languages: &["en-GB"],
        path: "en/en_GB/cori/high/en_GB-cori-high.onnx",
        bytes: 114_219_352,
        sha256: "470b4dd634c98f8a4850d7626ffc3dfc90774628eeef6605a6dd8f88f30a5903",
        config_sha256: "9e7fb5b5671612c22f3c81cbe46c1ae87b031a4632bcb509e499dad6f1e2adec",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-af_heart",
        name: "Heart",
        languages: &["en-US"],
        path: "voices/af_heart.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-af_bella",
        name: "Bella",
        languages: &["en-US"],
        path: "voices/af_bella.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-af_nicole",
        name: "Nicole",
        languages: &["en-US"],
        path: "voices/af_nicole.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "cd2191ab31b914ed7b318416b0e4440fdf392ddad9106a060819aa600a64f59a",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-am_michael",
        name: "Michael",
        languages: &["en-US"],
        path: "voices/am_michael.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-am_fenrir",
        name: "Fenrir",
        languages: &["en-US"],
        path: "voices/am_fenrir.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "c27989f741f7ee34d273a39d8a595cc0837d35f5ced9a29b7cc162614616df43",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-bf_emma",
        name: "Emma",
        languages: &["en-GB"],
        path: "voices/bf_emma.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "669fe0647f9dd04fcab92f1439a40eeb4c8b4ab1f82e4996fe3d918ce4a63b73",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-bf_isabella",
        name: "Isabella",
        languages: &["en-GB"],
        path: "voices/bf_isabella.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "3754352c4aaa46d17f27654ab7518d65b62ad6163a0f55a5f4330c2da2c4e94f",
    },
    Model {
        family: Family::Kokoro,
        id: "kokoro-bm_george",
        name: "George",
        languages: &["en-GB"],
        path: "voices/bm_george.bin",
        bytes: 92_361_116,
        sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        config_sha256: "c4b235a4c1f2cd3b939fed08b899ce9385638b763f7b73a59616c4fc9bd6c9bc",
    },
];

/// The model a voice id names, if any.
pub fn model_for(voice_id: &str) -> Option<&'static Model> {
    let id = voice_id.strip_prefix(NEURAL_PREFIX)?;
    REGISTRY.iter().find(|model| model.id == id)
}

/// The `.onnx.json` beside a model, which is the only place the sample rate,
/// the scales and the phoneme ids are written down.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub audio: Audio,
    #[serde(default)]
    pub inference: Inference,
    /// `espeak` for every model published so far; `text` would mean lowercased
    /// codepoints and no phonemiser. The branch exists because the format
    /// allows it.
    #[serde(default)]
    pub phoneme_type: PhonemeType,
    #[serde(default)]
    pub espeak: Espeak,
    /// Symbol to model input id. Piper writes a list per symbol; every model
    /// in the collection uses lists of one.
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
    /// Nothing here may panic: this is a file off the network.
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

/// Phonemes to Kokoro's input ids: a straight lookup, no padding between
/// symbols, and the whole run wrapped in the zero the network was trained to
/// see at both ends. Symbols it does not know are dropped, exactly as the
/// Piper path drops them — a phoneme rendered as some other phoneme is a
/// mispronunciation, and silence is the honest answer.
fn kokoro_ids(phonemes: &str) -> Vec<i64> {
    let mut ids = Vec::with_capacity(phonemes.chars().count() + 2);
    ids.push(0);
    for symbol in phonemes.chars() {
        if let Some((_, id)) = KOKORO_VOCAB.iter().find(|(known, _)| *known == symbol) {
            ids.push(*id);
        }
    }
    ids.push(0);
    ids
}

/// The style row for a run of this length. The file holds one row per token
/// count, so the phrasing follows the length of the line being spoken; past
/// the last row the longest phrasing is the closest thing to right.
fn kokoro_style(table: &[f32], tokens: usize) -> Vec<f32> {
    let row = tokens.min(KOKORO_STYLE_ROWS - 1);
    let start = row * KOKORO_STYLE_WIDTH;
    table
        .get(start..start + KOKORO_STYLE_WIDTH)
        .map(<[f32]>::to_vec)
        .unwrap_or_else(|| vec![0.0; KOKORO_STYLE_WIDTH])
}

/// Kokoro ships no metadata file, so this stands in for one. Everything a
/// Piper voice reads off disk, a Kokoro voice knows by being Kokoro: 24 kHz,
/// espeak phonemes, and the accent its style was trained in.
fn kokoro_config(model: &Model) -> Config {
    let voice = match model.languages.first().copied().unwrap_or("en-US") {
        tag if tag.eq_ignore_ascii_case("en-GB") => "en-gb",
        _ => "en-us",
    };
    Config {
        audio: Audio {
            sample_rate: KOKORO_RATE,
        },
        inference: Inference::default(),
        phoneme_type: PhonemeType::Espeak,
        espeak: Espeak {
            voice: voice.to_string(),
        },
        phoneme_id_map: HashMap::new(),
        num_speakers: 1,
    }
}

/// Read a style file into floats. Little-endian, which is what the publisher
/// wrote and what every machine this runs on reads.
fn kokoro_table(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|four| f32::from_le_bytes([four[0], four[1], four[2], four[3]]))
        .collect()
}

/// The leaf the shell appends to the application support directory.
pub const VOICES_FOLDER: &str = "voices";

/// A model is a program we are about to run, arriving over somebody else's CDN;
/// a truncated download and a tampered one are refused the same way.
pub fn digest_matches(bytes: &[u8], expected: &str) -> bool {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    same(&hasher.finalize(), expected)
}

/// The same check for a file, read a piece at a time rather than into memory.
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

/// Not constant-time on purpose: this is an integrity check, not a secret.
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

/// Resumable: the download goes to a `.part` file and a second attempt asks the
/// server to continue from where the first stopped; a server that ignores the
/// range starts the file again rather than splicing two downloads. Nothing is
/// installed until the digest matches, and a mismatch removes the partial file
/// so it cannot be resumed into place.
pub fn install(model: &Model, dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;

    let config_bytes = get(&model.config_url(), MAX_CONFIG_BYTES)?;
    if !digest_matches(&config_bytes, model.config_sha256) {
        return Err(SpeechError::Corrupt);
    }
    match model.family {
        // Parsed before it is written: metadata we cannot read is not metadata.
        Family::Piper => {
            let text = String::from_utf8_lossy(&config_bytes);
            Config::parse(&text)?;
        }
        // A style is not metadata but a block of floats, and the only thing
        // that can be wrong with it before it is used is its length.
        Family::Kokoro if config_bytes.len() as u64 != KOKORO_STYLE_BYTES => {
            return Err(SpeechError::Corrupt);
        }
        Family::Kokoro => {}
    }

    let weights = model.file(dir);

    // Every Kokoro voice shares one network. If a previous voice already
    // brought it, this one is the style vector and nothing else.
    if model.family == Family::Kokoro
        && weights.is_file()
        && file_digest_matches(&weights, model.sha256).unwrap_or(false)
    {
        write_atomically(&model.config_file(dir), &config_bytes)?;
        return Ok(());
    }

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

/// Remove an installed model. A Kokoro voice takes the shared network with it
/// only when it was the last one holding it; removing one voice must not
/// silently uninstall the others.
pub fn uninstall(model: &Model, dir: &Path) -> Result<()> {
    let style = model.config_file(dir);
    if style.exists() {
        fs::remove_file(&style)?;
    }
    if model.family == Family::Kokoro
        && REGISTRY
            .iter()
            .any(|other| other.family == Family::Kokoro && other.config_file(dir).is_file())
    {
        return Ok(());
    }
    for path in [model.file(dir), model.file(dir).with_extension("onnx.part")] {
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

/// Sessions are opened once and kept, because loading sixty megabytes of
/// weights per utterance would halve narration speed. The lock covers the whole
/// session: ONNX Runtime's `Run` wants exclusive use of it.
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
    /// Kokoro only: every style row this voice has, 510 by 256.
    style: Vec<f32>,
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

    /// Takes the default 190 wpm as the model's own pace. A model has no idea
    /// what a word is, so this stretches every phoneme and nothing cleverer.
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

    /// Fetch a model, the reader having already agreed to the size.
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

        let (config, style) = match model.family {
            Family::Piper => {
                let json = fs::read_to_string(model.config_file(&self.dir))?;
                (Config::parse(&json)?, Vec::new())
            }
            Family::Kokoro => (
                kokoro_config(model),
                kokoro_table(&fs::read(model.config_file(&self.dir))?),
            ),
        };
        let session = ort::session::Session::builder()
            .and_then(|mut builder| builder.commit_from_file(model.file(&self.dir)))
            .map_err(|error| SpeechError::Broken {
                detail: error.to_string(),
            })?;
        open.insert(
            model.id.to_string(),
            Loaded {
                session,
                config,
                style,
            },
        );
        Ok(())
    }
}

impl Engine for Neural {
    fn voices(&self) -> Vec<Voice> {
        self.offered()
            .map(|model| {
                let installed = model.installed(&self.dir);
                let wanted = model.download_bytes(&self.dir);
                Voice {
                    id: model.voice_id(),
                    name: model.name.to_string(),
                    languages: model.languages.iter().map(|l| (*l).to_string()).collect(),
                    kind: VoiceKind::Neural,
                    note: if installed {
                        "on this Mac".to_string()
                    } else {
                        format!("{} MB to download", wanted.div_ceil(1_000_000))
                    },
                    download: Some(Fetch {
                        bytes: wanted,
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
        let rate = loaded.config.audio.sample_rate;
        let quiet = || {
            Ok(Pcm {
                samples: Vec::new(),
                rate,
            })
        };

        match model.family {
            Family::Piper => {
                let ids = loaded.config.ids(&phonemes);
                if ids.len() < 3 {
                    // Nothing sayable here: no sound, rather than a noise.
                    return quiet();
                }
                infer(loaded, &ids, self.pace)
            }
            Family::Kokoro => {
                let ids = kokoro_ids(&phonemes);
                if ids.len() < 3 {
                    return quiet();
                }
                infer_kokoro(loaded, &ids, self.pace)
            }
        }
    }
}

/// Kokoro takes at most 510 tokens at a time, and a long sentence can pass
/// that. The run is spoken in pieces and joined.
///
/// Pieces are cut at the widest gap available — a space carries id 16, and a
/// break there falls between words rather than through one. The cut is only
/// arbitrary when a single run of 510 tokens holds no space at all, which no
/// language this speaks can produce.
fn infer_kokoro(loaded: &mut Loaded, ids: &[i64], pace: f32) -> Result<Pcm> {
    const SPACE: i64 = 16;
    let rate = loaded.config.audio.sample_rate;
    // The wrapping zeroes belong to each piece, not to the run.
    let body = &ids[1..ids.len() - 1];
    let room = KOKORO_MAX_TOKENS - 2;

    let mut spoken = Pcm {
        samples: Vec::new(),
        rate,
    };
    let mut rest = body;
    while !rest.is_empty() {
        let take = if rest.len() <= room {
            rest.len()
        } else {
            rest[..room]
                .iter()
                .rposition(|id| *id == SPACE)
                .map_or(room, |at| at + 1)
        };
        let (piece, remainder) = rest.split_at(take);
        rest = remainder;

        let mut run = Vec::with_capacity(piece.len() + 2);
        run.push(0);
        run.extend_from_slice(piece);
        run.push(0);
        spoken.append(&kokoro_pass(loaded, &run, pace)?)?;
    }
    Ok(spoken)
}

/// One forward pass through Kokoro: ids and a style row in, waveform out.
/// `speed` is the reciprocal of Piper's length scale — above one is faster —
/// so the engine's pace is inverted on the way in.
fn kokoro_pass(loaded: &mut Loaded, ids: &[i64], pace: f32) -> Result<Pcm> {
    let broken = |detail: String| SpeechError::Broken { detail };
    let rate = loaded.config.audio.sample_rate;

    let style = kokoro_style(&loaded.style, ids.len().saturating_sub(2));
    let input = ort::value::Tensor::from_array(([1usize, ids.len()], ids.to_vec()))
        .map_err(|error| broken(error.to_string()))?;
    let style_tensor = ort::value::Tensor::from_array(([1usize, KOKORO_STYLE_WIDTH], style))
        .map_err(|error| broken(error.to_string()))?;
    let speed = if pace > 0.0 { 1.0 / pace } else { 1.0 };
    let speed_tensor = ort::value::Tensor::from_array(([1usize], vec![speed]))
        .map_err(|error| broken(error.to_string()))?;

    let outputs = loaded
        .session
        .run(ort::inputs![
            "input_ids" => input,
            "style" => style_tensor,
            "speed" => speed_tensor,
        ])
        .map_err(|error| broken(error.to_string()))?;

    let value = outputs
        .get("waveform")
        .ok_or_else(|| broken("the voice returned no audio".to_string()))?;
    let (_, samples) = value
        .try_extract_tensor::<f32>()
        .map_err(|error| broken(error.to_string()))?;

    Ok(Pcm::from_f32(samples, rate))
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

/// Driving the `espeak-ng` **program**, when one is installed. Not a dependency
/// and not linked: asked for once at startup, and absent it nothing breaks.
pub mod espeak {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use crate::narrate::voice::{Result, SpeechError};

    /// Homebrew on Apple silicon, Homebrew on Intel, MacPorts, system.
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

    /// Text goes in on standard input, so no amount of punctuation in a book
    /// can turn into an argument.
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

/// The stress dictionary: a megabyte of data, for exactly one caller, [`ru`].
#[path = "stress.rs"]
pub mod stress;

/// Russian spelling to the phonemes a Piper model was trained on, written
/// against espeak-ng's own Russian output. Covers palatalisation before
/// `е ё и ю я ь` (with `ж ш ц` always hard and `ч щ й` always soft), regressive
/// voicing assimilation, final devoicing, the iotated vowels, and the few
/// spellings Russian does not read as written (`что`, genitive `-ого/-его`,
/// `-тся/-ться`).
///
/// Stress does not follow from spelling, and vowel reduction depends on it; see
/// [`stress`].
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

    /// Returns the phonemes and whether anything was dropped for want of a
    /// pronunciation, so the caller can refuse rather than read half a sentence.
    ///
    /// A word is phonemised knowing the word before it, which is what tells
    /// `за́мок` from `замо́к` (see [`super::stress`]). Only the immediately
    /// preceding word, and only across a space: a comma or full stop ends the
    /// run, since a preposition across a clause boundary governs nothing.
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

    /// Deliberately wider than Cyrillic: a Latin word left in a Russian
    /// sentence has to be noticed so it can be reported, which silently
    /// turning it into spaces would not do.
    fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '\u{0301}'
    }

    fn is_cyrillic(ch: char) -> bool {
        matches!(ch, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
    }

    /// Punctuation the models were trained with. Anything else becomes a
    /// space: the id map would drop it, and a word boundary is safer.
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

    /// The vowel a printed acute marks, counted in vowels. A book that sets
    /// stress has answered the question and nothing else is consulted.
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

    /// Which vowel is stressed, counted from zero: `ё` is always stressed, a
    /// one-vowel word has no choice, otherwise [`super::stress`]. `before` is
    /// the preceding word, which settles a homograph where anything can.
    ///
    /// `None` when the dictionary does not hold the word; [`render`] then leaves
    /// the vowels unreduced and prints no stress mark.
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

    /// The spellings Russian does not read as written. Must stay short: a
    /// longer list would be a pronunciation dictionary, which we do not have.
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

    /// Which consonants are soft, which vowels carry a `j`, and which
    /// obstruents have taken their neighbour's voicing.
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

    /// `щ` and `й` are soft by their own symbol and take no mark; `ц ж ш` are
    /// never soft at all.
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

    /// The reduction is espeak-ng's: unstressed `о` is always `ʌ`, unstressed
    /// `а` is `a` before the stress and at the end of a word and `ʌ` between,
    /// and `е и я` fall to `i` before the stress and `ɪ` after it.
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

        /// The Pushkin the interface's own fixture sets.
        const ONEGIN: &str = "Мой дядя самых честных правил, \
             Когда не в шутку занемог, \
             Он уважать себя заставил И лучше выдумать не мог. \
             Так думал молодой повеса, летя в пыли на почтовых, всевышней \
             волею Зевеса наследник всех своих родных. Друзья Людмилы и \
             Руслана! С героем моего романа без предисловий, сей же час \
             позвольте познакомить вас.";

        /// Modern prose, so the measurement is not taken twice on the same
        /// century.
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

        /// What share of a real page of Russian the dictionary answers for,
        /// printed with `--nocapture` rather than only asserted.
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

        /// Every reference on the right was recorded from espeak-ng 1.51.
        /// Words on the left carry their accent, so this tests the segmental
        /// rules and not the word list's coverage.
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
        /// settles anything, and takes the commoner reading otherwise.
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

    /// The shape every Piper voice publishes, cut to the symbols tests need.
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
    fn kokoro_wraps_its_ids_in_silence_and_drops_what_it_cannot_say() {
        // `ˈ` is 156, `a` is 43, space is 16; `√` is in no vocabulary.
        let ids = kokoro_ids("ˈa √a");
        assert_eq!(ids.first(), Some(&0), "the run opens on the pad");
        assert_eq!(ids.last(), Some(&0), "and closes on it");
        assert_eq!(&ids[1..ids.len() - 1], &[156, 43, 16, 43]);
    }

    #[test]
    fn an_unsayable_line_is_two_pads_and_nothing_between() {
        assert_eq!(kokoro_ids(""), vec![0, 0]);
        assert_eq!(kokoro_ids("√√√"), vec![0, 0]);
    }

    #[test]
    fn a_style_row_follows_the_length_of_the_line() {
        let mut table = vec![0.0f32; KOKORO_STYLE_ROWS * KOKORO_STYLE_WIDTH];
        table[KOKORO_STYLE_WIDTH * 7] = 7.0;
        table[KOKORO_STYLE_WIDTH * (KOKORO_STYLE_ROWS - 1)] = 99.0;

        assert_eq!(kokoro_style(&table, 7)[0], 7.0);
        assert_eq!(kokoro_style(&table, 7).len(), KOKORO_STYLE_WIDTH);
        // Past the last row the longest phrasing stands in, rather than a
        // panic or a row of zeroes.
        assert_eq!(kokoro_style(&table, 10_000)[0], 99.0);
    }

    #[test]
    fn a_short_style_file_is_answered_with_silence_not_a_panic() {
        assert_eq!(kokoro_style(&[], 4), vec![0.0; KOKORO_STYLE_WIDTH]);
        assert_eq!(kokoro_style(&[1.0, 2.0], 0).len(), KOKORO_STYLE_WIDTH);
    }

    #[test]
    fn a_style_file_is_read_little_endian() {
        let bytes: Vec<u8> = [1.0f32, -2.5, 0.0]
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect();
        assert_eq!(kokoro_table(&bytes), vec![1.0, -2.5, 0.0]);
        // A trailing byte that cannot make a float is left rather than
        // guessed at.
        assert_eq!(kokoro_table(&[0, 0, 0]), Vec::<f32>::new());
    }

    #[test]
    fn kokoro_knows_its_own_rate_and_accent() {
        for model in REGISTRY.iter().filter(|m| m.family == Family::Kokoro) {
            let config = kokoro_config(model);
            assert_eq!(config.audio.sample_rate, KOKORO_RATE);
            assert_eq!(config.phoneme_type, PhonemeType::Espeak);
            let wanted = if model.languages[0] == "en-GB" {
                "en-gb"
            } else {
                "en-us"
            };
            assert_eq!(config.espeak.voice, wanted, "{}", model.id);
        }
    }

    #[test]
    fn kokoro_needs_espeak_and_says_so() {
        for model in REGISTRY.iter().filter(|m| m.family == Family::Kokoro) {
            assert!(
                !model.speaks_without_espeak(),
                "{} claims to phonemise itself",
                model.id
            );
        }
    }

    #[test]
    fn the_second_kokoro_voice_costs_only_its_style() {
        let dir = std::env::temp_dir().join(format!("rubric-kokoro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let model = REGISTRY
            .iter()
            .find(|m| m.family == Family::Kokoro)
            .expect("a kokoro voice");

        assert_eq!(
            model.download_bytes(&dir),
            model.bytes + KOKORO_STYLE_BYTES,
            "the first voice brings the network with it"
        );
        std::fs::write(model.file(&dir), b"not really the weights").expect("write");
        assert_eq!(
            model.download_bytes(&dir),
            KOKORO_STYLE_BYTES,
            "the second voice does not fetch it again"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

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
            assert!(model.url().starts_with("https://"), "{}", model.id);

            match model.family {
                Family::Piper => {
                    assert!(model.path.ends_with(".onnx"), "{}", model.id);
                    assert!(model.config_url().ends_with(".onnx.json"), "{}", model.id);
                    assert!(
                        model.path.contains(model.id),
                        "the file is named after the voice: {}",
                        model.id
                    );
                }
                Family::Kokoro => {
                    // The paths are the other way round here: `path` is the
                    // style, and the weights are the one file they all share.
                    assert!(model.path.starts_with("voices/"), "{}", model.id);
                    assert!(model.path.ends_with(".bin"), "{}", model.id);
                    assert!(model.url().ends_with(".onnx"), "{}", model.id);
                    assert!(model.config_url().ends_with(".bin"), "{}", model.id);
                    let stem = model.id.strip_prefix("kokoro-").expect("a kokoro id");
                    assert!(
                        model.path.contains(stem),
                        "the style is named after the voice: {}",
                        model.id
                    );
                }
            }
        }

        // Every Kokoro voice must name the same weights, or installing a
        // second one would download a second copy and overwrite the first.
        let shared: Vec<_> = REGISTRY
            .iter()
            .filter(|model| model.family == Family::Kokoro)
            .map(|model| (model.sha256, model.bytes, model.url()))
            .collect();
        assert!(!shared.is_empty(), "kokoro is offered");
        assert!(
            shared.iter().all(|entry| *entry == shared[0]),
            "the kokoro voices disagree about the network they share"
        );

        // A style is exactly the block of floats the reader is told to expect.
        assert_eq!(KOKORO_STYLE_BYTES, 522_240);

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

    /// Never part of a test run: fetches a sixty-megabyte voice, verifies it
    /// against the registry digest, opens it in ONNX Runtime and reads a
    /// sentence of Russian. Run by hand when the registry or inference
    /// changes:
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

    /// Separate because it only means anything on a machine with espeak-ng.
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

    /// Where espeak-ng is absent this does nothing, as the engine does.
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
