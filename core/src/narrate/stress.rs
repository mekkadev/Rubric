//! Where the stress falls in a Russian word.
//!
//! [`crate::narrate::neural`] can turn Russian spelling into the phonemes a
//! Piper model was trained on, and its own documentation named the hole it was
//! left with: Russian stress is lexical, so nothing in the spelling of a word
//! says where it lands. Without it every vowel keeps its full value and no
//! stress mark is printed, which is exactly what makes a reading sound wooden —
//! Russian vowel reduction is driven by stress, so a narrator that does not
//! know the stress is a metronome with a vocabulary.
//!
//! This module is the dictionary that closes it: 872,742 word forms, each with
//! the vowel it stresses, in one megabyte compiled into the binary.
//!
//! # Where the words come from
//!
//! The **English Wiktionary**, whose Russian entries carry the stress on the
//! headword and on every cell of every inflection table, taken from the
//! machine-readable extraction published at
//! <https://kaikki.org/dictionary/Russian/>. `tools/stress.py` fetches it,
//! throws away everything that is not a modern accented Cyrillic word form, and
//! writes `stress.bin` beside this file.
//!
//! **`stress.bin` is Creative Commons Attribution-ShareAlike (and GFDL 1.3) —
//! the licence of all English Wiktionary text — attributed to Wiktionary and
//! its contributors.** The rest of Rubric is not; a bundled dictionary keeps
//! the licence it arrived under. Redistribution is what that licence is for, so
//! shipping it is allowed, and nothing here ships data whose licence is
//! unknown.
//!
//! # The shape of the file
//!
//! A sorted table with a block index, front-coded and deflated. Sorted because
//! a lookup is then a binary search over 27,274 block heads followed by a scan
//! of at most 32 entries; front-coded because Russian inflection means the
//! table is mostly a list of words that share their first six letters with the
//! one above; deflated because a megabyte in the binary is cheaper than four,
//! and the four are only paid for by a reader who actually narrates a Russian
//! book on a machine with no espeak-ng.
//!
//! The exact layout is written down in `tools/stress.py`, which is the only
//! thing that writes it.
//!
//! # Homographs
//!
//! `замок` is two words in Russian and one on the page, and so are `мука`,
//! `потом`, `дома` and about sixteen thousand others. **A spelling with more
//! than one reading is resolved by part of speech when the words around it
//! settle which one it is — a noun after a preposition, a verb after a subject
//! pronoun — and otherwise takes the commoner reading**, which is the first one
//! in the file. Which is commoner was decided by hand for the homographs a book
//! actually contains; see `COMMONER` in `tools/stress.py`, where the list and
//! the reasoning are written out. This is a guess about which word was meant,
//! never a guess about how Russian works.

use std::cmp::Ordering;
use std::io::Read as _;
use std::sync::OnceLock;

/// The dictionary, compiled in. Built by `tools/stress.py`; see this module's
/// documentation for the source and the licence.
const BLOB: &[u8] = include_bytes!("stress.bin");

/// The first eight bytes of the blob, the last of them the format version.
const MAGIC: &[u8; 8] = b"RUBSTRS\x01";

/// Magic, alphabet size, block size, two reserved, then four `u32` counts.
const HEADER: usize = 8 + 1 + 1 + 2 + 4 * 4;

/// The 32 letters a key may be spelled with, in Unicode order, with `ё` left
/// out on purpose: `ё` is always stressed, the narrator knows that without
/// being told, and a word containing it is never filed here. Because the codes
/// follow Unicode order, comparing two keys byte by byte is the same as
/// comparing the words, which is what makes the binary search legitimate.
const ALPHABET: &str = "абвгдежзийклмнопрстуфхцчшщъыьэюя";

/// The longest key the length byte can describe. Six bits of it are the length;
/// the other two say how many readings follow.
const MAX_KEY: usize = 63;

/* ---- Parts of speech ----------------------------------------------------- */

/// As much grammar as this module has, which is as much as the words around a
/// homograph will honestly support. Anything finer needs a parser; anything
/// coarser does not separate `вести́` the verb from `ве́сти` the noun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Noun,
    Verb,
    Adjective,
    Adverb,
}

/// The codes the file is written with. Zero means a spelling with one reading,
/// where there is nothing to disambiguate and the byte is spent elsewhere.
const NOUN: u8 = 1;
const VERB: u8 = 2;
const ADJECTIVE: u8 = 3;
const ADVERB: u8 = 4;

impl Part {
    fn accepts(self, code: u8) -> bool {
        match self {
            // A preposition governs a noun phrase, and the first word of one is
            // as often an adjective as a noun.
            Part::Noun | Part::Adjective => code == NOUN || code == ADJECTIVE,
            Part::Verb => code == VERB,
            Part::Adverb => code == ADVERB,
        }
    }
}

