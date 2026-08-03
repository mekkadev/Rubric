//! Turning a marked passage into another language: one passage, one request,
//! one answer.
//!
//! Nothing leaves this machine until the reader says so. DeepL needs a key, we
//! ship none, and there is no default endpoint: with no key in the library
//! [`translate`] makes no request at all.
//!
//! Two limits are enforced here rather than by the caller, because DeepL bills
//! by the character: at most [`MAX_CHARS`] go in one request, and a passage
//! already in the target language is not sent (see [`script_language`], and
//! DeepL's own reported source language for what a script cannot settle).

use serde::{Deserialize, Serialize};

use crate::store::Library;
use crate::{Error, Result};

/// Mirrors `Translation` in `src/types.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Translation {
    /// The passage as sent: as selected, unless longer than [`MAX_CHARS`].
    pub original: String,
    /// Source language, when it was reported or could be told from the script.
    pub from: Option<String>,
    pub to: String,
    pub text: String,
    /// Who translated it, or why nobody did.
    pub service: String,
}

/// One row in the library's settings table. The name is shown to the reader in
/// the translation sheet, so it cannot be changed on this side alone.
pub const KEY_SETTING: &str = "translate_key";

/// DeepL runs the free and paid tiers on separate hosts and answers 403 on the
/// wrong one. A free key says which it is in its own suffix, so the reader
/// never has to be asked which plan they are on.
const FREE_SUFFIX: &str = ":fx";
const FREE_ENDPOINT: &str = "https://api-free.deepl.com/v2/translate";
const PAID_ENDPOINT: &str = "https://api.deepl.com/v2/translate";

/// Past this a selection is a mis-drag, and sending it spends the reader's
/// allowance on their behalf.
pub const MAX_CHARS: usize = 3_000;

const SERVICE: &str = "DeepL";
const ALREADY: &str = "not translated: this passage is already in that language";
const NOTHING: &str = "not translated: there was nothing to send";

/// `key` is `None` when the reader has pasted none: nothing is sent and the
/// result says what to do about it. The key is an argument rather than read
/// here so the caller can release the library before the request; the reader
/// has to be able to turn a page while an answer is on its way. See
/// [`translate_for`] for a caller with nothing to hold.
pub fn translate(text: &str, to: &str, key: Option<&str>) -> Result<Translation> {
    let key = key.unwrap_or_default().trim();
    if key.is_empty() {
        return Err(Error::NoTranslationKey);
    }

    let passage = clamp(text);
    let target = target_code(to);
    if passage.trim().is_empty() {
        return Ok(unsent(passage, None, target, NOTHING));
    }
    if let Some(source) = script_language(&passage) {
        if same_language(source, &target) {
            let from = Some(source.to_string());
            return Ok(unsent(passage, from, target, ALREADY));
        }
    }

    let reply = send(key, &passage, &target)?;
    let Some(first) = reply.translations.into_iter().next() else {
        return Err(Error::TranslationFailed {
            detail: "it sent nothing back".to_string(),
        });
    };

    let from = first.detected_source_language.filter(|it| !it.is_empty());
    if from
        .as_deref()
        .is_some_and(|from| same_language(from, &target))
    {
        return Ok(unsent(passage, from, target, ALREADY));
    }
    Ok(Translation {
        original: passage,
        from,
        to: target,
        text: first.text,
        service: SERVICE.to_string(),
    })
}

/// [`translate`], with the key read from the library under [`KEY_SETTING`].
pub fn translate_for(library: &Library, text: &str, to: &str) -> Result<Translation> {
    let key = library.setting(KEY_SETTING)?;
    translate(text, to, key.as_deref())
}

/// One passage per request; batching would make the character limit harder to
/// hold.
#[derive(Serialize)]
struct Ask<'a> {
    text: [&'a str; 1],
    target_lang: &'a str,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    translations: Vec<Translated>,
}

#[derive(Deserialize)]
struct Translated {
    #[serde(default)]
    detected_source_language: Option<String>,
    text: String,
}

fn send(key: &str, passage: &str, target: &str) -> Result<Reply> {
    let ask = Ask {
        text: [passage],
        target_lang: target,
    };
    crate::fetch::agent()
        .post(endpoint_for(key))
        .header("Authorization", format!("DeepL-Auth-Key {key}"))
        .send_json(&ask)
        .map_err(failed)?
        .body_mut()
        .read_json::<Reply>()
        .map_err(failed)
}

/// The endpoint a key belongs to.
fn endpoint_for(key: &str) -> &'static str {
    if key.trim_end().ends_with(FREE_SUFFIX) {
        FREE_ENDPOINT
    } else {
        PAID_ENDPOINT
    }
}

/// DeepL's status codes are the only place it says anything useful, and none of
/// them should reach a reader as a number.
fn failed(error: ureq::Error) -> Error {
    let detail = match error {
        ureq::Error::StatusCode(401 | 403) => "the key was not accepted".to_string(),
        ureq::Error::StatusCode(429) => "too many at once; try again in a moment".to_string(),
        ureq::Error::StatusCode(456) => "this key's allowance is used up for the month".to_string(),
        ureq::Error::StatusCode(code) => format!("the service answered {code}"),
        _ => "the service could not be reached".to_string(),
    };
    Error::TranslationFailed { detail }
}

