//! Written text in, speakable text out.
//!
//! Everything here exists because a reader's eye resolves something silently
//! that a voice cannot. `§ 4` is "section four" to the eye and "paragraph sign
//! four" to a synthesiser. `Л. Н. Толстой` is a name to the eye and a sentence
//! boundary with two abbreviations in it to a synthesiser. `2 книги` is read
//! `две книги` by any Russian speaker and `два книги` by any naive expander,
//! and that single wrong vowel is the most audible mistake this module can
//! make.
//!
//! # What this is not
//!
//! It is not a normaliser of the text the reader sees. Chapter offsets are
//! defined by [`crate::sanitize::text_of`] and nothing here may change them:
//! this produces a *separate* string, handed to the voice, and the mapping back
//! to offsets is kept by the stage that segments it. Call it on visible text,
//! never on markup.
//!
//! # Language
//!
//! `lang` is a BCP-47 tag; only the primary subtag is read, and only `ru` and
//! `en` are known. Anything else is returned with the language-neutral work
//! done (symbols, ellipsis, dashes) and no word expansion, which is the right
//! failure: a French passage read with English number words is worse than a
//! French passage with digits in it, because the voice will at least say the
//! digits in French.
//!
//! # Grammatical agreement
//!
//! Russian numerals govern the case of the noun they count, and decline
//! themselves. The noun in the book is already correct — the author wrote
//! `2 книги`, not `2 книга` — so the noun is the evidence, and the job is to
//! make the numeral agree with it rather than the other way round. See
//! `ru_gender_of_counted` and `ru_case_after` for exactly how much is inferred
//! and where the module gives up and takes the nominative.

/// Russian case. `Acc` is only ever used for inanimate readings, which is what
/// a numeral in running text needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Nom,
    Gen,
    Dat,
    Acc,
    Ins,
    Prep,
}

impl Case {
    fn index(self) -> usize {
        match self {
            Case::Nom => 0,
            Case::Gen => 1,
            Case::Dat => 2,
            Case::Acc => 3,
            Case::Ins => 4,
            Case::Prep => 5,
        }
    }
}

/// Grammatical gender, for the numerals that have one (`один`, `два`) and for
/// every ordinal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gender {
    Masc,
    Fem,
    Neut,
}

/// The languages this module actually knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    Ru,
    /// Neither. Symbols and punctuation still get done; words do not.
    Other,
}

impl Lang {
    fn of(tag: &str) -> Lang {
        let primary = tag
            .split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match primary.as_str() {
            "en" => Lang::En,
            "ru" => Lang::Ru,
            _ => Lang::Other,
        }
    }
}

/// Turn written text into text that can be spoken.
///
/// Idempotent in the sense that matters: running it twice produces the same
/// string as running it once, because everything it emits is words and plain
/// punctuation with no digits, roman numerals or abbreviation points left in it.
pub fn speakable(text: &str, lang: &str) -> String {
    let lang = Lang::of(lang);
    let tokens = scan(text);
    let expanded = expand(&tokens, lang);
    join(&expanded)
}

/* ---- Scanning ----------------------------------------------------------- */

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    /// A run of letters, possibly with an internal apostrophe or hyphen.
    Word(String),
    /// A run of digits, with an internal decimal separator when one is present
    /// between digits. Group separators are not joined: `1 000` is two numbers
    /// and stays that way, because in a book it is as likely to be a column.
    Num(String),
    /// Whitespace, kept verbatim so paragraph structure survives.
    Space(String),
    /// One punctuation or symbol character.
    Punct(char),
}

impl Tok {
    fn word(&self) -> Option<&str> {
        match self {
            Tok::Word(w) => Some(w),
            _ => None,
        }
    }

    fn num(&self) -> Option<&str> {
        match self {
            Tok::Num(n) => Some(n),
            _ => None,
        }
    }

    fn is_punct(&self, ch: char) -> bool {
        matches!(self, Tok::Punct(c) if *c == ch)
    }

    fn is_space(&self) -> bool {
        matches!(self, Tok::Space(_))
    }
}

fn scan(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::Space(chars[start..i].iter().collect()));
        } else if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            // A separator counts only between digits, so `p. 3.` keeps its full
            // stop and `3,14` does not lose its comma to punctuation. Whether a
            // separator is a decimal point or a thousands group is a question
            // about the language, and is settled in `parse_number`.
            while i + 1 < chars.len()
                && matches!(chars[i], '.' | ',')
                && chars[i + 1].is_ascii_digit()
            {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push(Tok::Num(chars[start..i].iter().collect()));
        } else if is_word_char(ch) {
            let start = i;
            while i < chars.len() && is_word_char(chars[i]) {
                i += 1;
                // An apostrophe or hyphen inside a word belongs to the word.
                if i + 1 < chars.len()
                    && matches!(chars[i], '\'' | '\u{2019}' | '-')
                    && is_word_char(chars[i + 1])
                {
                    i += 1;
                }
            }
            out.push(Tok::Word(chars[start..i].iter().collect()));
        } else {
            out.push(Tok::Punct(ch));
            i += 1;
        }
    }
    out
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphabetic()
}

fn join(tokens: &[Tok]) -> String {
    let mut out = String::new();
    for token in tokens {
        match token {
            Tok::Word(w) | Tok::Num(w) | Tok::Space(w) => out.push_str(w),
            Tok::Punct(c) => out.push(*c),
        }
    }
    // Expansions replace a token with several words, and a dropped abbreviation
    // point can leave a doubled space behind. Collapse only runs of plain
    // spaces; newlines are structure and are left alone.
    tidy(&collapse_spaces(&out))
}

/// A dash that became a comma leaves the space that stood before it. No
/// language writes a space before a comma, and some engines pause twice for it.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, ',' | '.') && out.ends_with(' ') {
            out.pop();
        }
        out.push(ch);
    }
    out
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for ch in text.chars() {
        if ch == ' ' {
            if !last_space {
                out.push(ch);
            }
            last_space = true;
        } else {
            last_space = false;
            out.push(ch);
        }
    }
    out.trim_matches(' ').to_string()
}

/* ---- The driver --------------------------------------------------------- */

fn expand(tokens: &[Tok], lang: Lang) -> Vec<Tok> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        match match_at(tokens, i, lang) {
            Some((used, said)) if used > 0 => {
                out.push(Tok::Word(said));
                i += used;
            }
            _ => {
                out.push(tokens[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// Longest match wins, and the order below is the priority. A date contains a
/// year, a year contains a number and a number contains a digit, so the larger
/// pattern has to be offered the position first.
fn match_at(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    match &tokens[i] {
        Tok::Word(word) => match_initials(tokens, i, lang)
            .or_else(|| match_month_first_date(tokens, i, lang))
            .or_else(|| match_roman(tokens, i, lang, word))
            .or_else(|| match_abbrev(tokens, i, lang)),
        Tok::Num(_) => match_iso_date(tokens, i, lang)
            .or_else(|| match_day_first_date(tokens, i, lang))
            .or_else(|| match_time(tokens, i, lang))
            .or_else(|| match_range(tokens, i, lang))
            .or_else(|| match_percent(tokens, i, lang))
            .or_else(|| match_currency_after(tokens, i, lang))
            .or_else(|| match_ordinal_suffix(tokens, i, lang))
            .or_else(|| match_grouped_number(tokens, i, lang))
            .or_else(|| match_position_number(tokens, i, lang))
            .or_else(|| match_year(tokens, i, lang))
            .or_else(|| match_plain_number(tokens, i, lang)),
        Tok::Punct(ch) => {
            match_currency_before(tokens, i, lang).or_else(|| match_symbol(tokens, i, lang, *ch))
        }
        Tok::Space(_) => None,
    }
}

/* ---- Looking around a token --------------------------------------------- */

/// Punctuation that stands between a word and the number it governs without
/// breaking the relation: an opening bracket or quotation mark.
fn is_transparent(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '«' | '"' | '\u{201C}' | '\u{2018}' | '\'' | '\u{2014}' | '\u{2013}'
    )
}

/// The word before position `i`, looking past spaces and opening punctuation.
fn word_before(tokens: &[Tok], i: usize) -> Option<&str> {
    word_before_at(tokens, i).map(|(_, word)| word)
}

/// The token before position `i` that is not whitespace.
fn token_before(tokens: &[Tok], i: usize) -> Option<&Tok> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        if !tokens[j].is_space() {
            return Some(&tokens[j]);
        }
    }
    None
}

/// Index of the next token that is not whitespace.
fn next_index(tokens: &[Tok], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < tokens.len() && tokens[j].is_space() {
        j += 1;
    }
    (j < tokens.len()).then_some(j)
}

fn lower(word: &str) -> String {
    word.to_lowercase()
}

fn is_capitalised(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}

/// Give a replacement the capital its original had, so an expansion at the head
/// of a sentence still reads as one.
fn match_capitalisation(original: &str, said: &str) -> String {
    // An all-capitals original is a form, not a position in a sentence: `AD` is
    // `anno domini`, never `Anno domini`.
    let shouting = original.chars().count() > 1 && original.chars().all(char::is_uppercase);
    if !is_capitalised(original) || is_capitalised(said) || shouting {
        return said.to_string();
    }
    let mut chars = said.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => said.to_string(),
    }
}

/* ---- Reading a number off the page -------------------------------------- */

/// A number as written: an integer, or an integer with a fractional tail kept
/// as the digits the author wrote, because `3,10` is "ten hundredths" and
/// `3,1` is "one tenth" and the trailing zero is not noise.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Int(u64),
    Dec(u64, String),
}

impl Value {
    fn as_int(&self) -> Option<u64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Dec(..) => None,
        }
    }
}

fn decimal_mark(lang: Lang) -> char {
    match lang {
        Lang::Ru => ',',
        Lang::En | Lang::Other => '.',
    }
}

/// Which of `.` and `,` was a decimal point and which grouped thousands.
///
/// Both conventions appear in both languages' books, so the shape of the digits
/// decides where the language does not: a separator followed by exactly three
/// digits, in a number whose every group is three digits, is a thousands mark
/// whichever character it is.
fn parse_number(text: &str, lang: Lang) -> Option<Value> {
    if !text.contains(['.', ',']) {
        return text.parse::<u64>().ok().map(Value::Int);
    }
    let last_sep = text.rfind(['.', ','])?;
    let sep = text[last_sep..].chars().next()?;
    let mixed = text.contains('.') && text.contains(',');
    let decimal = mixed || sep == decimal_mark(lang) || !grouped(text, sep);

    if decimal {
        let head: String = text[..last_sep]
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        let tail = &text[last_sep + sep.len_utf8()..];
        let whole = if head.is_empty() {
            0
        } else {
            head.parse::<u64>().ok()?
        };
        Some(Value::Dec(whole, tail.to_string()))
    } else {
        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
        digits.parse::<u64>().ok().map(Value::Int)
    }
}

/// Whether every separator in the number sits between groups of three digits,
/// which is what a thousands mark does and what a decimal point does not.
fn grouped(text: &str, sep: char) -> bool {
    let parts: Vec<&str> = text.split(sep).collect();
    parts.len() >= 2
        && (1..=3).contains(&parts[0].len())
        && parts[1..].iter().all(|part| part.len() == 3)
        && parts
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_digit()))
}

/// Say a number with no further context: the plain reading in the language.
fn say_value(value: &Value, lang: Lang, case: Case, gender: Gender) -> String {
    match value {
        Value::Int(n) => match lang {
            Lang::Ru => ru_cardinal(*n, case, gender),
            _ => en_cardinal(*n),
        },
        Value::Dec(whole, frac) => match lang {
            Lang::Ru => ru_decimal(*whole, frac),
            _ => en_decimal(*whole, frac),
        },
    }
}

/* ---- Russian agreement -------------------------------------------------- */

/// Case a numeral takes, read off the preposition that governs it and checked
/// against the ending of the noun it counts.
///
/// Two pieces of evidence are needed because neither alone is enough. `в` is
/// prepositional in `в 5 книгах` and accusative in `в 5 часов`; the noun tells
/// them apart. The noun alone cannot, because `5 книг` is genitive plural after
/// the numeral whatever case the phrase as a whole is in.
///
/// Where the two do not agree, or where there is no preposition, this returns
/// the nominative. That is the honest answer: a nominative numeral in an
/// oblique phrase is how a great many Russian speakers read aloud anyway, and
/// it is never the wrong *word*, only the wrong ending.
fn ru_case_after(prep: Option<&str>, noun: Option<&str>) -> Case {
    let Some(prep) = prep.map(lower) else {
        return Case::Nom;
    };
    let noun = noun.map(lower).unwrap_or_default();
    let ends = |suffixes: &[&str]| suffixes.iter().any(|s| noun.ends_with(s));

    match prep.as_str() {
        // These take the genitive and nothing else, so the noun is not consulted.
        "без" | "для" | "до" | "из" | "из-за" | "из-под" | "около" | "от" | "у" | "после"
        | "против" | "кроме" | "среди" | "вокруг" | "свыше" | "более" | "менее" | "выше"
        | "ниже" | "вместо" | "возле" | "мимо" | "начиная" => Case::Gen,
        "к" | "ко" if ends(&["ам", "ям"]) => Case::Dat,
        "с" | "со" if ends(&["ами", "ями", "ой", "ей", "ью", "ом", "ем"]) => {
            Case::Ins
        }
        "над" | "под" | "перед" | "между" if ends(&["ами", "ями", "ой", "ей", "ом", "ем"]) => {
            Case::Ins
        }
        // `-ах`/`-ях` is a prepositional plural and `-е` a prepositional
        // singular; both settle `в` and `на`, which are otherwise accusative.
        "в" | "во" | "на" | "о" | "об" | "обо" | "при" | "по" if ends(&["ах", "ях", "е"]) => {
            Case::Prep
        }
        _ => Case::Nom,
    }
}