/// Prepositions, after which the next word belongs to a noun phrase and is not
/// a finite verb. This settles `пропа́сть`/`про́пасть`, `вести́`/`ве́сти`,
/// `село́`/`се́ло` and their kind whenever a book writes them with one in front.
#[rustfmt::skip]
const PREPOSITIONS: &[&str] = &[
    "без", "в", "во", "для", "до", "за", "из", "изо", "к", "ко", "между", "на",
    "над", "о", "об", "обо", "от", "ото", "перед", "по", "под", "подо", "при",
    "про", "с", "со", "у", "через",
];

/// Words after which the next one is a verb: the pronouns that stand as a
/// subject, and the two question words that do the same job.
const SUBJECTS: &[&str] = &[
    "она", "они", "оно", "он", "вы", "кто", "мы", "ты", "что", "я",
];

/// What the word before this one says about which part of speech it is.
///
/// Two rules and no more, because two rules can be stated and checked. Anything
/// they do not settle is left to the commoner reading, which is what happens
/// for the great majority of words in any case.
pub fn expected(before: Option<&str>) -> Option<Part> {
    let previous = before?.trim().to_lowercase().replace('\u{0301}', "");
    if previous.is_empty() {
        return None;
    }
    if PREPOSITIONS.contains(&previous.as_str()) {
        return Some(Part::Noun);
    }
    if SUBJECTS.contains(&previous.as_str()) {
        return Some(Part::Verb);
    }
    None
}

/* ---- The table ----------------------------------------------------------- */

struct Table {
    /// Where each block begins in `body`.
    offsets: Vec<u32>,
    /// The front-coded entries, inflated.
    body: Vec<u8>,
    words: usize,
}

/// Read once, on the first Russian word that needs it, and kept. A blob that
/// does not parse is `None` and every lookup then answers `None`, which is the
/// behaviour this module had before the dictionary existed: even vowels and no
/// stress mark. Nothing here may panic.
fn table() -> Option<&'static Table> {
    static TABLE: OnceLock<Option<Table>> = OnceLock::new();
    TABLE.get_or_init(|| parse(BLOB)).as_ref()
}

fn parse(blob: &[u8]) -> Option<Table> {
    if blob.len() < HEADER || blob.get(..8)? != MAGIC {
        return None;
    }
    let number = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(blob.get(at..at + 4)?.try_into().ok()?))
    };
    if blob.get(8).copied()? as usize != ALPHABET.chars().count() {
        return None;
    }
    let words = number(12)? as usize;
    let blocks = number(16)? as usize;
    let body_len = number(20)? as usize;
    let deflated = number(24)? as usize;
    if words == 0 || blocks == 0 || body_len == 0 {
        return None;
    }

    let index = blob.get(HEADER..HEADER.checked_add(blocks.checked_mul(4)?)?)?;
    let offsets: Vec<u32> = index
        .chunks_exact(4)
        .map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
        .collect();
    if offsets.windows(2).any(|pair| pair[0] >= pair[1]) {
        return None;
    }

    let start = HEADER + blocks * 4;
    let payload = blob.get(start..start.checked_add(deflated)?)?;
    let mut body = Vec::with_capacity(body_len);
    flate2::read::ZlibDecoder::new(payload)
        .read_to_end(&mut body)
        .ok()?;
    if body.len() != body_len || offsets.last().copied()? as usize >= body_len {
        return None;
    }

    Some(Table {
        offsets,
        body,
        words,
    })
}

impl Table {
    /// The key a block begins with, which is written out whole so that a binary
    /// search can read it without decoding anything before it.
    fn head(&self, block: usize) -> Option<&[u8]> {
        let at = *self.offsets.get(block)? as usize;
        if *self.body.get(at)? != 0 {
            return None;
        }
        let length = (*self.body.get(at + 1)? & 0x3F) as usize;
        self.body.get(at + 2..at + 2 + length)
    }

