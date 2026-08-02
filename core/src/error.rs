//! Errors that reach the interface.
//!
//! Every message is written to be shown to a reader as-is: lowercase, specific,
//! no jargon, no error codes. If a message would make someone open a search
//! engine, it is the wrong message.

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this file is not a book we can read")]
    Unrecognised,

    #[error("{0} files are not supported yet")]
    Unsupported(&'static str),

    #[error("this {format} file is damaged: {detail}")]
    Malformed {
        format: &'static str,
        detail: String,
    },

    #[error("this book is copy-protected and cannot be opened")]
    Drm,

    #[error("could not reach {url}")]
    Unreachable { url: String },

    #[error("that address returned no book, only a web page")]
    NotABook,

    #[error("the file is larger than {limit} MB")]
    TooLarge { limit: u64 },

    #[error("no book in the library with that identifier")]
    NoSuchBook,

    #[error("translation needs a DeepL key: paste one in Settings, under Translation")]
    NoTranslationKey,

    #[error("the passage could not be translated: {detail}")]
    TranslationFailed { detail: String },

    #[error("could not read the file: {0}")]
    Io(#[from] std::io::Error),

    #[error("the library file could not be opened: {0}")]
    Db(#[from] rusqlite::Error),
}

impl Error {
    pub fn malformed(format: &'static str, detail: impl Into<String>) -> Self {
        Error::Malformed {
            format,
            detail: detail.into(),
        }
    }
}
