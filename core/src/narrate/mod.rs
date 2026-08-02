//! Reading a book aloud.
//!
//! The voice is the last third of an audiobook. The first two thirds are what
//! the voice is handed: a synthesiser reads exactly the string it is given, so
//! `Ch. XIV` becomes three letters and a stutter, `1905` becomes one thousand
//! nine hundred and five, `2 книги` becomes `два книги`, and a footnote marker
//! lands in the middle of a clause. None of that is a defect of the voice.
//!
//! This module is therefore the preparation before the synthesis:
//!
//! ```text
//! chapter text ──> score ──> speakable ──> voice ──> audio
//! ```
//!
//! [`mod@speakable`] turns written text into text that can be spoken, in the
//! language of the passage. It is the stage that decides whether the reading
//! sounds like a person or like a machine, and it is worth more to the result
//! than the choice of voice.

pub mod cloud;
pub mod export;
pub mod neural;
pub mod score;
pub mod speakable;
pub mod studio;
pub mod voice;

pub use speakable::{speakable, Case, Gender};