    /// The readings of one key, or `None` if the table does not hold it.
    fn find(&self, key: &[u8]) -> Option<&[u8]> {
        let mut low = 0usize;
        let mut high = self.offsets.len();
        while low < high {
            let middle = low + (high - low) / 2;
            match self.head(middle) {
                Some(head) if head <= key => low = middle + 1,
                _ => high = middle,
            }
        }
        // Nothing when every block head is already greater than the key: the
        // key would sort before the first word in the table, so it is not here.
        let block = low.checked_sub(1)?;

        let end = self
            .offsets
            .get(block + 1)
            .map_or(self.body.len(), |next| *next as usize);
        let mut at = *self.offsets.get(block)? as usize;
        let mut word: Vec<u8> = Vec::with_capacity(MAX_KEY);

        while at < end {
            let shared = *self.body.get(at)? as usize;
            let length = *self.body.get(at + 1)?;
            let rest = (length & 0x3F) as usize;
            let readings = usize::from(length >> 6) + 1;
            let after_key = at + 2 + rest;
            let tail = self.body.get(at + 2..after_key)?;
            if shared > word.len() {
                return None;
            }
            word.truncate(shared);
            word.extend_from_slice(tail);
            match word.as_slice().cmp(key) {
                Ordering::Equal => return self.body.get(after_key..after_key + readings),
                // The table is sorted, so nothing further along can match.
                Ordering::Greater => return None,
                Ordering::Less => {}
            }
            at = after_key + readings;
        }
        None
    }
}

/// One word as the key it is filed under: one byte a letter, indexed into
/// [`ALPHABET`]. `None` for anything the table cannot hold — a word with `ё` in
/// it, a Latin letter, a digit, a word longer than the length byte allows.
fn encode(word: &str) -> Option<Vec<u8>> {
    let mut key = Vec::with_capacity(word.len() / 2);
    for letter in word.chars() {
        let lowered = letter.to_lowercase().next()?;
        let at = ALPHABET.chars().position(|known| known == lowered)?;
        key.push(at as u8);
        if key.len() > MAX_KEY {
            return None;
        }
    }
    if key.is_empty() {
        return None;
    }
    Some(key)
}

/// Which vowel of `word` is stressed, counted from zero, or `None` when the
/// dictionary does not hold it.
///
/// `expecting` is what the sentence around the word says it is, from
/// [`expected`]. A spelling with one reading ignores it. A spelling with
/// several takes the first reading of that part of speech, and where there is
/// none — because the context said nothing, or because both readings are nouns,
/// as `за́мок` and `замо́к` are — it takes the commoner reading instead.
pub fn look_up(word: &str, expecting: Option<Part>) -> Option<usize> {
    let key = encode(word)?;
    let readings = table()?.find(&key)?;
    if let Some(part) = expecting {
        for reading in readings {
            if part.accepts(reading >> 5) {
                return Some(usize::from(reading & 0x1F));
            }
        }
    }
    readings.first().map(|reading| usize::from(reading & 0x1F))
}

/// Whether the dictionary holds this spelling at all, whatever it says about
/// it. This is how coverage over a real page of Russian is measured.
pub fn holds(word: &str) -> bool {
    encode(word)
        .and_then(|key| table().and_then(|table| table.find(&key)))
        .is_some()
}