/// Gender the numeral must take, read off the form of the noun the author
/// already wrote.
///
/// The numeral's gender is only visible in `один` and `два`, and those two
/// govern different forms of the noun, which is what makes the inference work:
///
/// * `…1` counts a nominative singular, so `книга` is feminine, `окно` neuter,
///   `день` masculine.
/// * `…2`, `…3`, `…4` count a genitive singular, and there the feminine ends in
///   `-ы`/`-и` (`две книги`, `две ночи`) while the masculine and neuter end in
///   `-а`/`-я` (`два часа`, `два дня`, `два окна`).
/// * Everything else counts a genitive plural, where the numeral has no gender
///   at all and none of this matters.
///
/// The known miss is a masculine noun in `-а` — `два мужчины` would be read
/// `две мужчины`. It is rare after a numeral and it is the price of not
/// carrying a dictionary.
fn ru_gender_of_counted(n: u64, noun: Option<&str>) -> Gender {
    let teen = (11..=14).contains(&(n % 100));
    let digit = n % 10;
    if teen || !(1..=4).contains(&digit) {
        return Gender::Masc;
    }
    let Some(noun) = noun.map(lower) else {
        return Gender::Masc;
    };
    let ends = |suffix: &str| noun.ends_with(suffix);

    if digit == 1 {
        // Nominative singular.
        if ends("ь") {
            return if RU_SOFT_FEMININE.contains(&noun.as_str()) {
                Gender::Fem
            } else {
                Gender::Masc
            };
        }
        if ends("а") || ends("я") {
            Gender::Fem
        } else if ends("о") || ends("е") {
            Gender::Neut
        } else {
            Gender::Masc
        }
    } else {
        // Genitive singular.
        if ends("ы") || ends("и") {
            Gender::Fem
        } else {
            Gender::Masc
        }
    }
}

/// Words that follow a numeral without being counted by it. `с 1941 по 1945`
/// would otherwise read `по` as a neuter noun and produce `сорок одно`.
const RU_FUNCTION_WORDS: &[&str] = &[
    "и", "а", "но", "или", "по", "до", "от", "в", "во", "на", "с", "со", "к", "ко", "о", "об", "у",
    "за", "из", "для", "при", "же", "ли", "бы", "не", "ни", "что", "как", "это", "был", "была",
    "было", "были",
];

/// Feminine nouns in `-ь`, where the ending alone says nothing. The list is the
/// ones a book counts: hours of the night, doors, parts, lives.
const RU_SOFT_FEMININE: &[&str] = &[
    "ночь",
    "дверь",
    "часть",
    "тетрадь",
    "жизнь",
    "смерть",
    "вещь",
    "речь",
    "площадь",
    "степень",
    "мысль",
    "печать",
    "тень",
    "цепь",
    "постель",
    "кровать",
    "лошадь",
    "церковь",
    "соль",
    "боль",
    "власть",
    "весть",
    "запись",
    "рукопись",
    "надпись",
    "повесть",
    "ткань",
    "тварь",
    "новость",
    "область",
    "ступень",
    "цель",
    "четверть",
    "треть",
];