/// A passage that was not sent, with why in the `provider` field.
fn unsent(passage: String, from: Option<String>, to: String, why: &str) -> Translation {
    Translation {
        text: passage.clone(),
        original: passage,
        from,
        to,
        service: why.to_string(),
    }
}

/// Cuts on a word boundary so the request does not stop mid-syllable.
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

/// Upper case and hyphenated, with `EN-GB` and `PT-BR` kept whole because DeepL
/// treats them as separate targets.
fn target_code(to: &str) -> String {
    to.trim().replace('_', "-").to_uppercase()
}

/// Whether two language codes name the same language. `EN` and `EN-GB` do:
/// DeepL distinguishes them as targets, never as a reason to translate.
fn same_language(a: &str, b: &str) -> bool {
    fn base(code: &str) -> String {
        code.split('-').next().unwrap_or(code).to_uppercase()
    }
    !a.is_empty() && base(a) == base(b)
}

/// The language of a passage when its script settles the question by itself.
/// Not language detection: it says nothing about anything written in the Latin
/// alphabet. It exists only to spare a request that would come back
/// untranslated.
fn script_language(text: &str) -> Option<&'static str> {
    let mut letters = 0usize;
    let mut counts = [0usize; CODES.len()];
    for ch in text.chars() {
        if !ch.is_alphabetic() {
            continue;
        }
        letters += 1;
        if let Some(index) = script_of(ch) {
            counts[index] += 1;
        }
    }
    if letters == 0 {
        return None;
    }
    // Japanese is written in kana and Han together, so a single kana settles it
    // against the Han that surrounds it.
    if counts[JAPANESE] > 0 {
        return Some(CODES[JAPANESE]);
    }
    let (index, count) = counts.iter().enumerate().max_by_key(|(_, count)| **count)?;
    // Prose quotes and cites; a fifth of the letters may belong to another
    // alphabet without the passage belonging to it.
    (*count * 5 >= letters * 4).then_some(CODES[index])
}

/// The Latin alphabet is deliberately absent: most of what DeepL translates is
/// written in it, so it names nothing.
const CODES: [&str; 7] = ["ru", "el", "he", "ar", "ja", "ko", "zh"];
const JAPANESE: usize = 4;

