//! Reading a book aloud.
//!
//! ```text
//! chapter text ──> score ──> speakable ──> voice ──> audio
//! ```

pub mod cloud;
pub mod export;
pub mod neural;
pub mod score;
pub mod speakable;
pub mod studio;
pub mod voice;

pub use speakable::{speakable, Case, Gender};