/// A Russian noun in the forms a counted phrase needs.
struct Noun {
    /// Nominative, genitive, dative, instrumental, prepositional singular.
    sg: [&'static str; 5],
    /// Genitive, dative, instrumental, prepositional plural.
    pl: [&'static str; 4],
}

/// The form of a counted noun after `n`, in the case the phrase is in.
fn ru_counted(n: u64, noun: &Noun, case: Case) -> &str {
    let teen = (11..=14).contains(&(n % 100));
    let digit = n % 10;
    let one = digit == 1 && !teen;
    let few = (2..=4).contains(&digit) && !teen;
    match case {
        Case::Nom | Case::Acc => {
            if one {
                noun.sg[0]
            } else if few {
                noun.sg[1]
            } else {
                noun.pl[0]
            }
        }
        Case::Gen => {
            if one {
                noun.sg[1]
            } else {
                noun.pl[0]
            }
        }
        Case::Dat => {
            if one {
                noun.sg[2]
            } else {
                noun.pl[1]
            }
        }
        Case::Ins => {
            if one {
                noun.sg[3]
            } else {
                noun.pl[2]
            }
        }
        Case::Prep => {
            if one {
                noun.sg[4]
            } else {
                noun.pl[3]
            }
        }
    }
}

const PERCENT: Noun = Noun {
    sg: ["процент", "процента", "проценту", "процентом", "проценте"],
    pl: ["процентов", "процентам", "процентами", "процентах"],
};
const RUBLE: Noun = Noun {
    sg: ["рубль", "рубля", "рублю", "рублём", "рубле"],
    pl: ["рублей", "рублям", "рублями", "рублях"],
};
const KOPECK: Noun = Noun {
    sg: ["копейка", "копейки", "копейке", "копейкой", "копейке"],
    pl: ["копеек", "копейкам", "копейками", "копейках"],
};
const DOLLAR: Noun = Noun {
    sg: ["доллар", "доллара", "доллару", "долларом", "долларе"],
    pl: ["долларов", "долларам", "долларами", "долларах"],
};
const CENT: Noun = Noun {
    sg: ["цент", "цента", "центу", "центом", "центе"],
    pl: ["центов", "центам", "центами", "центах"],
};
const POUND: Noun = Noun {
    sg: ["фунт", "фунта", "фунту", "фунтом", "фунте"],
    pl: ["фунтов", "фунтам", "фунтами", "фунтах"],
};
const PENNY: Noun = Noun {
    sg: ["пенс", "пенса", "пенсу", "пенсом", "пенсе"],
    pl: ["пенсов", "пенсам", "пенсами", "пенсах"],
};
const EURO: Noun = Noun {
    sg: ["евро", "евро", "евро", "евро", "евро"],
    pl: ["евро", "евро", "евро", "евро"],
};
const YEN: Noun = Noun {
    sg: ["иена", "иены", "иене", "иеной", "иене"],
    pl: ["иен", "иенам", "иенами", "иенах"],
};
const HOUR: Noun = Noun {
    sg: ["час", "часа", "часу", "часом", "часе"],
    pl: ["часов", "часам", "часами", "часах"],
};

/// `год` has a suppletive genitive plural — `пять лет`, never `пять годов` —
/// and a locative in `-у`: `в 1905 году`.
const YEAR: Noun = Noun {
    sg: ["год", "года", "году", "годом", "году"],
    pl: ["лет", "годам", "годами", "годах"],
};

/* ---- Russian numerals --------------------------------------------------- */

/// Nominative, genitive, dative, accusative, instrumental, prepositional.
type Forms = [&'static str; 6];

const RU_ONE_M: Forms = ["один", "одного", "одному", "один", "одним", "одном"];
const RU_ONE_F: Forms = ["одна", "одной", "одной", "одну", "одной", "одной"];
const RU_ONE_N: Forms = ["одно", "одного", "одному", "одно", "одним", "одном"];
const RU_TWO_M: Forms = ["два", "двух", "двум", "два", "двумя", "двух"];
const RU_TWO_F: Forms = ["две", "двух", "двум", "две", "двумя", "двух"];

/// Zero to nineteen. The entries for one and two are the masculine forms and
/// are never read from here; [`ru_under_twenty`] picks the gender first.
const RU_SMALL: [Forms; 20] = [
    ["ноль", "нуля", "нулю", "ноль", "нулём", "нуле"],
    RU_ONE_M,
    RU_TWO_M,
    ["три", "трёх", "трём", "три", "тремя", "трёх"],
    [
        "четыре",
        "четырёх",
        "четырём",
        "четыре",
        "четырьмя",
        "четырёх",
    ],
    ["пять", "пяти", "пяти", "пять", "пятью", "пяти"],
    ["шесть", "шести", "шести", "шесть", "шестью", "шести"],
    ["семь", "семи", "семи", "семь", "семью", "семи"],
    ["восемь", "восьми", "восьми", "восемь", "восемью", "восьми"],
    ["девять", "девяти", "девяти", "девять", "девятью", "девяти"],
    ["десять", "десяти", "десяти", "десять", "десятью", "десяти"],
    [
        "одиннадцать",
        "одиннадцати",
        "одиннадцати",
        "одиннадцать",
        "одиннадцатью",
        "одиннадцати",
    ],
    [
        "двенадцать",
        "двенадцати",
        "двенадцати",
        "двенадцать",
        "двенадцатью",
        "двенадцати",
    ],
    [
        "тринадцать",
        "тринадцати",
        "тринадцати",
        "тринадцать",
        "тринадцатью",
        "тринадцати",
    ],
    [
        "четырнадцать",
        "четырнадцати",
        "четырнадцати",
        "четырнадцать",
        "четырнадцатью",
        "четырнадцати",
    ],
    [
        "пятнадцать",
        "пятнадцати",
        "пятнадцати",
        "пятнадцать",
        "пятнадцатью",
        "пятнадцати",
    ],
    [
        "шестнадцать",
        "шестнадцати",
        "шестнадцати",
        "шестнадцать",
        "шестнадцатью",
        "шестнадцати",
    ],
    [
        "семнадцать",
        "семнадцати",
        "семнадцати",
        "семнадцать",
        "семнадцатью",
        "семнадцати",
    ],
    [
        "восемнадцать",
        "восемнадцати",
        "восемнадцати",
        "восемнадцать",
        "восемнадцатью",
        "восемнадцати",
    ],
    [
        "девятнадцать",
        "девятнадцати",
        "девятнадцати",
        "девятнадцать",
        "девятнадцатью",
        "девятнадцати",
    ],
];

/// Twenty to ninety, indexed by the tens digit; the first two rows are unused.
const RU_TENS: [Forms; 10] = [
    ["", "", "", "", "", ""],
    ["", "", "", "", "", ""],
    [
        "двадцать",
        "двадцати",
        "двадцати",
        "двадцать",
        "двадцатью",
        "двадцати",
    ],
    [
        "тридцать",
        "тридцати",
        "тридцати",
        "тридцать",
        "тридцатью",
        "тридцати",
    ],
    ["сорок", "сорока", "сорока", "сорок", "сорока", "сорока"],
    [
        "пятьдесят",
        "пятидесяти",
        "пятидесяти",
        "пятьдесят",
        "пятьюдесятью",
        "пятидесяти",
    ],
    [
        "шестьдесят",
        "шестидесяти",
        "шестидесяти",
        "шестьдесят",
        "шестьюдесятью",
        "шестидесяти",
    ],
    [
        "семьдесят",
        "семидесяти",
        "семидесяти",
        "семьдесят",
        "семьюдесятью",
        "семидесяти",
    ],
    [
        "восемьдесят",
        "восьмидесяти",
        "восьмидесяти",
        "восемьдесят",
        "восемьюдесятью",
        "восьмидесяти",
    ],
    [
        "девяносто",
        "девяноста",
        "девяноста",
        "девяносто",
        "девяноста",
        "девяноста",
    ],
];

/// One hundred to nine hundred, indexed by the hundreds digit.
const RU_HUNDREDS: [Forms; 10] = [
    ["", "", "", "", "", ""],
    ["сто", "ста", "ста", "сто", "ста", "ста"],
    [
        "двести",
        "двухсот",
        "двумстам",
        "двести",
        "двумястами",
        "двухстах",
    ],
    [
        "триста",
        "трёхсот",
        "трёмстам",
        "триста",
        "тремястами",
        "трёхстах",
    ],
    [
        "четыреста",
        "четырёхсот",
        "четырёмстам",
        "четыреста",
        "четырьмястами",
        "четырёхстах",
    ],
    [
        "пятьсот",
        "пятисот",
        "пятистам",
        "пятьсот",
        "пятьюстами",
        "пятистах",
    ],
    [
        "шестьсот",
        "шестисот",
        "шестистам",
        "шестьсот",
        "шестьюстами",
        "шестистах",
    ],
    [
        "семьсот",
        "семисот",
        "семистам",
        "семьсот",
        "семьюстами",
        "семистах",
    ],
    [
        "восемьсот",
        "восьмисот",
        "восьмистам",
        "восемьсот",
        "восемьюстами",
        "восьмистах",
    ],
    [
        "девятьсот",
        "девятисот",
        "девятистам",
        "девятьсот",
        "девятьюстами",
        "девятистах",
    ],
];

const THOUSAND: Noun = Noun {
    sg: ["тысяча", "тысячи", "тысяче", "тысячей", "тысяче"],
    pl: ["тысяч", "тысячам", "тысячами", "тысячах"],
};
const MILLION: Noun = Noun {
    sg: ["миллион", "миллиона", "миллиону", "миллионом", "миллионе"],
    pl: ["миллионов", "миллионам", "миллионами", "миллионах"],
};
const MILLIARD: Noun = Noun {
    sg: [
        "миллиард",
        "миллиарда",
        "миллиарду",
        "миллиардом",
        "миллиарде",
    ],
    pl: ["миллиардов", "миллиардам", "миллиардами", "миллиардах"],
};

fn ru_under_twenty(n: u64, case: Case, gender: Gender) -> &'static str {
    let c = case.index();
    match (n, gender) {
        (1, Gender::Masc) => RU_ONE_M[c],
        (1, Gender::Fem) => RU_ONE_F[c],
        (1, Gender::Neut) => RU_ONE_N[c],
        (2, Gender::Fem) => RU_TWO_F[c],
        (2, _) => RU_TWO_M[c],
        _ => RU_SMALL[n as usize][c],
    }
}

/// One group of three digits, 1..=999.
fn ru_group(n: u64, case: Case, gender: Gender) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let hundreds = n / 100;
    let rest = n % 100;
    if hundreds > 0 {
        parts.push(RU_HUNDREDS[hundreds as usize][case.index()]);
    }
    if rest > 0 {
        if rest < 20 {
            parts.push(ru_under_twenty(rest, case, gender));
        } else {
            parts.push(RU_TENS[(rest / 10) as usize][case.index()]);
            if !rest.is_multiple_of(10) {
                parts.push(ru_under_twenty(rest % 10, case, gender));
            }
        }
    }
    parts.join(" ")
}

/// A Russian cardinal, declined, with the gender applied to `один` and `два`.
///
/// `1000` is `тысяча`, not `одна тысяча`: Russian drops the numeral before a
/// bare thousand, and a voice that says `одна тысяча девятьсот пятый год`
/// sounds like a bank statement.
pub fn ru_cardinal(n: u64, case: Case, gender: Gender) -> String {
    if n == 0 {
        return RU_SMALL[0][case.index()].to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    // value, scale noun, the scale's own gender, and whether a leading `один`
    // is dropped before it.
    let groups: [(u64, Option<&Noun>, Gender, bool); 4] = [
        (
            n / 1_000_000_000 % 1000,
            Some(&MILLIARD),
            Gender::Masc,
            false,
        ),
        (n / 1_000_000 % 1000, Some(&MILLION), Gender::Masc, false),
        (n / 1_000 % 1000, Some(&THOUSAND), Gender::Fem, true),
        (n % 1000, None, gender, false),
    ];
    for (value, scale, group_gender, drop_one) in groups {
        if value == 0 {
            continue;
        }
        match scale {
            Some(noun) => {
                if !(drop_one && value == 1) {
                    parts.push(ru_group(value, case, group_gender));
                }
                parts.push(ru_counted(value, noun, case).to_string());
            }
            None => parts.push(ru_group(value, case, group_gender)),
        }
    }
    parts.join(" ")
}

/// The masculine nominative of the ordinal that names `n`'s last component,
/// and the value that component carries.
fn ru_ordinal_tail(n: u64) -> Option<(&'static str, u64)> {
    const UNITS: [&str; 10] = [
        "",
        "первый",
        "второй",
        "третий",
        "четвёртый",
        "пятый",
        "шестой",
        "седьмой",
        "восьмой",
        "девятый",
    ];
    const TEENS: [&str; 10] = [
        "десятый",
        "одиннадцатый",
        "двенадцатый",
        "тринадцатый",
        "четырнадцатый",
        "пятнадцатый",
        "шестнадцатый",
        "семнадцатый",
        "восемнадцатый",
        "девятнадцатый",
    ];
    const TENS: [&str; 10] = [
        "",
        "",
        "двадцатый",
        "тридцатый",
        "сороковой",
        "пятидесятый",
        "шестидесятый",
        "семидесятый",
        "восьмидесятый",
        "девяностый",
    ];
    const HUNDREDS: [&str; 10] = [
        "",
        "сотый",
        "двухсотый",
        "трёхсотый",
        "четырёхсотый",
        "пятисотый",
        "шестисотый",
        "семисотый",
        "восьмисотый",
        "девятисотый",
    ];

    let two = n % 100;
    if (10..20).contains(&two) {
        return Some((TEENS[(two - 10) as usize], two));
    }
    if !n.is_multiple_of(10) {
        return Some((UNITS[(n % 10) as usize], n % 10));
    }
    if two != 0 {
        return Some((TENS[(two / 10) as usize], two));
    }
    let three = n % 1000;
    if three != 0 {
        return Some((HUNDREDS[(three / 100) as usize], three));
    }
    None
}

/// A Russian ordinal, declined and gendered.
///
/// Only the last component is an ordinal — `тысяча девятьсот пятый`, not
/// `тысячный девятисотый пятый` — which is why the prefix is a cardinal in the
/// nominative however the phrase as a whole is declined.
pub fn ru_ordinal(n: u64, case: Case, gender: Gender) -> String {
    match ru_ordinal_tail(n) {
        Some((tail, value)) => {
            let ending = ru_adjective(tail, case, gender);
            let prefix = n - value;
            if prefix == 0 {
                ending
            } else {
                format!(
                    "{} {}",
                    ru_cardinal(prefix, Case::Nom, Gender::Masc),
                    ending
                )
            }
        }
        // A round thousand: `2000` is `двухтысячный`, one word, built on the
        // genitive of the multiplier.
        None if n >= 1000 => {
            let thousands = n / 1000;
            let stem = if thousands == 1 {
                String::new()
            } else {
                ru_cardinal(thousands, Case::Gen, Gender::Masc).replace(' ', "")
            };
            ru_adjective(&format!("{stem}тысячный"), case, gender)
        }
        None => ru_adjective("нулевой", case, gender),
    }
}

/// `1920-е годы`, `the 1920s`. A decade is an ordinal in the plural, and the
/// plural has no gender, which is the one place the ending is unambiguous.
fn ru_ordinal_plural(n: u64, case: Case) -> String {
    let ending = match case {
        Case::Nom | Case::Acc => "ые",
        Case::Gen | Case::Prep => "ых",
        Case::Dat => "ым",
        Case::Ins => "ыми",
    };
    match ru_ordinal_tail(n) {
        Some((tail, value)) => {
            let stem: String = {
                let chars: Vec<char> = tail.chars().collect();
                chars[..chars.len().saturating_sub(2)].iter().collect()
            };
            let prefix = n - value;
            if prefix == 0 {
                format!("{stem}{ending}")
            } else {
                format!(
                    "{} {stem}{ending}",
                    ru_cardinal(prefix, Case::Nom, Gender::Masc)
                )
            }
        }
        None => ru_ordinal(n, case, Gender::Masc),
    }
}

/// Decline an ordinal given in the masculine nominative.
fn ru_adjective(masculine: &str, case: Case, gender: Gender) -> String {
    // `третий` is the one soft ordinal and declines like a possessive.
    if masculine == "третий" {
        const M: Forms = [
            "третий",
            "третьего",
            "третьему",
            "третий",
            "третьим",
            "третьем",
        ];
        const F: Forms = [
            "третья",
            "третьей",
            "третьей",
            "третью",
            "третьей",
            "третьей",
        ];
        const N: Forms = [
            "третье",
            "третьего",
            "третьему",
            "третье",
            "третьим",
            "третьем",
        ];
        let table = match gender {
            Gender::Masc => M,
            Gender::Fem => F,
            Gender::Neut => N,
        };
        return table[case.index()].to_string();
    }
    let stem: String = {
        let chars: Vec<char> = masculine.chars().collect();
        chars[..chars.len().saturating_sub(2)].iter().collect()
    };
    let ending = match (gender, case) {
        (Gender::Masc, Case::Nom) | (Gender::Masc, Case::Acc) => {
            return masculine.to_string();
        }
        (Gender::Masc, Case::Gen) | (Gender::Neut, Case::Gen) => "ого",
        (Gender::Masc, Case::Dat) | (Gender::Neut, Case::Dat) => "ому",
        (Gender::Masc, Case::Ins) | (Gender::Neut, Case::Ins) => "ым",
        (Gender::Masc, Case::Prep) | (Gender::Neut, Case::Prep) => "ом",
        (Gender::Neut, Case::Nom) | (Gender::Neut, Case::Acc) => "ое",
        (Gender::Fem, Case::Nom) => "ая",
        (Gender::Fem, Case::Acc) => "ую",
        (Gender::Fem, _) => "ой",
    };
    format!("{stem}{ending}")
}

/// `3,14` is `три целых четырнадцать сотых`, and the numerator is feminine
/// because the fraction it counts is (`одна десятая`, `две десятых`).
fn ru_decimal(whole: u64, frac: &str) -> String {
    const UNITS: [(&str, &str); 6] = [
        ("десятая", "десятых"),
        ("сотая", "сотых"),
        ("тысячная", "тысячных"),
        ("десятитысячная", "десятитысячных"),
        ("стотысячная", "стотысячных"),
        ("миллионная", "миллионных"),
    ];
    let Some((one, many)) = UNITS.get(frac.chars().count().saturating_sub(1)).copied() else {
        // Beyond a millionth, read it as it is written rather than invent a
        // name for the denominator.
        let digits: Vec<String> = frac.chars().map(|d| ru_digit_name(d).to_string()).collect();
        return format!(
            "{} запятая {}",
            ru_cardinal(whole, Case::Nom, Gender::Masc),
            digits.join(" ")
        );
    };
    let numerator = frac.parse::<u64>().unwrap_or(0);
    let whole_word = if whole % 10 == 1 && whole % 100 != 11 {
        "целая"
    } else {
        "целых"
    };
    let unit = if numerator % 10 == 1 && numerator % 100 != 11 {
        one
    } else {
        many
    };
    format!(
        "{} {} {} {}",
        ru_cardinal(whole, Case::Nom, Gender::Fem),
        whole_word,
        ru_cardinal(numerator, Case::Nom, Gender::Fem),
        unit
    )
}

fn ru_digit_name(digit: char) -> &'static str {
    match digit {
        '0' => "ноль",
        '1' => "один",
        '2' => "два",
        '3' => "три",
        '4' => "четыре",
        '5' => "пять",
        '6' => "шесть",
        '7' => "семь",
        '8' => "восемь",
        '9' => "девять",
        _ => "",
    }
}

/* ---- English numerals --------------------------------------------------- */

const EN_ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

const EN_TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

const EN_SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

fn en_under_hundred(n: u64) -> String {
    if n < 20 {
        return EN_ONES[n as usize].to_string();
    }
    let tens = EN_TENS[(n / 10) as usize];
    match n % 10 {
        0 => tens.to_string(),
        unit => format!("{tens}-{}", EN_ONES[unit as usize]),
    }
}

/// An English cardinal.
///
/// `and` before the last part is kept — `one hundred and five`, not `one
/// hundred five`. It is what a British book says and what an American one says
/// out loud, and without it long numbers run together in the ear.
pub fn en_cardinal(n: u64) -> String {
    if n < 100 {
        return en_under_hundred(n);
    }
    let mut parts: Vec<String> = Vec::new();
    let mut rest = n;
    for (scale, name) in EN_SCALES {
        if rest >= scale {
            parts.push(format!("{} {name}", en_cardinal(rest / scale)));
            rest %= scale;
        }
    }
    if rest >= 100 {
        parts.push(format!("{} hundred", EN_ONES[(rest / 100) as usize]));
        rest %= 100;
    }
    if rest > 0 {
        parts.push(format!("and {}", en_under_hundred(rest)));
    }
    parts.join(" ")
}

/// An English ordinal: the last word of the cardinal takes the ordinal form,
/// through the hyphen if there is one.
pub fn en_ordinal(n: u64) -> String {
    let cardinal = en_cardinal(n);
    let (head, last) = match cardinal.rsplit_once(' ') {
        Some((head, last)) => (Some(head), last),
        None => (None, cardinal.as_str()),
    };
    let (prefix, final_word) = match last.rsplit_once('-') {
        Some((prefix, word)) => (Some(prefix), word),
        None => (None, last),
    };
    let ordinal = en_ordinal_word(final_word);
    let joined = match prefix {
        Some(prefix) => format!("{prefix}-{ordinal}"),
        None => ordinal,
    };
    match head {
        Some(head) => format!("{head} {joined}"),
        None => joined,
    }
}

fn en_ordinal_word(word: &str) -> String {
    const IRREGULAR: [(&str, &str); 16] = [
        ("one", "first"),
        ("two", "second"),
        ("three", "third"),
        ("five", "fifth"),
        ("eight", "eighth"),
        ("nine", "ninth"),
        ("twelve", "twelfth"),
        ("twenty", "twentieth"),
        ("thirty", "thirtieth"),
        ("forty", "fortieth"),
        ("fifty", "fiftieth"),
        ("sixty", "sixtieth"),
        ("seventy", "seventieth"),
        ("eighty", "eightieth"),
        ("ninety", "ninetieth"),
        ("zero", "zeroth"),
    ];
    for (plain, ordinal) in IRREGULAR {
        if word == plain {
            return ordinal.to_string();
        }
    }
    format!("{word}th")
}

/// A year, read as a book reads it: `nineteen fourteen`, `nineteen oh five`,
/// `nineteen hundred`, `two thousand five`, `ten sixty-six`.
pub fn en_year(n: u64) -> String {
    if n < 1000 || n.is_multiple_of(1000) {
        return en_cardinal(n);
    }
    // The two thousands are said in full; nobody says `twenty oh five`.
    if (2001..=2009).contains(&n) {
        return format!("two thousand {}", EN_ONES[(n % 10) as usize]);
    }
    let high = n / 100;
    let low = n % 100;
    if low == 0 {
        return format!("{} hundred", en_cardinal(high));
    }
    if low < 10 {
        return format!("{} oh {}", en_cardinal(high), EN_ONES[low as usize]);
    }
    format!("{} {}", en_cardinal(high), en_under_hundred(low))
}

/// `the 1920s` is `the nineteen twenties`: the year, with its last word made
/// plural.
fn en_decade(n: u64) -> String {
    let year = en_year(n);
    match year.rsplit_once(' ') {
        Some((head, last)) => format!("{head} {}", pluralise(last)),
        None => pluralise(&year),
    }
}

fn pluralise(word: &str) -> String {
    match word.strip_suffix('y') {
        Some(stem) => format!("{stem}ies"),
        None => format!("{word}s"),
    }
}

fn en_decimal(whole: u64, frac: &str) -> String {
    let digits: Vec<&str> = frac
        .chars()
        .filter(char::is_ascii_digit)
        .map(|d| EN_ONES[(d as u8 - b'0') as usize])
        .collect();
    format!("{} point {}", en_cardinal(whole), digits.join(" "))
}

/* ---- Roman numerals ----------------------------------------------------- */

/// The value of a roman numeral, or `None` if the string is not one in the
/// canonical form. The round trip is the check: `MIX` is 1009 and reads back as
/// `MIX`, `DID` is not a numeral at all and reads back as something else, and
/// no lowercase form is accepted, because `mix` and `did` are English words.
pub fn roman_value(text: &str) -> Option<u64> {
    if text.is_empty() || !text.chars().all(|c| "IVXLCDM".contains(c)) {
        return None;
    }
    let mut total: u64 = 0;
    let mut previous = 0;
    for ch in text.chars().rev() {
        let value = match ch {
            'I' => 1,
            'V' => 5,
            'X' => 10,
            'L' => 50,
            'C' => 100,
            'D' => 500,
            'M' => 1000,
            _ => return None,
        };
        if value < previous {
            total -= value;
        } else {
            total += value;
            previous = value;
        }
    }
    (total > 0 && total < 4000 && roman_of(total) == text).then_some(total)
}

fn roman_of(mut n: u64) -> String {
    const TABLE: [(u64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (value, glyph) in TABLE {
        while n >= value {
            out.push_str(glyph);
            n -= value;
        }
    }
    out
}

/* ---- Initials ----------------------------------------------------------- */

/// `Л. Н. Толстой`, `H. G. Wells`. The defect is not that a voice cannot say a
/// letter — it is that `Л.` ends a sentence and `H. G.` is offered to the
/// engine as a word. Spelling the letters removes both: the points go, and what
/// is left is what a person says out loud.
///
/// A Cyrillic letter takes its Russian name and a Latin letter its English one,
/// whatever the language of the passage, because that is how a reader says a
/// foreign initial.
fn match_initials(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let mut letters: Vec<char> = Vec::new();
    let mut cursor = i;
    let mut end = i;
    loop {
        let Some(word) = tokens.get(cursor).and_then(Tok::word) else {
            break;
        };
        let mut chars = word.chars();
        let (Some(letter), None) = (chars.next(), chars.next()) else {
            break;
        };
        if !letter.is_uppercase() || !tokens.get(cursor + 1).is_some_and(|t| t.is_punct('.')) {
            break;
        }
        letters.push(letter);
        end = cursor + 2;
        cursor = end;
        if tokens.get(cursor).is_some_and(Tok::is_space) {
            cursor += 1;
        }
    }
    if letters.is_empty() {
        return None;
    }
    // A name has to follow, or this is a numbered heading rather than a person.
    first_non_space(tokens, end)
        .and_then(|k| tokens[k].word())
        .filter(|word| is_capitalised(word) && word.chars().count() > 1)?;
    // `I.` alone is the English first person and a list marker far more often
    // than it is an initial; two or more letters settle it.
    if lang == Lang::En && letters == ['I'] {
        return None;
    }
    let named: Vec<&str> = letters
        .iter()
        .map(|letter| letter_name(*letter))
        .collect::<Option<Vec<_>>>()?;
    Some((end - i, named.join(" ")))
}

fn letter_name(letter: char) -> Option<&'static str> {
    const LATIN: [&str; 26] = [
        "ay",
        "bee",
        "see",
        "dee",
        "ee",
        "eff",
        "gee",
        "aitch",
        "eye",
        "jay",
        "kay",
        "el",
        "em",
        "en",
        "oh",
        "pee",
        "cue",
        "ar",
        "ess",
        "tee",
        "you",
        "vee",
        "double you",
        "ex",
        "why",
        "zed",
    ];
    const CYRILLIC: [(char, &str); 31] = [
        ('А', "а"),
        ('Б', "бэ"),
        ('В', "вэ"),
        ('Г', "гэ"),
        ('Д', "дэ"),
        ('Е', "е"),
        ('Ё', "ё"),
        ('Ж', "жэ"),
        ('З', "зэ"),
        ('И', "и"),
        ('Й', "и краткое"),
        ('К', "ка"),
        ('Л', "эль"),
        ('М', "эм"),
        ('Н', "эн"),
        ('О', "о"),
        ('П', "пэ"),
        ('Р', "эр"),
        ('С', "эс"),
        ('Т', "тэ"),
        ('У', "у"),
        ('Ф', "эф"),
        ('Х', "ха"),
        ('Ц', "цэ"),
        ('Ч', "че"),
        ('Ш', "ша"),
        ('Щ', "ща"),
        ('Ы', "ы"),
        ('Э', "э"),
        ('Ю', "ю"),
        ('Я', "я"),
    ];
    if letter.is_ascii_alphabetic() {
        let index = (letter.to_ascii_uppercase() as u8 - b'A') as usize;
        return LATIN.get(index).copied();
    }
    CYRILLIC
        .iter()
        .find(|(ch, _)| *ch == letter)
        .map(|(_, name)| *name)
}

/* ---- Roman numerals in a chapter position ------------------------------- */

/// English words that put a roman numeral in a position where it is a number.
const EN_POSITIONS: &[&str] = &[
    "chapter", "chap", "ch", "part", "pt", "book", "bk", "volume", "vol", "act", "scene", "canto",
    "section", "sec", "appendix", "article", "psalm",
];

/// Russian position words, matched on the stem so an inflected `главе` or
/// `части` counts, with the gender the ordinal has to agree with.
const RU_POSITIONS: &[(&str, Gender)] = &[
    ("глав", Gender::Fem),
    ("гл", Gender::Fem),
    ("част", Gender::Fem),
    ("книг", Gender::Fem),
    ("том", Gender::Masc),
    ("действ", Gender::Neut),
    ("акт", Gender::Masc),
    ("сцен", Gender::Fem),
    ("песн", Gender::Fem),
    ("раздел", Gender::Masc),
    ("приложен", Gender::Neut),
    ("стать", Gender::Fem),
    ("параграф", Gender::Masc),
    ("отделен", Gender::Neut),
    ("век", Gender::Masc),
];

const CENTURY: Noun = Noun {
    sg: ["век", "века", "веку", "веком", "веке"],
    pl: ["веков", "векам", "веками", "веках"],
};

/// `Глава XIV`, `Chapter XIV`, `Part IV`, `XIX в.` — and never the English word
/// `I`, which is why a position word is required and why nothing is expanded on
/// the strength of the letters alone.
fn match_roman(tokens: &[Tok], i: usize, lang: Lang, word: &str) -> Option<(usize, String)> {
    let value = roman_value(word)?;

    // A century names itself after the numeral: `XIX в.`, `XIX веке`.
    if lang == Lang::Ru {
        if let Some((used, said)) = ru_century(tokens, i, value) {
            return Some((used, said));
        }
    }

    let (keyword_at, keyword) = position_before(tokens, i)?;
    match lang {
        Lang::En => EN_POSITIONS
            .iter()
            .any(|position| lower(keyword) == *position)
            .then(|| (1, en_cardinal(value))),
        Lang::Ru => {
            let keyword = lower(keyword);
            // A stem of three letters or more may be matched as a prefix, so
            // `главе` and `веке` count; a shorter one has to be exact, or
            // `гл` would swallow `глаза`.
            let (_, gender) = RU_POSITIONS.iter().find(|(stem, _)| {
                keyword == *stem || (stem.chars().count() >= 3 && keyword.starts_with(stem))
            })?;
            let case = ru_case_after(word_before(tokens, keyword_at), Some(&keyword));
            Some((1, ru_ordinal(value, case, *gender)))
        }
        Lang::Other => None,
    }
}

/// `XIX в.` and `XIX вв.` — the abbreviation is expanded here rather than by the
/// abbreviation table, because only here is the case of the phrase known.
fn ru_century(tokens: &[Tok], i: usize, value: u64) -> Option<(usize, String)> {
    let j = next_index(tokens, i)?;
    let marker = lower(tokens[j].word()?);
    let abbreviated =
        (marker == "в" || marker == "вв") && tokens.get(j + 1).is_some_and(|t| t.is_punct('.'));
    if !abbreviated {
        return marker.starts_with("век").then(|| {
            let case = ru_case_after(word_before(tokens, i), Some(&marker));
            (1, ru_ordinal(value, case, Gender::Masc))
        });
    }
    let case = ru_case_from_prep(word_before(tokens, i));
    let noun = match case {
        Case::Nom | Case::Acc => CENTURY.sg[0],
        Case::Gen => CENTURY.sg[1],
        Case::Dat => CENTURY.sg[2],
        Case::Ins => CENTURY.sg[3],
        Case::Prep => CENTURY.sg[4],
    };
    Some((
        j + 2 - i,
        format!("{} {noun}", ru_ordinal(value, case, Gender::Masc)),
    ))
}

/// Prepositions that take the genitive and only the genitive.
const RU_GENITIVE_PREPS: &[&str] = &[
    "без",
    "для",
    "до",
    "из",
    "из-за",
    "из-под",
    "около",
    "от",
    "у",
    "после",
    "против",
    "кроме",
    "среди",
    "вокруг",
    "свыше",
    "более",
    "менее",
    "выше",
    "ниже",
    "вместо",
    "возле",
    "мимо",
    "начиная",
];

/// Case from the preposition alone, for the phrases where there is no noun to
/// check it against — an abbreviated year or century. `с` is read as the
/// temporal `from`, which takes the genitive, because that is what it is doing
/// in front of a date.
fn ru_case_from_prep(prep: Option<&str>) -> Case {
    let Some(prep) = prep.map(lower) else {
        return Case::Nom;
    };
    match prep.as_str() {
        "в" | "во" | "на" | "о" | "об" | "обо" | "при" | "по" => Case::Prep,
        "к" | "ко" => Case::Dat,
        "с" | "со" => Case::Gen,
        "над" | "под" | "перед" | "между" => Case::Ins,
        other if RU_GENITIVE_PREPS.contains(&other) => Case::Gen,
        _ => Case::Nom,
    }
}

/// The word before a numeral, looking past an abbreviation point as well as
/// spaces, because `vol. II` and `гл. XIV` set the position word with one.
fn position_before(tokens: &[Tok], i: usize) -> Option<(usize, &str)> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        match &tokens[j] {
            Tok::Space(_) => {}
            Tok::Punct(ch) if is_transparent(*ch) || *ch == '.' => {}
            Tok::Word(word) => return Some((j, word)),
            _ => return None,
        }
    }
    None
}

