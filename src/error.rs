use std::fmt;

/// What can go wrong outside the data itself: network, files and platform calls.
#[derive(Debug)]
pub enum Error {
    /// A server answered with a status that was not expected.
    Status {
        action: &'static str,
        code: u16,
    },
    /// An error met while doing what `context` names.
    Context {
        context: String,
        source: Box<Error>,
    },
    PortBusy {
        port: u16,
        reason: String,
    },
    PasswordMissing,
    Http(reqwest::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Entropy(getrandom::Error),
    Url(url::ParseError),
    Date(jiff::Error),
    Keyring(keyring_core::Error),
    Message(String),
}

impl Error {
    pub fn status(code: u16) -> Self {
        Self::Status { action: "", code }
    }

    pub fn context(self, context: impl Into<String>) -> Self {
        Self::Context {
            context: context.into(),
            source: Box::new(self),
        }
    }

    /// The status a server answered with, when that is what failed.
    pub fn code(&self) -> Option<u16> {
        match self {
            Self::Status { code, .. } => Some(*code),
            Self::Context { source, .. } => source.code(),
            _ => None,
        }
    }

    pub fn is_password_missing(&self) -> bool {
        match self {
            Self::PasswordMissing => true,
            Self::Context { source, .. } => source.is_password_missing(),
            _ => false,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status { action: "", code } => write!(f, "HTTP {code}"),
            Self::Status { action, code } => write!(f, "{action} HTTP {code}"),
            Self::Context { context, source } => write!(f, "{context}: {source}"),
            Self::PortBusy { port, reason } => write!(f, "port busy ({port}): {reason}"),
            Self::PasswordMissing => f.write_str("url, user or password missing"),
            Self::Http(e) => e.fmt(f),
            Self::Io(e) => e.fmt(f),
            Self::Json(e) => e.fmt(f),
            Self::Entropy(e) => e.fmt(f),
            Self::Url(e) => e.fmt(f),
            Self::Date(e) => e.fmt(f),
            Self::Keyring(e) => e.fmt(f),
            Self::Message(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Context { source, .. } => Some(source),
            Self::Http(e) => Some(e),
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

impl From<String> for Error {
    fn from(text: String) -> Self {
        Self::Message(text)
    }
}

impl From<&str> for Error {
    fn from(text: &str) -> Self {
        Self::Message(text.to_string())
    }
}

impl From<getrandom::Error> for Error {
    fn from(e: getrandom::Error) -> Self {
        Self::Entropy(e)
    }
}

impl From<url::ParseError> for Error {
    fn from(e: url::ParseError) -> Self {
        Self::Url(e)
    }
}

impl From<jiff::Error> for Error {
    fn from(e: jiff::Error) -> Self {
        Self::Date(e)
    }
}

impl From<keyring_core::Error> for Error {
    fn from(e: keyring_core::Error) -> Self {
        Self::Keyring(e)
    }
}