/// How many word forms the dictionary holds. Zero if the blob did not parse,
/// which is the one thing worth being able to see from outside.
pub fn words() -> usize {
    table().map_or(0, |table| table.words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blob_parses_and_holds_what_it_says_it_holds() {
        let table = table().expect("the dictionary is compiled in");
        assert_eq!(table.words, words());
        assert!(words() > 500_000, "{} words", words());
        assert!(BLOB.len() < 4 * 1024 * 1024, "{} bytes", BLOB.len());
        assert_eq!(table.offsets.len(), table.words.div_ceil(32));
    }

    /// A table of words whose stress is not in dispute, written out by hand.
    /// The index is the stressed vowel counted from zero, and every one of them
    /// was checked against the accent Wiktionary prints for it.
    #[test]
    fn the_dictionary_agrees_with_words_whose_stress_is_known() {
        for (word, at) in [
            ("молоко", 2),   // молоко́
            ("корова", 1),   // коро́ва
            ("сестра", 1),   // сестра́
            ("голова", 2),   // голова́
            ("хорошо", 2),   // хорошо́
            ("который", 1),  // кото́рый
            ("минута", 1),   // мину́та
            ("работать", 1), // рабо́тать
            ("сегодня", 1),  // сего́дня
            ("человек", 2),  // челове́к
            ("здравствуйте", 0),
            ("спасибо", 1),
            ("пожалуйста", 1),
            ("библиотека", 3),
            ("университет", 4),
            ("разговаривать", 2),
            ("книга", 0),
            ("окно", 1),
            ("дорога", 1),
            ("письмо", 1),
            ("язык", 1),
        ] {
            assert_eq!(look_up(word, None), Some(at), "{word}");
        }

        // Anything the table cannot hold is refused rather than guessed at.
        assert_eq!(look_up("hello", None), None, "not Cyrillic");
        assert_eq!(look_up("", None), None);
        assert_eq!(look_up("ёлка", None), None, "ё is not filed here");
        assert_eq!(
            look_up("стол", None),
            None,
            "one syllable is not filed here"
        );
        assert_eq!(
            look_up("мнемозинушка", None),
            None,
            "a word nobody has written down"
        );
    }

    /// The stress is the same whatever case the book set the word in.
    #[test]
    fn a_capital_letter_is_the_same_word() {
        assert_eq!(look_up("Москва", None), look_up("москва", None));
        assert_eq!(look_up("МОСКВА", None), Some(1));
    }

    /// Homographs: the part of speech decides where the sentence settles it,
    /// and the commoner reading stands where it does not.
    #[test]
    fn a_homograph_takes_the_reading_the_sentence_asks_for() {
        // Two nouns, and no context can tell them apart: the commoner reading
        // is taken and it is the one written down in tools/stress.py.
        assert_eq!(look_up("замок", None), Some(0), "за́мок, the castle");
        assert_eq!(look_up("замок", Some(Part::Noun)), Some(0), "still за́мок");
        assert_eq!(look_up("мука", None), Some(0), "му́ка, the torment");
        assert_eq!(look_up("атлас", None), Some(0), "а́тлас, the maps");

        // A noun and a verb, which the words around them do settle.
        assert_eq!(look_up("пропасть", None), Some(1), "пропа́сть, to vanish");
        assert_eq!(
            look_up("пропасть", Some(Part::Noun)),
            Some(0),
            "про́пасть, the abyss, after a preposition"
        );
        assert_eq!(look_up("вести", Some(Part::Noun)), Some(0), "ве́сти, news");
        assert_eq!(
            look_up("вести", Some(Part::Verb)),
            Some(1),
            "вести́, to lead"
        );
        assert_eq!(look_up("село", Some(Part::Verb)), Some(0), "се́ло, it set");
        assert_eq!(look_up("село", None), Some(1), "село́, the village");

        // потом is a noun and an adverb, and the adverb is what a book means.
        assert_eq!(look_up("потом", None), Some(1), "пото́м, afterwards");
        assert_eq!(look_up("потом", Some(Part::Noun)), Some(0), "по́том, sweat");
    }

    #[test]
    fn the_word_before_says_what_the_next_one_is() {
        assert_eq!(expected(Some("в")), Some(Part::Noun));
        assert_eq!(expected(Some("НА")), Some(Part::Noun));
        assert_eq!(expected(Some("под")), Some(Part::Noun));
        assert_eq!(expected(Some("он")), Some(Part::Verb));
        assert_eq!(expected(Some("что")), Some(Part::Verb));
        assert_eq!(expected(Some("я")), Some(Part::Verb));
        assert_eq!(expected(None), None);
        assert_eq!(expected(Some("")), None);
        assert_eq!(expected(Some("  ")), None);
        assert_eq!(
            expected(Some("дом")),
            None,
            "an ordinary word settles nothing"
        );
        assert_eq!(
            expected(Some("во\u{301}")),
            Some(Part::Noun),
            "accent and all"
        );
    }

    #[test]
    fn a_part_of_speech_accepts_what_it_should() {
        assert!(Part::Noun.accepts(NOUN));
        assert!(
            Part::Noun.accepts(ADJECTIVE),
            "a noun phrase may open with one"
        );
        assert!(!Part::Noun.accepts(VERB));
        assert!(!Part::Verb.accepts(NOUN));
        assert!(Part::Verb.accepts(VERB));
        assert!(Part::Adverb.accepts(ADVERB));
        assert!(!Part::Adverb.accepts(NOUN));
    }

    #[test]
    fn holding_a_word_and_looking_it_up_are_the_same_question() {
        assert!(holds("молоко"));
        assert!(holds("Молоко"));
        assert!(!holds("ёлка"));
        assert!(!holds("wordsworth"));
        assert!(!holds(""));
    }

    /// A blob that is damaged is refused rather than read: nothing here may
    /// panic on bytes, even bytes we shipped ourselves.
    #[test]
    fn a_damaged_blob_is_refused_rather_than_read() {
        assert!(parse(&[]).is_none());
        assert!(parse(b"not a dictionary at all").is_none());
        assert!(parse(&BLOB[..HEADER]).is_none(), "header and nothing else");
        assert!(parse(&BLOB[..BLOB.len() / 2]).is_none(), "half a file");

        let mut wrong = BLOB.to_vec();
        wrong[7] = 0x02;
        assert!(parse(&wrong).is_none(), "a version we do not know");

        let mut torn = BLOB.to_vec();
        let at = torn.len() - 32;
        torn[at] ^= 0xFF;
        assert!(parse(&torn).is_none(), "a byte flipped in the payload");
    }
}