fn word_before_at(tokens: &[Tok], i: usize) -> Option<(usize, &str)> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        match &tokens[j] {
            Tok::Space(_) => {}
            Tok::Punct(ch) if is_transparent(*ch) => {}
            Tok::Word(word) => return Some((j, word)),
            _ => return None,
        }
    }
    None
}

/* ---- Abbreviations ------------------------------------------------------ */

struct Abbrev {
    /// The parts, lowercased, as they are written: `["т", "д"]`.
    words: &'static [&'static str],
    /// What to say. Empty means the reading depends on what follows.
    say: &'static str,
    /// The point after the last part is required. It is required for anything
    /// that is also an ordinary word — `с`, `в`, `no`, `p` — and optional for
    /// the titles a British book sets without one.
    dot: bool,
    /// The point may be ending a sentence as well as the abbreviation, so it is
    /// kept when a capital follows.
    terminal: bool,
    /// Only an abbreviation when a number follows.
    before_number: bool,
    /// Only an abbreviation when it is written in capitals, which is what keeps
    /// `AD` apart from the English word `ad`.
    capitals: bool,
}

const fn abbrev(words: &'static [&'static str], say: &'static str, dot: bool) -> Abbrev {
    Abbrev {
        words,
        say,
        dot,
        terminal: false,
        before_number: false,
        capitals: false,
    }
}

const fn numbered(words: &'static [&'static str], say: &'static str) -> Abbrev {
    Abbrev {
        words,
        say,
        dot: true,
        terminal: false,
        before_number: true,
        capitals: false,
    }
}

const fn terminal(words: &'static [&'static str], say: &'static str) -> Abbrev {
    Abbrev {
        words,
        say,
        dot: true,
        terminal: true,
        before_number: false,
        capitals: false,
    }
}

const fn capitals(words: &'static [&'static str], say: &'static str) -> Abbrev {
    Abbrev {
        words,
        say,
        dot: false,
        terminal: false,
        before_number: false,
        capitals: true,
    }
}