fn script_of(ch: char) -> Option<usize> {
    Some(match ch as u32 {
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => 0,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => 1,
        0x0590..=0x05FF => 2,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF => 3,
        0x3040..=0x30FF | 0x31F0..=0x31FF => JAPANESE as u32,
        0x1100..=0x11FF | 0xA960..=0xA97F | 0xAC00..=0xD7AF => 5,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => 6,
        _ => return None,
    } as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every test here runs with the network off: the only path that would
    /// reach it is [`send`], and no test has a key that gets that far.
    fn library_with(key: Option<&str>) -> Library {
        let mut library = Library::open_in_memory().expect("library opens");
        if let Some(key) = key {
            library.set_setting(KEY_SETTING, key).expect("key");
        }
        library
    }

    #[test]
    fn without_a_key_nothing_is_sent_and_the_reader_is_told_where_to_put_one() {
        for key in [None, Some(""), Some("   "), Some("\n")] {
            // Both ways in: the key handed over, and the key looked up.
            let library = library_with(key);
            for attempt in [
                translate("Он сказал: «да».", "en", key),
                translate_for(&library, "Он сказал: «да».", "en"),
            ] {
                let refused = attempt.expect_err("no key is not a translation");
                assert!(matches!(refused, Error::NoTranslationKey), "{key:?}");

                let sentence = refused.to_string();
                assert!(sentence.contains("DeepL key"), "{sentence}");
                assert!(
                    sentence.contains("Settings"),
                    "the reader is told where to put it: {sentence}"
                );
                assert!(!sentence.contains("API"), "no jargon: {sentence}");
            }
        }
    }

    #[test]
    fn a_passage_already_in_the_target_language_is_not_sent() {
        let library = library_with(Some("a-key-that-is-never-used:fx"));
        let passage = "Алиса начинала уставать сидеть с сестрой на берегу.";

        let left = translate_for(&library, passage, "ru").expect("nothing to do is not a failure");
        assert_eq!(left.text, passage, "the passage comes back untouched");
        assert_eq!(left.original, passage);
        assert_eq!(left.from.as_deref(), Some("ru"));
        assert_eq!(left.to, "RU");
        assert_eq!(left.service, ALREADY);
        assert_ne!(left.service, SERVICE, "nobody translated it");

        let blank = translate("   \n ", "de", Some("a-key:fx")).expect("nothing to do");
        assert_eq!(blank.service, NOTHING);
        assert!(blank.from.is_none());
    }

    #[test]
    fn a_script_names_a_language_only_when_it_can() {
        assert_eq!(script_language("Он сказал: «да»."), Some("ru"));
        assert_eq!(script_language("Ἀλλὰ τί δεῖ λέγειν;"), Some("el"));
        assert_eq!(script_language("私は猫である"), Some("ja"));
        assert_eq!(script_language("東京"), Some("zh"), "Han alone is not kana");
        assert_eq!(script_language("안녕하세요"), Some("ko"));
        assert_eq!(script_language("مرحبا بالعالم"), Some("ar"));

        // The Latin alphabet is written by most of what DeepL translates.
        assert_eq!(script_language("Alice was beginning to get tired"), None);
        assert_eq!(script_language("Es war einmal ein Mädchen"), None);
        assert_eq!(script_language(""), None);
        assert_eq!(script_language("1865 — 147 §"), None);
        assert_eq!(
            script_language("Alice, или Алиса, in Wonderland, полный текст"),
            None,
            "a passage in two alphabets settles nothing"
        );
    }

    #[test]
    fn a_target_is_written_the_way_deepl_writes_it() {
        assert_eq!(target_code(" en "), "EN");
        assert_eq!(target_code("en-gb"), "EN-GB");
        assert_eq!(target_code("pt_br"), "PT-BR");
        assert_eq!(target_code("ZH"), "ZH");

        assert!(same_language("EN", "en-gb"));
        assert!(same_language("pt", "PT-BR"));
        assert!(same_language("RU", "ru"));
        assert!(!same_language("DE", "EN"));
        assert!(
            !same_language("", "EN"),
            "an unstated source is not a match"
        );
    }

    #[test]
    fn the_key_suffix_says_which_endpoint_it_belongs_to() {
        assert_eq!(endpoint_for("0123-4567:fx"), FREE_ENDPOINT);
        assert_eq!(endpoint_for("0123-4567:fx "), FREE_ENDPOINT);
        assert_eq!(endpoint_for("0123-4567"), PAID_ENDPOINT);
        assert_eq!(endpoint_for(""), PAID_ENDPOINT);
        assert!(FREE_ENDPOINT.starts_with("https://"));
        assert!(PAID_ENDPOINT.starts_with("https://"));
    }

    #[test]
    fn a_passage_longer_than_we_will_send_is_cut_on_a_word() {
        let short = "Curiouser and curiouser!";
        assert_eq!(clamp(short), short);

        let long = "слово ".repeat(2_000);
        let cut = clamp(&long);
        assert!(cut.chars().count() <= MAX_CHARS, "{}", cut.chars().count());
        assert!(cut.ends_with("слово"), "the request ends on a word");
        assert!(
            cut.chars().count() > MAX_CHARS - 20,
            "and not far short of it"
        );

        // A single unbroken run has no word to end on, and is still cut.
        let unbroken = "д".repeat(MAX_CHARS * 2);
        assert_eq!(clamp(&unbroken).chars().count(), MAX_CHARS);
    }

    #[test]
    fn an_answer_is_read_into_a_translation() {
        let body = r#"{"translations":[
            {"detected_source_language":"DE","text":"There is no place like home."},
            {"detected_source_language":"DE","text":"ignored"}
        ]}"#;
        let reply: Reply = serde_json::from_str(body).expect("an answer parses");
        assert_eq!(reply.translations.len(), 2);
        assert_eq!(
            reply.translations[0].detected_source_language.as_deref(),
            Some("DE")
        );
        assert_eq!(reply.translations[0].text, "There is no place like home.");

        // Fields DeepL may leave out do not make the answer unreadable.
        let sparse: Reply =
            serde_json::from_str(r#"{"translations":[{"text":"так"}]}"#).expect("parses");
        assert!(sparse.translations[0].detected_source_language.is_none());
        let empty: Reply = serde_json::from_str("{}").expect("parses");
        assert!(empty.translations.is_empty());
    }

    #[test]
    fn a_request_carries_the_passage_and_the_target_and_nothing_else() {
        let ask = Ask {
            text: ["Он сказал: «да»."],
            target_lang: "EN-GB",
        };
        let sent = serde_json::to_value(&ask).expect("a request serialises");
        assert_eq!(sent["text"][0], "Он сказал: «да».");
        assert_eq!(sent["target_lang"], "EN-GB");
        assert_eq!(
            sent.as_object().expect("an object").len(),
            2,
            "nothing about the reader or the book goes with it"
        );
    }

    #[test]
    fn a_refusal_reaches_the_reader_as_a_sentence() {
        for (error, expected) in [
            (ureq::Error::StatusCode(403), "the key was not accepted"),
            (
                ureq::Error::StatusCode(456),
                "this key's allowance is used up for the month",
            ),
            (ureq::Error::StatusCode(503), "the service answered 503"),
            (
                ureq::Error::HostNotFound,
                "the service could not be reached",
            ),
        ] {
            let sentence = failed(error).to_string();
            assert!(sentence.contains(expected), "{sentence}");
            assert!(
                sentence.starts_with("the passage could not be translated"),
                "{sentence}"
            );
        }
    }
}