const EN_ABBREV: &[Abbrev] = &[
    abbrev(&["i", "e"], "that is", true),
    abbrev(&["e", "g"], "for example", true),
    terminal(&["et", "al"], "and others"),
    abbrev(&["a", "m"], "a m", true),
    abbrev(&["p", "m"], "p m", true),
    abbrev(&["a", "d"], "anno domini", true),
    abbrev(&["b", "c"], "before Christ", true),
    capitals(&["ad"], "anno domini"),
    capitals(&["bc"], "before Christ"),
    abbrev(&["mr"], "Mister", false),
    abbrev(&["mrs"], "Missus", false),
    abbrev(&["ms"], "Miz", false),
    abbrev(&["dr"], "Doctor", false),
    abbrev(&["st"], "", false),
    abbrev(&["vs"], "versus", false),
    abbrev(&["prof"], "Professor", true),
    abbrev(&["rev"], "Reverend", true),
    abbrev(&["jr"], "Junior", true),
    abbrev(&["sr"], "Senior", true),
    abbrev(&["capt"], "Captain", true),
    abbrev(&["col"], "Colonel", true),
    abbrev(&["gen"], "General", true),
    abbrev(&["sgt"], "Sergeant", true),
    abbrev(&["lt"], "Lieutenant", true),
    abbrev(&["mt"], "Mount", true),
    abbrev(&["ave"], "Avenue", true),
    abbrev(&["cf"], "compare", true),
    abbrev(&["ibid"], "ibid", true),
    abbrev(&["viz"], "namely", true),
    abbrev(&["approx"], "approximately", true),
    abbrev(&["ed"], "edition", true),
    terminal(&["etc"], "et cetera"),
    numbered(&["no"], "number"),
    numbered(&["nos"], "numbers"),
    numbered(&["p"], "page"),
    numbered(&["pp"], "pages"),
    numbered(&["ch"], "chapter"),
    numbered(&["chap"], "chapter"),
    numbered(&["vol"], "volume"),
    numbered(&["fig"], "figure"),
];

const RU_ABBREV: &[Abbrev] = &[
    terminal(&["т", "д"], "так далее"),
    abbrev(&["т", "е"], "то есть", true),
    terminal(&["т", "п"], "тому подобное"),
    abbrev(&["стр"], "страница", true),
    abbrev(&["см"], "смотри", true),
    abbrev(&["ср"], "сравни", true),
    abbrev(&["напр"], "например", true),
    terminal(&["др"], "другие"),
    abbrev(&["г"], "", true),
    abbrev(&["гг"], "годы", true),
    abbrev(&["в"], "век", true),
    abbrev(&["вв"], "века", true),
    abbrev(&["руб"], "рублей", true),
    abbrev(&["коп"], "копеек", true),
    abbrev(&["им"], "имени", true),
    abbrev(&["ул"], "улица", true),
    abbrev(&["акад"], "академик", true),
    abbrev(&["проф"], "профессор", true),
    abbrev(&["тыс"], "тысяч", true),
    abbrev(&["млн"], "миллионов", false),
    abbrev(&["млрд"], "миллиардов", false),
    abbrev(&["обл"], "область", true),
    abbrev(&["гл"], "глава", true),
    abbrev(&["рис"], "рисунок", true),
    abbrev(&["табл"], "таблица", true),
    abbrev(&["прим"], "примечание", true),
    abbrev(&["изд"], "издание", true),
    abbrev(&["пер"], "перевод", true),
    numbered(&["с"], "страница"),
    numbered(&["т"], "том"),
];

/// Read `count` abbreviation parts starting at `i`: words, each optionally
/// followed by a point, separated by at most one run of whitespace.
fn read_parts(tokens: &[Tok], i: usize, count: usize) -> Option<(usize, Vec<String>, bool)> {
    let mut words = Vec::with_capacity(count);
    let mut cursor = i;
    let mut dot = false;
    for step in 0..count {
        words.push(lower(tokens.get(cursor)?.word()?));
        cursor += 1;
        dot = tokens.get(cursor).is_some_and(|t| t.is_punct('.'));
        if dot {
            cursor += 1;
        }
        if step + 1 < count && tokens.get(cursor).is_some_and(Tok::is_space) {
            cursor += 1;
        }
    }
    Some((cursor - i, words, dot))
}

fn first_non_space(tokens: &[Tok], from: usize) -> Option<usize> {
    let mut j = from;
    while j < tokens.len() && tokens[j].is_space() {
        j += 1;
    }
    (j < tokens.len()).then_some(j)
}

fn match_abbrev(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    let table = match lang {
        Lang::En => EN_ABBREV,
        Lang::Ru => RU_ABBREV,
        Lang::Other => return None,
    };
    let original = tokens[i].word()?;
    for count in [2usize, 1] {
        let Some((used, words, dot)) = read_parts(tokens, i, count) else {
            continue;
        };
        for entry in table {
            if entry.words.len() != words.len()
                || !entry
                    .words
                    .iter()
                    .zip(&words)
                    .all(|(a, b)| *a == b.as_str())
                || (entry.dot && !dot)
                || (entry.capitals && !original.chars().all(char::is_uppercase))
            {
                continue;
            }
            let next = first_non_space(tokens, i + used);
            // A roman numeral counts as a number here: `vol. II`, `гл. XIV`.
            let follows_number = next.is_some_and(|k| {
                tokens[k].num().is_some() || tokens[k].word().and_then(roman_value).is_some()
            });
            if entry.before_number && !follows_number {
                continue;
            }
            let say = abbrev_reading(entry, tokens, next);
            if say.is_empty() {
                continue;
            }
            let mut said = match_capitalisation(original, &say);
            let capital_follows = next
                .and_then(|k| tokens[k].word())
                .is_some_and(is_capitalised);
            if entry.terminal && dot && (next.is_none() || capital_follows) {
                said.push('.');
            }
            return Some((used, said));
        }
    }
    None
}

/// The two abbreviations whose reading is decided by what follows: `г.` is a
/// year in `1905 г.` and a city in `г. Москва`, and `St` is a saint before a
/// name and a street after one.
fn abbrev_reading(entry: &Abbrev, tokens: &[Tok], next: Option<usize>) -> String {
    if !entry.say.is_empty() {
        return entry.say.to_string();
    }
    let name_follows = next
        .and_then(|k| tokens[k].word())
        .is_some_and(is_capitalised);
    match entry.words {
        ["г"] => {
            if name_follows {
                "город"
            } else {
                "год"
            }
        }
        ["st"] => {
            if name_follows {
                "Saint"
            } else {
                "Street"
            }
        }
        _ => "",
    }
    .to_string()
}

/* ---- Symbols ------------------------------------------------------------ */

fn match_symbol(tokens: &[Tok], i: usize, lang: Lang, ch: char) -> Option<(usize, String)> {
    let word = |en: &'static str, ru: &'static str| match lang {
        Lang::En => Some(en.to_string()),
        Lang::Ru => Some(ru.to_string()),
        Lang::Other => None,
    };
    match ch {
        '§' => word("section", "параграф").map(|said| (1, said)),
        '№' => word("number", "номер").map(|said| (1, said)),
        '©' => word("copyright", "копирайт").map(|said| (1, said)),
        '×' => {
            let between_numbers = token_before(tokens, i).is_some_and(|t| t.num().is_some())
                && first_non_space(tokens, i + 1).is_some_and(|k| tokens[k].num().is_some());
            if between_numbers {
                word("by", "на").map(|said| (1, said))
            } else {
                word("times", "умножить на").map(|said| (1, said))
            }
        }
        // A dash between clauses is a breath. A comma is the only mark every
        // engine pauses on, so that is what it becomes.
        '\u{2014}' | '\u{2013}' => Some((1, ",".to_string())),
        '-' if tokens.get(i + 1).is_some_and(Tok::is_space)
            && i > 0
            && tokens[i - 1].is_space() =>
        {
            Some((1, ",".to_string()))
        }
        '\u{2026}' => Some((1, ellipsis_mark(tokens, i + 1))),
        '.' if tokens.get(i + 1).is_some_and(|t| t.is_punct('.'))
            && tokens.get(i + 2).is_some_and(|t| t.is_punct('.')) =>
        {
            Some((3, ellipsis_mark(tokens, i + 3)))
        }
        _ => None,
    }
}

/// An ellipsis is a trailing off inside a sentence and a stop at the end of
/// one. The case of the next word says which.
fn ellipsis_mark(tokens: &[Tok], from: usize) -> String {
    match first_non_space(tokens, from).and_then(|k| tokens[k].word()) {
        Some(word) if !is_capitalised(word) => ",".to_string(),
        Some(_) => ".".to_string(),
        None => ".".to_string(),
    }
}

/* ---- Numbers in context ------------------------------------------------- */

/// The noun a numeral counts, looking past a genitive-plural adjective so that
/// `2 больших книги` is read off `книги` and not off `больших`.
fn counted_noun(tokens: &[Tok], i: usize) -> Option<&str> {
    let first_at = next_index(tokens, i)?;
    let first = tokens[first_at].word()?;
    if RU_FUNCTION_WORDS.contains(&lower(first).as_str()) {
        return None;
    }
    let adjective = {
        let lowered = lower(first);
        lowered.chars().count() > 4 && (lowered.ends_with("ых") || lowered.ends_with("их"))
    };
    if adjective {
        if let Some(second) = next_index(tokens, first_at).and_then(|k| tokens[k].word()) {
            return Some(second);
        }
    }
    Some(first)
}

/// A quantity spanning tokens `start..=end`: the preposition in front of it and
/// the noun after it are what decide the Russian ending.
fn say_quantity(tokens: &[Tok], start: usize, end: usize, value: &Value, lang: Lang) -> String {
    match lang {
        Lang::Ru => {
            let noun = counted_noun(tokens, end);
            let case = ru_case_after(word_before(tokens, start), noun);
            let gender = ru_gender_of_counted(value.as_int().unwrap_or(0), noun);
            say_value(value, lang, case, gender)
        }
        _ => say_value(value, lang, Case::Nom, Gender::Masc),
    }
}

/// The Russian ordinal a numeral takes from the position word in front of it —
/// `Глава 1` is `глава первая` — or from the century noun behind it.
fn ru_position_ordinal(tokens: &[Tok], i: usize, value: u64) -> Option<String> {
    if let Some((keyword_at, keyword)) = position_before(tokens, i) {
        let keyword = lower(keyword);
        if let Some((_, gender)) = RU_POSITIONS.iter().find(|(stem, _)| {
            keyword == *stem || (stem.chars().count() >= 3 && keyword.starts_with(stem))
        }) {
            let case = ru_case_after(word_before(tokens, keyword_at), Some(&keyword));
            return Some(ru_ordinal(value, case, *gender));
        }
    }
    // `20 век`, `в 20 веке`. Only the unambiguously singular forms count:
    // `5 веков` is five centuries, not the fifth of them.
    let noun = lower(next_index(tokens, i).and_then(|k| tokens[k].word())?);
    matches!(noun.as_str(), "век" | "веке" | "веком").then(|| {
        let case = ru_case_after(word_before(tokens, i), Some(&noun));
        ru_ordinal(value, case, Gender::Masc)
    })
}

fn match_position_number(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang != Lang::Ru {
        return None;
    }
    let digits = tokens[i].num()?;
    if digits.contains(['.', ',']) {
        return None;
    }
    let value = digits.parse::<u64>().ok()?;
    ru_position_ordinal(tokens, i, value).map(|said| (1, said))
}

fn match_plain_number(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let value = parse_number(tokens[i].num()?, lang)?;
    Some((1, say_quantity(tokens, i, i, &value, lang)))
}

/// `1 000 000`. A thousands group written with a space is the Russian
/// convention and turns up in English books too. Only exact groups of three
/// joined by a single space count, so a column of figures is never added up.
fn match_grouped_number(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let head = tokens[i].num()?;
    if head.contains(['.', ',']) || head.chars().count() > 3 {
        return None;
    }
    let mut digits = head.to_string();
    let mut end = i;
    loop {
        let gap = match tokens.get(end + 1) {
            Some(Tok::Space(space)) if matches!(space.as_str(), " " | "\u{a0}" | "\u{202f}") => {
                end + 1
            }
            _ => break,
        };
        let Some(group) = tokens.get(gap + 1).and_then(Tok::num) else {
            break;
        };
        if group.chars().count() != 3 || group.contains(['.', ',']) {
            break;
        }
        digits.push_str(group);
        end = gap + 1;
    }
    if end == i {
        return None;
    }
    let value = Value::Int(digits.parse::<u64>().ok()?);
    Some((end - i + 1, say_quantity(tokens, i, end, &value, lang)))
}

/// `1-й`, `21-го`, `1st`, `21st`. The Russian ending is the evidence for case
/// and gender; the English one carries neither and needs none.
fn match_ordinal_suffix(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    let n = tokens[i].num()?.parse::<u64>().ok()?;
    match lang {
        Lang::En => {
            let suffix = lower(tokens.get(i + 1)?.word()?);
            if suffix == "s" && tokens[i].num()?.chars().count() == 4 && n.is_multiple_of(10) {
                return Some((2, en_decade(n)));
            }
            matches!(suffix.as_str(), "st" | "nd" | "rd" | "th").then(|| (2, en_ordinal(n)))
        }
        Lang::Ru => {
            if !tokens.get(i + 1)?.is_punct('-') {
                return None;
            }
            let ending = lower(tokens.get(i + 2)?.word()?);
            // A four-figure round number with a plural ending is a decade:
            // `1920-е` is `двадцатые`, not `двадцатое`.
            let decade = tokens[i].num()?.chars().count() == 4
                && n.is_multiple_of(10)
                && (1000..=2199).contains(&n);
            if decade {
                match ending.as_str() {
                    "е" | "ые" => return Some((3, ru_ordinal_plural(n, Case::Nom))),
                    "х" | "ых" => return Some((3, ru_ordinal_plural(n, Case::Gen))),
                    _ => {}
                }
            }
            let (case, gender) = match ending.as_str() {
                "й" => (Case::Nom, Gender::Masc),
                "я" | "ая" => (Case::Nom, Gender::Fem),
                "е" | "ое" => (Case::Nom, Gender::Neut),
                "го" | "ого" => (Case::Gen, Gender::Masc),
                "му" | "ому" => (Case::Dat, Gender::Masc),
                "м" | "ом" => (Case::Prep, Gender::Masc),
                "ым" => (Case::Ins, Gender::Masc),
                "ой" => (Case::Gen, Gender::Fem),
                "ую" => (Case::Acc, Gender::Fem),
                _ => return None,
            };
            Some((3, ru_ordinal(n, case, gender)))
        }
        Lang::Other => None,
    }
}

fn match_percent(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let value = parse_number(tokens[i].num()?, lang)?;
    let mark = first_non_space(tokens, i + 1).filter(|k| tokens[*k].is_punct('%'))?;
    let used = mark - i + 1;
    let said = match lang {
        Lang::Ru => {
            let case = ru_case_after(word_before(tokens, i), None);
            let noun = match value.as_int() {
                Some(n) => ru_counted(n, &PERCENT, case),
                // A fraction of a percent counts a genitive singular:
                // `три целых пять десятых процента`.
                None => PERCENT.sg[1],
            };
            format!("{} {noun}", say_value(&value, lang, case, Gender::Masc))
        }
        _ => format!(
            "{} percent",
            say_value(&value, lang, Case::Nom, Gender::Masc)
        ),
    };
    Some((used, said))
}

/* ---- Currency ----------------------------------------------------------- */

struct Currency {
    en: (&'static str, &'static str),
    en_sub: (&'static str, &'static str),
    ru: &'static Noun,
    ru_gender: Gender,
    ru_sub: &'static Noun,
    ru_sub_gender: Gender,
}

const DOLLARS: Currency = Currency {
    en: ("dollar", "dollars"),
    en_sub: ("cent", "cents"),
    ru: &DOLLAR,
    ru_gender: Gender::Masc,
    ru_sub: &CENT,
    ru_sub_gender: Gender::Masc,
};
const POUNDS: Currency = Currency {
    en: ("pound", "pounds"),
    en_sub: ("penny", "pence"),
    ru: &POUND,
    ru_gender: Gender::Masc,
    ru_sub: &PENNY,
    ru_sub_gender: Gender::Masc,
};
const EUROS: Currency = Currency {
    en: ("euro", "euros"),
    en_sub: ("cent", "cents"),
    ru: &EURO,
    ru_gender: Gender::Masc,
    ru_sub: &CENT,
    ru_sub_gender: Gender::Masc,
};
const ROUBLES: Currency = Currency {
    en: ("rouble", "roubles"),
    en_sub: ("copeck", "copecks"),
    ru: &RUBLE,
    ru_gender: Gender::Masc,
    ru_sub: &KOPECK,
    ru_sub_gender: Gender::Fem,
};
const YENS: Currency = Currency {
    en: ("yen", "yen"),
    en_sub: ("sen", "sen"),
    ru: &YEN,
    ru_gender: Gender::Fem,
    ru_sub: &YEN,
    ru_sub_gender: Gender::Fem,
};

fn currency_of(ch: char) -> Option<&'static Currency> {
    match ch {
        '$' => Some(&DOLLARS),
        '\u{A3}' => Some(&POUNDS),
        '\u{20AC}' => Some(&EUROS),
        '\u{20BD}' => Some(&ROUBLES),
        '\u{A5}' => Some(&YENS),
        _ => None,
    }
}

/// The Russian unit written after the number, as a word: `5 руб.`, `20 коп.`
fn currency_word(word: &str) -> Option<(&'static Currency, bool)> {
    match lower(word).as_str() {
        "руб" | "рубль" | "рубля" | "рублей" => Some((&ROUBLES, false)),
        "коп" | "копейка" | "копейки" | "копеек" => Some((&ROUBLES, true)),
        "долл" => Some((&DOLLARS, false)),
        _ => None,
    }
}

/// Say an amount. English puts the unit after the number and so does Russian;
/// what differs is where the *symbol* is written, which is what the two
/// matchers are for.
fn say_money(value: &Value, currency: &Currency, sub: bool, lang: Lang, case: Case) -> String {
    let (unit_sg, unit_pl) = if sub { currency.en_sub } else { currency.en };
    let noun = if sub { currency.ru_sub } else { currency.ru };
    let gender = if sub {
        currency.ru_sub_gender
    } else {
        currency.ru_gender
    };
    match (lang, value) {
        (Lang::Ru, Value::Int(n)) => format!(
            "{} {}",
            ru_cardinal(*n, case, gender),
            ru_counted(*n, noun, case)
        ),
        (Lang::Ru, Value::Dec(whole, frac)) if frac.chars().count() == 2 => {
            let cents = frac.parse::<u64>().unwrap_or(0);
            format!(
                "{} {} {} {}",
                ru_cardinal(*whole, case, gender),
                ru_counted(*whole, noun, case),
                ru_cardinal(cents, case, currency.ru_sub_gender),
                ru_counted(cents, currency.ru_sub, case)
            )
        }
        (Lang::Ru, value) => format!(
            "{} {}",
            say_value(value, lang, case, gender),
            ru_counted(0, noun, case)
        ),
        (_, Value::Int(n)) => format!(
            "{} {}",
            en_cardinal(*n),
            if *n == 1 { unit_sg } else { unit_pl }
        ),
        (_, Value::Dec(whole, frac)) if frac.chars().count() == 2 => {
            let cents = frac.parse::<u64>().unwrap_or(0);
            let (sub_sg, sub_pl) = currency.en_sub;
            format!(
                "{} {} and {} {}",
                en_cardinal(*whole),
                if *whole == 1 { unit_sg } else { unit_pl },
                en_cardinal(cents),
                if cents == 1 { sub_sg } else { sub_pl }
            )
        }
        (_, value) => format!("{} {unit_pl}", say_value(value, lang, case, gender)),
    }
}

/// `$5`, `£3.50` — the symbol leads and the words follow it.
fn match_currency_before(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let Tok::Punct(ch) = tokens[i] else {
        return None;
    };
    let currency = currency_of(ch)?;
    let at = first_non_space(tokens, i + 1)?;
    let value = parse_number(tokens[at].num()?, lang)?;
    let case = ru_case_after(word_before(tokens, i), None);
    Some((at - i + 1, say_money(&value, currency, false, lang, case)))
}

/// `5 руб.`, `20 ₽` — the number leads and the unit follows it.
fn match_currency_after(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let value = parse_number(tokens[i].num()?, lang)?;
    let at = first_non_space(tokens, i + 1)?;
    let (currency, sub, used) = match &tokens[at] {
        Tok::Punct(ch) => (currency_of(*ch)?, false, at - i + 1),
        Tok::Word(word) => {
            let (currency, sub) = currency_word(word)?;
            let dot = tokens.get(at + 1).is_some_and(|t| t.is_punct('.'));
            (currency, sub, at - i + 1 + usize::from(dot))
        }
        _ => return None,
    };
    let case = ru_case_after(word_before(tokens, i), None);
    Some((used, say_money(&value, currency, sub, lang, case)))
}

/* ---- Ranges, years, times, dates ---------------------------------------- */

fn is_dash(token: &Tok) -> bool {
    matches!(token, Tok::Punct('-' | '\u{2013}' | '\u{2014}'))
}

/// `1914–18`, `с. 12–15`. The abbreviated end of a year range is completed
/// from the start, which is the only way `1914–18` reads as a pair of years.
fn match_range(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let from = tokens[i].num()?.parse::<u64>().ok()?;
    if !is_dash(tokens.get(i + 1)?) {
        return None;
    }
    let second = tokens.get(i + 2)?.num()?;
    let mut to = second.parse::<u64>().ok()?;
    let years = (1000..=2999).contains(&from)
        && (second.chars().count() == 4 || second.chars().count() == 2);
    if years && second.chars().count() == 2 {
        to += from / 100 * 100;
    }
    if to < from {
        return None;
    }
    let said = match (lang, years) {
        (Lang::Ru, true) => format!(
            "с {} по {}",
            ru_ordinal(from, Case::Gen, Gender::Masc),
            ru_ordinal(to, Case::Acc, Gender::Masc)
        ),
        (Lang::Ru, false) => format!(
            "от {} до {}",
            ru_cardinal(from, Case::Gen, Gender::Masc),
            ru_cardinal(to, Case::Gen, Gender::Masc)
        ),
        (_, true) => format!("{} to {}", en_year(from), en_year(to)),
        (_, false) => format!("{} to {}", en_cardinal(from), en_cardinal(to)),
    };
    Some((3, said))
}

/// The nouns that mark a Russian year, written out or abbreviated.
fn ru_year_noun_case(word: &str) -> Option<Case> {
    match word {
        "год" => Some(Case::Nom),
        "года" => Some(Case::Gen),
        "году" => Some(Case::Prep),
        "годом" => Some(Case::Ins),
        _ => None,
    }
}

fn match_year(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    let digits = tokens[i].num()?;
    if digits.chars().count() != 4 {
        return None;
    }
    let year = digits.parse::<u64>().ok()?;
    match lang {
        Lang::En => {
            // English typography settles this by itself: a quantity of that
            // size is written `1,905` and a year is written `1905`. The
            // separator is the evidence, so a bare four-figure number is a
            // year and a grouped one never is.
            if !(1000..=2999).contains(&year) || digits.contains(['.', ',']) {
                return None;
            }
            Some((1, en_year(year)))
        }
        Lang::Ru => {
            if !(1000..=2199).contains(&year) {
                return None;
            }
            let at = first_non_space(tokens, i + 1);
            let noun = at.and_then(|k| tokens[k].word()).map(lower);
            if let (Some(k), Some(noun)) = (at, noun.as_deref()) {
                if let Some(case) = ru_year_noun_case(noun) {
                    return Some((
                        k + 1 - i,
                        format!("{} {noun}", ru_ordinal(year, case, Gender::Masc)),
                    ));
                }
                if noun == "г" && tokens.get(k + 1).is_some_and(|t| t.is_punct('.')) {
                    let case = ru_case_from_prep(word_before(tokens, i));
                    let written = match case {
                        Case::Gen => YEAR.sg[1],
                        Case::Dat => YEAR.sg[2],
                        Case::Ins => YEAR.sg[3],
                        Case::Prep => YEAR.sg[4],
                        _ => YEAR.sg[0],
                    };
                    return Some((
                        k + 2 - i,
                        format!("{} {written}", ru_ordinal(year, case, Gender::Masc)),
                    ));
                }
            }
            // A year with no noun after it is only a year when a preposition
            // says so and nothing is being counted: `в 1905, когда…`. Anything
            // followed by a word is a quantity — `около 2000 книг` — and is
            // left to the cardinal.
            let prep = word_before(tokens, i).map(lower);
            // `с 1941 по 1945 год`: the pair of prepositions is the whole
            // evidence, and the first year of the pair is genitive.
            if matches!(prep.as_deref(), Some("с") | Some("со")) && noun.as_deref() == Some("по")
            {
                return Some((1, ru_ordinal(year, Case::Gen, Gender::Masc)));
            }
            let bare = at.is_none_or(|k| tokens[k].word().is_none());
            let marked = matches!(prep.as_deref(), Some("в") | Some("во"));
            (bare && marked).then(|| (1, ru_ordinal(year, Case::Prep, Gender::Masc)))
        }
        Lang::Other => None,
    }
}

/// `3:45`, `15:00`. Two digits after the colon, an hour that could be one.
fn match_time(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let hour = tokens[i].num()?.parse::<u64>().ok()?;
    if hour > 23 || tokens[i].num()?.chars().count() > 2 || !tokens.get(i + 1)?.is_punct(':') {
        return None;
    }
    let minute_text = tokens.get(i + 2)?.num()?;
    if minute_text.chars().count() != 2 {
        return None;
    }
    let minute = minute_text.parse::<u64>().ok()?;
    if minute > 59 {
        return None;
    }
    let said = match lang {
        Lang::Ru => {
            if minute == 0 {
                format!(
                    "{} {}",
                    ru_cardinal(hour, Case::Nom, Gender::Masc),
                    ru_counted(hour, &HOUR, Case::Nom)
                )
            } else if minute < 10 {
                format!(
                    "{} ноль {}",
                    ru_cardinal(hour, Case::Nom, Gender::Masc),
                    ru_cardinal(minute, Case::Nom, Gender::Fem)
                )
            } else {
                format!(
                    "{} {}",
                    ru_cardinal(hour, Case::Nom, Gender::Masc),
                    ru_cardinal(minute, Case::Nom, Gender::Fem)
                )
            }
        }
        _ => {
            if minute == 0 {
                format!("{} o'clock", en_cardinal(hour))
            } else if minute < 10 {
                format!("{} oh {}", en_cardinal(hour), en_cardinal(minute))
            } else {
                format!("{} {}", en_cardinal(hour), en_under_hundred(minute))
            }
        }
    };
    Some((3, said))
}

const RU_MONTHS: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

const EN_MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn month_index(word: &str, lang: Lang) -> Option<usize> {
    let word = lower(word);
    match lang {
        Lang::Ru => RU_MONTHS.iter().position(|month| *month == word),
        _ => EN_MONTHS.iter().position(|month| {
            *month == word || (word.chars().count() >= 3 && month.starts_with(&word))
        }),
    }
}

/// `3 марта 1927 г.`, `3 March 1927`.
fn match_day_first_date(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let day = tokens[i].num()?.parse::<u64>().ok()?;
    if !(1..=31).contains(&day) || !tokens.get(i + 1)?.is_space() {
        return None;
    }
    let month_at = i + 2;
    let month_word = tokens.get(month_at)?.word()?;
    let month = month_index(month_word, lang)?;
    let (year, end) = read_trailing_year(tokens, month_at, lang);
    let said = match lang {
        Lang::Ru => {
            let case = match ru_case_from_prep(word_before(tokens, i)) {
                Case::Gen => Case::Gen,
                _ => Case::Nom,
            };
            let head = format!(
                "{} {}",
                ru_ordinal(day, case, Gender::Neut),
                RU_MONTHS[month]
            );
            match year {
                Some(year) => format!("{head} {} года", ru_ordinal(year, Case::Gen, Gender::Masc)),
                None => head,
            }
        }
        _ => {
            let head = format!(
                "the {} of {}",
                en_ordinal(day),
                match_capitalisation(month_word, EN_MONTHS[month])
            );
            match year {
                Some(year) => format!("{head}, {}", en_year(year)),
                None => head,
            }
        }
    };
    Some((end - i + 1, said))
}

/// The year and its noun after a date, if there is one. Returns the index of
/// the last token it covers.
fn read_trailing_year(tokens: &[Tok], month_at: usize, lang: Lang) -> (Option<u64>, usize) {
    let Some(at) = first_non_space(tokens, month_at + 1) else {
        return (None, month_at);
    };
    let Some(digits) = tokens[at].num() else {
        return (None, month_at);
    };
    if digits.chars().count() != 4 {
        return (None, month_at);
    }
    let Ok(year) = digits.parse::<u64>() else {
        return (None, month_at);
    };
    if lang != Lang::Ru {
        return (Some(year), at);
    }
    // `г.` or `года` after the figures belongs to the date.
    match first_non_space(tokens, at + 1).and_then(|k| tokens[k].word().map(|w| (k, lower(w)))) {
        Some((k, word)) if word == "года" => (Some(year), k),
        Some((k, word)) if word == "г" && tokens.get(k + 1).is_some_and(|t| t.is_punct('.')) => {
            (Some(year), k + 1)
        }
        _ => (Some(year), at),
    }
}

/// `March 3, 1927` — English only; Russian does not set a date this way.
fn match_month_first_date(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang != Lang::En {
        return None;
    }
    let month_word = tokens[i].word()?;
    let month = month_index(month_word, lang)?;
    if !tokens.get(i + 1)?.is_space() {
        return None;
    }
    let day_at = i + 2;
    let day_text = tokens.get(day_at)?.num()?;
    let day = day_text.parse::<u64>().ok()?;
    if !(1..=31).contains(&day) || day_text.chars().count() > 2 {
        return None;
    }
    let head = format!(
        "{} {}",
        match_capitalisation(month_word, EN_MONTHS[month]),
        en_ordinal(day)
    );
    // A comma and a four-figure number complete the date.
    let with_year = tokens
        .get(day_at + 1)
        .is_some_and(|t| t.is_punct(','))
        .then(|| first_non_space(tokens, day_at + 2))
        .flatten()
        .and_then(|k| Some((k, tokens[k].num()?)))
        .filter(|(_, digits)| digits.chars().count() == 4)
        .and_then(|(k, digits)| Some((k, digits.parse::<u64>().ok()?)));

    match with_year {
        Some((k, year)) => Some((k - i + 1, format!("{head}, {}", en_year(year)))),
        None => Some((day_at - i + 1, head)),
    }
}

/// `1927-03-03`: unambiguous, so it can be read as a date. A slashed date
/// cannot — `03/04/1927` is two different days in the two conventions — and is
/// left alone rather than guessed at.
fn match_iso_date(tokens: &[Tok], i: usize, lang: Lang) -> Option<(usize, String)> {
    if lang == Lang::Other {
        return None;
    }
    let year_text = tokens[i].num()?;
    if year_text.chars().count() != 4 || !tokens.get(i + 1)?.is_punct('-') {
        return None;
    }
    let month_text = tokens.get(i + 2)?.num()?;
    if month_text.chars().count() != 2 || !tokens.get(i + 3)?.is_punct('-') {
        return None;
    }
    let day_text = tokens.get(i + 4)?.num()?;
    if day_text.chars().count() != 2 {
        return None;
    }
    let year = year_text.parse::<u64>().ok()?;
    let month = month_text.parse::<usize>().ok()?;
    let day = day_text.parse::<u64>().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let said = match lang {
        Lang::Ru => format!(
            "{} {} {} года",
            ru_ordinal(day, Case::Nom, Gender::Neut),
            RU_MONTHS[month - 1],
            ru_ordinal(year, Case::Gen, Gender::Masc)
        ),
        _ => format!(
            "the {} of {}, {}",
            en_ordinal(day),
            match_capitalisation("M", EN_MONTHS[month - 1]),
            en_year(year)
        ),
    };
    Some((5, said))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every table below is a list of pairs, read as a proof: on the left what
    /// a book prints, on the right what a voice must say.
    fn check(pairs: &[(&str, &str)], lang: &str) {
        for (written, spoken) in pairs {
            assert_eq!(
                speakable(written, lang),
                *spoken,
                "\n  {lang}: {written}\n  expected: {spoken}\n  got:      {}",
                speakable(written, lang)
            );
        }
    }

    /* ---- Russian: the numeral agrees with the noun the author wrote ---- */

    #[test]
    fn russian_numerals_take_the_gender_of_what_they_count() {
        check(
            &[
                ("1 книга", "одна книга"),
                ("2 книги", "две книги"),
                ("3 книги", "три книги"),
                ("5 книг", "пять книг"),
                ("21 книга", "двадцать одна книга"),
                ("22 книги", "двадцать две книги"),
                ("25 книг", "двадцать пять книг"),
                ("101 книга", "сто одна книга"),
                ("111 книг", "сто одиннадцать книг"),
                ("1 час", "один час"),
                ("2 часа", "два часа"),
                ("2 дня", "два дня"),
                ("2 окна", "два окна"),
                ("22 окна", "двадцать два окна"),
                ("1 ночь", "одна ночь"),
                ("2 ночи", "две ночи"),
                ("21 ночь", "двадцать одна ночь"),
                ("0 книг", "ноль книг"),
                ("2 больших книги", "две больших книги"),
            ],
            "ru",
        );
    }

    #[test]
    fn a_preposition_declines_the_russian_numeral() {
        check(
            &[
                ("в 5 книгах", "в пяти книгах"),
                ("с 2 книгами", "с двумя книгами"),
                ("до 3 книг", "до трёх книг"),
                ("к 4 книгам", "к четырём книгам"),
                ("около 2000", "около двух тысяч"),
                ("от 50 страниц", "от пятидесяти страниц"),
                ("с 200 рублями", "с двумястами рублями"),
            ],
            "ru",
        );
    }

    /// Where the preposition does not settle the case, the nominative is taken
    /// and nothing is invented. `в 5 часов` is accusative and reads exactly as
    /// the nominative does, which is why this is safe.
    #[test]
    fn an_unsettled_case_falls_back_to_the_nominative() {
        check(
            &[
                ("в 5 часов", "в пять часов"),
                ("на 50 страниц", "на пятьдесят страниц"),
                ("он прочитал 2 книги", "он прочитал две книги"),
            ],
            "ru",
        );
    }

    #[test]
    fn russian_scale_words_are_counted_too() {
        check(
            &[
                ("1000 книг", "тысяча книг"),
                ("2000 книг", "две тысячи книг"),
                ("5000 книг", "пять тысяч книг"),
                ("1 000 000 книг", "один миллион книг"),
                ("10 000 000", "десять миллионов"),
                ("5 000 книг", "пять тысяч книг"),
            ],
            "ru",
        );
    }

    /* ---- Years, dates, times ---- */

    #[test]
    fn a_russian_year_is_an_ordinal_and_declines() {
        check(
            &[
                ("1905 г.", "тысяча девятьсот пятый год"),
                ("в 1905 году", "в тысяча девятьсот пятом году"),
                ("в 1905 г.", "в тысяча девятьсот пятом году"),
                ("с 1905 г.", "с тысяча девятьсот пятого года"),
                ("в 2015 году", "в две тысячи пятнадцатом году"),
                ("2000 год", "двухтысячный год"),
                ("в 1905", "в тысяча девятьсот пятом"),
                (
                    "с 1941 по 1945 год",
                    "с тысяча девятьсот сорок первого по тысяча девятьсот сорок пятый год",
                ),
                (
                    "1914–18",
                    "с тысяча девятьсот четырнадцатого по тысяча девятьсот восемнадцатый",
                ),
                ("в 1920-е годы", "в тысяча девятьсот двадцатые годы"),
                ("1920-х годов", "тысяча девятьсот двадцатых годов"),
                ("в 20 веке", "в двадцатом веке"),
                ("XIX в.", "девятнадцатый век"),
                ("в XIX в.", "в девятнадцатом веке"),
            ],
            "ru",
        );
    }

    #[test]
    fn an_english_year_is_not_a_cardinal() {
        check(
            &[
                ("1905", "nineteen oh five"),
                ("in 1905", "in nineteen oh five"),
                ("1914", "nineteen fourteen"),
                ("1066", "ten sixty-six"),
                ("1900", "nineteen hundred"),
                ("2000", "two thousand"),
                ("2005", "two thousand five"),
                ("2015", "twenty fifteen"),
                ("1914–18", "nineteen fourteen to nineteen eighteen"),
                ("the 1920s", "the nineteen twenties"),
                ("1900s", "nineteen hundreds"),
                ("55 BC", "fifty-five before Christ"),
                ("1905 AD", "nineteen oh five anno domini"),
            ],
            "en",
        );
    }

    /// The thousands separator is the whole difference: a book writes a
    /// quantity as `1,905` and a year as `1905`.
    #[test]
    fn a_grouped_english_number_is_a_quantity_not_a_year() {
        check(
            &[
                ("1,905 men", "one thousand nine hundred and five men"),
                ("2,500 men", "two thousand five hundred men"),
                ("1,000", "one thousand"),
            ],
            "en",
        );
    }

    #[test]
    fn dates_are_read_in_the_convention_they_are_written_in() {
        check(
            &[
                (
                    "3 марта 1927 года",
                    "третье марта тысяча девятьсот двадцать седьмого года",
                ),
                ("31 декабря", "тридцать первое декабря"),
                ("1 января 2000 года", "первое января двухтысячного года"),
                (
                    "1927-03-03",
                    "третье марта тысяча девятьсот двадцать седьмого года",
                ),
            ],
            "ru",
        );
        check(
            &[
                ("March 3, 1927", "March third, nineteen twenty-seven"),
                ("3 March 1927", "the third of March, nineteen twenty-seven"),
                ("1927-03-03", "the third of March, nineteen twenty-seven"),
                ("March 3", "March third"),
            ],
            "en",
        );
    }

    #[test]
    fn times_are_read_as_the_clock_is_read() {
        check(
            &[
                ("15:45", "пятнадцать сорок пять"),
                ("в 15:00", "в пятнадцать часов"),
                ("12:05", "двенадцать ноль пять"),
                ("в 1:00", "в один час"),
            ],
            "ru",
        );
        check(
            &[
                ("3:45", "three forty-five"),
                ("3:00", "three o'clock"),
                ("3:05", "three oh five"),
                ("at 8:30 a.m.", "at eight thirty a m"),
            ],
            "en",
        );
    }

    /* ---- Decimals, percentages, money ---- */

    #[test]
    fn decimals_are_read_in_the_language_of_the_passage() {
        check(
            &[
                ("3,14", "три целых четырнадцать сотых"),
                ("0,5", "ноль целых пять десятых"),
                ("1,5", "одна целая пять десятых"),
                ("2,25", "две целых двадцать пять сотых"),
            ],
            "ru",
        );
        check(
            &[("3.14", "three point one four"), ("0.5", "zero point five")],
            "en",
        );
    }

    #[test]
    fn percentages_agree_like_any_other_count() {
        check(
            &[
                ("1%", "один процент"),
                ("2%", "два процента"),
                ("50%", "пятьдесят процентов"),
                ("на 50%", "на пятьдесят процентов"),
                ("3,5%", "три целых пять десятых процента"),
            ],
            "ru",
        );
        check(
            &[
                ("50%", "fifty percent"),
                ("3.5%", "three point five percent"),
            ],
            "en",
        );
    }

    /// The symbol leads in English and the unit follows in Russian, and the
    /// spoken order is the same in both: the number, then the unit.
    #[test]
    fn money_puts_the_unit_after_the_number_in_both_languages() {
        check(
            &[
                ("$5", "five dollars"),
                ("$1", "one dollar"),
                ("$1.50", "one dollar and fifty cents"),
                ("£3", "three pounds"),
                ("£3.50", "three pounds and fifty pence"),
                ("€10", "ten euros"),
            ],
            "en",
        );
        check(
            &[
                ("5 руб.", "пять рублей"),
                ("1 руб.", "один рубль"),
                ("2 руб.", "два рубля"),
                ("20 коп.", "двадцать копеек"),
                ("21 коп.", "двадцать одна копейка"),
                ("$5", "пять долларов"),
                ("100 рублей", "сто рублей"),
            ],
            "ru",
        );
    }

    /* ---- Roman numerals ---- */

    #[test]
    fn a_roman_numeral_in_a_chapter_position_is_a_number() {
        check(
            &[
                ("Глава XIV", "Глава четырнадцатая"),
                ("Часть IV", "Часть четвёртая"),
                ("Том III", "Том третий"),
                ("в главе XIV", "в главе четырнадцатой"),
                ("гл. XIV", "глава четырнадцатая"),
                ("Глава 1", "Глава первая"),
                ("Действие II", "Действие второе"),
            ],
            "ru",
        );
        check(
            &[
                ("Chapter XIV", "Chapter fourteen"),
                ("Part IV", "Part four"),
                ("Chapter I", "Chapter one"),
                ("Ch. XIV", "Chapter fourteen"),
                ("Vol. IV", "Volume four"),
                ("Book XI", "Book eleven"),
            ],
            "en",
        );
    }

    /// The trap. `I` is the English first person far more often than it is a
    /// number, and nothing outside a chapter position is expanded.
    #[test]
    fn the_english_word_i_is_never_a_roman_numeral() {
        check(
            &[
                ("I said", "I said"),
                ("I. Introduction", "I. Introduction"),
                ("Nor do I. Later, I left.", "Nor do I. Later, I left."),
                ("a mix of things", "a mix of things"),
                ("DID he", "DID he"),
                ("I am I", "I am I"),
            ],
            "en",
        );
    }

    #[test]
    fn roman_numerals_are_only_the_canonical_forms() {
        assert_eq!(roman_value("XIV"), Some(14));
        assert_eq!(roman_value("MCMLXVII"), Some(1967));
        assert_eq!(roman_value("I"), Some(1));
        assert_eq!(roman_value("IIII"), None);
        assert_eq!(roman_value("DID"), None);
        assert_eq!(roman_value("xiv"), None);
        assert_eq!(roman_value(""), None);
        assert_eq!(roman_value("MMMM"), None);
    }

    /* ---- Abbreviations ---- */

    #[test]
    fn russian_abbreviations_are_expanded_in_russian() {
        check(
            &[
                ("с. 12", "страница двенадцать"),
                ("стр. 12", "страница двенадцать"),
                ("и т. д.", "и так далее."),
                ("и т. д. Далее", "и так далее. Далее"),
                ("т. е.", "то есть"),
                ("и т. п.", "и тому подобное."),
                ("см. с. 45", "смотри страница сорок пять"),
                ("г. Москва", "город Москва"),
                ("напр. так", "например так"),
                ("5 тыс. книг", "пять тысяч книг"),
            ],
            "ru",
        );
    }

    /// `в` and `с` are prepositions before they are abbreviations, so the point
    /// is required and a bare one is never touched.
    #[test]
    fn a_russian_preposition_is_not_an_abbreviation() {
        check(
            &[
                ("в книге", "в книге"),
                ("с книгой", "с книгой"),
                ("в 5 книгах", "в пяти книгах"),
                ("с 2 книгами", "с двумя книгами"),
            ],
            "ru",
        );
    }

    #[test]
    fn english_abbreviations_are_expanded_in_english() {
        check(
            &[
                ("Mr. Smith", "Mister Smith"),
                ("Mrs Dalloway", "Missus Dalloway"),
                ("Dr. Watson", "Doctor Watson"),
                ("St. Petersburg", "Saint Petersburg"),
                ("St Paul's", "Saint Paul's"),
                ("Baker St.", "Baker Street"),
                ("etc.", "et cetera."),
                ("i.e.", "that is"),
                ("e.g.", "for example"),
                ("vs.", "versus"),
                ("cf. p. 12", "compare page twelve"),
                ("ibid.", "ibid"),
                ("et al.", "and others."),
                ("No. 5", "Number five"),
                ("pp. 12", "pages twelve"),
            ],
            "en",
        );
    }

    /// `No.` before a figure is a number; `No,` at the head of a sentence is a
    /// refusal, and `p` is a letter.
    #[test]
    fn an_abbreviation_needs_its_context() {
        check(
            &[
                ("No, he said", "No, he said"),
                ("no more", "no more"),
                ("a p and a q", "a p and a q"),
            ],
            "en",
        );
    }

    /* ---- Initials ---- */

    #[test]
    fn initials_are_read_as_letters() {
        check(
            &[
                ("Л. Н. Толстой", "эль эн Толстой"),
                ("А. С. Пушкин", "а эс Пушкин"),
                ("Ф. М. Достоевский", "эф эм Достоевский"),
            ],
            "ru",
        );
        check(
            &[
                ("H. G. Wells", "aitch gee Wells"),
                ("I. B. Singer", "eye bee Singer"),
                ("T. S. Eliot", "tee ess Eliot"),
            ],
            "en",
        );
    }

    /* ---- Symbols ---- */

    #[test]
    fn symbols_in_running_text_become_words() {
        check(
            &[
                ("§ 4", "параграф четыре"),
                ("№ 7", "номер семь"),
                ("© 2020", "копирайт две тысячи двадцать"),
                ("3 × 4", "три на четыре"),
            ],
            "ru",
        );
        check(
            &[
                ("§ 4", "section four"),
                ("№ 7", "number seven"),
                ("3 × 4", "three by four"),
            ],
            "en",
        );
    }

    /// A dash and an ellipsis are pauses on the page. A comma is the only mark
    /// every engine breathes for, so that is what they become — except at the
    /// end of a sentence, where the ellipsis is a stop.
    #[test]
    fn dashes_and_ellipses_become_pauses() {
        check(
            &[
                ("he said — yes", "he said, yes"),
                ("she paused… then", "she paused, then"),
                ("she paused… Then", "she paused. Then"),
                ("she paused...", "she paused."),
                ("a - b", "a, b"),
            ],
            "en",
        );
        check(&[("он сказал — да", "он сказал, да")], "ru");
    }

    /* ---- The plain numbers themselves ---- */

    #[test]
    fn russian_cardinals_decline() {
        assert_eq!(ru_cardinal(0, Case::Nom, Gender::Masc), "ноль");
        assert_eq!(ru_cardinal(21, Case::Nom, Gender::Fem), "двадцать одна");
        assert_eq!(ru_cardinal(40, Case::Ins, Gender::Masc), "сорока");
        assert_eq!(ru_cardinal(90, Case::Gen, Gender::Masc), "девяноста");
        assert_eq!(ru_cardinal(200, Case::Gen, Gender::Masc), "двухсот");
        assert_eq!(
            ru_cardinal(250, Case::Ins, Gender::Masc),
            "двумястами пятьюдесятью"
        );
        assert_eq!(ru_cardinal(1000, Case::Nom, Gender::Masc), "тысяча");
        assert_eq!(ru_cardinal(2000, Case::Nom, Gender::Masc), "две тысячи");
        assert_eq!(
            ru_cardinal(1_234_567, Case::Nom, Gender::Masc),
            "один миллион двести тридцать четыре тысячи пятьсот шестьдесят семь"
        );
    }

    #[test]
    fn russian_ordinals_inflect_only_their_last_word() {
        assert_eq!(ru_ordinal(1, Case::Nom, Gender::Fem), "первая");
        assert_eq!(ru_ordinal(3, Case::Prep, Gender::Masc), "третьем");
        assert_eq!(ru_ordinal(3, Case::Nom, Gender::Fem), "третья");
        assert_eq!(ru_ordinal(40, Case::Nom, Gender::Masc), "сороковой");
        assert_eq!(
            ru_ordinal(1905, Case::Prep, Gender::Masc),
            "тысяча девятьсот пятом"
        );
        assert_eq!(ru_ordinal(2000, Case::Gen, Gender::Masc), "двухтысячного");
        assert_eq!(ru_ordinal(1000, Case::Nom, Gender::Masc), "тысячный");
    }

    #[test]
    fn english_cardinals_and_ordinals() {
        assert_eq!(en_cardinal(0), "zero");
        assert_eq!(en_cardinal(21), "twenty-one");
        assert_eq!(en_cardinal(105), "one hundred and five");
        assert_eq!(en_cardinal(1000), "one thousand");
        assert_eq!(
            en_cardinal(1_234_567),
            "one million two hundred and thirty-four thousand five hundred and sixty-seven"
        );
        assert_eq!(en_ordinal(1), "first");
        assert_eq!(en_ordinal(12), "twelfth");
        assert_eq!(en_ordinal(21), "twenty-first");
        assert_eq!(en_ordinal(40), "fortieth");
        assert_eq!(en_ordinal(100), "one hundredth");
    }

    #[test]
    fn ordinal_suffixes_are_read_off_the_page() {
        check(
            &[
                ("1st", "first"),
                ("22nd", "twenty-second"),
                ("3rd", "third"),
                ("4th", "fourth"),
            ],
            "en",
        );
        check(
            &[
                ("5-й", "пятый"),
                ("5-е место", "пятое место"),
                ("21-го", "двадцать первого"),
                ("2-я", "вторая"),
            ],
            "ru",
        );
    }

    /* ---- What must not happen ---- */

    #[test]
    fn an_unknown_language_keeps_its_words() {
        // Symbols and pauses are language-neutral and still done; words are not
        // touched, because a French passage read with English number words is
        // worse than one with digits in it.
        assert_eq!(speakable("Chapitre 5 — oui…", "fr"), "Chapitre 5, oui.");
        assert_eq!(speakable("2 livres", "fr"), "2 livres");
    }

    #[test]
    fn prose_with_nothing_to_expand_is_returned_unchanged() {
        for (text, lang) in [
            (
                "Alice was beginning to get very tired of sitting by her sister.",
                "en",
            ),
            ("Все счастливые семьи похожи друг на друга.", "ru"),
            ("", "en"),
            ("   ", "ru"),
        ] {
            assert_eq!(speakable(text, lang), text.trim());
        }
    }

    #[test]
    fn running_it_twice_changes_nothing_further() {
        for (text, lang) in [
            (
                "Глава XIV. В 1905 году он прочитал 2 книги и 5 газет.",
                "ru",
            ),
            (
                "Chapter XIV. In 1905 Mr. Smith read 2 books, i.e. 50% of them.",
                "en",
            ),
            ("Л. Н. Толстой, с. 12–15, § 4, 3,14 руб.", "ru"),
        ] {
            let once = speakable(text, lang);
            assert_eq!(speakable(&once, lang), once, "\n  {text}\n  {once}");
        }
    }

    #[test]
    fn nothing_a_book_can_contain_makes_it_panic() {
        for text in [
            "",
            " ",
            ".",
            "...",
            "…",
            "—",
            "§",
            "№",
            "$",
            "%",
            "0",
            "00000000000000000000000",
            "99999999999999999999 книг",
            "1.2.3.4",
            "1,2,3,4",
            ":",
            "3:",
            ":45",
            "1-",
            "-1",
            "1--2",
            "г.",
            "с.",
            "т.",
            "в.",
            "I.",
            "A.",
            "Л.",
            "XIV",
            "MMMM",
            "1 000 000 000 000",
            "\u{1F600} 5 книг",
            "\u{a0}5\u{a0}книг",
            "5\n\n книг",
            "Chapter",
            "Глава",
            "1905-13-45",
            "31 фев 1905",
            "$",
            "$$5",
            "5%%",
            "«»",
            "-",
        ] {
            for lang in ["en", "ru", "fr", "", "en-GB", "ru-RU"] {
                let _ = speakable(text, lang);
            }
        }
    }

    #[test]
    fn a_language_tag_is_read_by_its_primary_subtag() {
        assert_eq!(speakable("2 книги", "ru-RU"), "две книги");
        assert_eq!(speakable("2 книги", "RU"), "две книги");
        assert_eq!(speakable("Chapter IV", "en-GB"), "Chapter four");
        assert_eq!(speakable("Chapter IV", "en_US"), "Chapter four");
    }

    /* ---- A page of each language, end to end ---- */

    #[test]
    fn a_russian_page_reads_as_prose() {
        assert_eq!(
            speakable(
                "Глава XIV. В 1905 г. Л. Н. Толстой издал 2 книги — см. с. 12–15, \
                 т. е. 50% тиража, по 5 руб. за экземпляр.",
                "ru"
            ),
            "Глава четырнадцатая. В тысяча девятьсот пятом году эль эн Толстой издал \
             две книги, смотри страница от двенадцати до пятнадцати, то есть пятьдесят \
             процентов тиража, по пять рублей за экземпляр."
        );
    }

    #[test]
    fn an_english_page_reads_as_prose() {
        assert_eq!(
            speakable(
                "Chapter XIV. In 1905 Mr. H. G. Wells wrote 2 books — see pp. 12, \
                 i.e. 50% of the edition, at $1.50 each.",
                "en"
            ),
            "Chapter fourteen. In nineteen oh five Mister aitch gee Wells wrote two books, \
             see pages twelve, that is fifty percent of the edition, at one dollar and \
             fifty cents each."
        );
    }
}
