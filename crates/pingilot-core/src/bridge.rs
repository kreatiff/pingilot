//! Messages from injected scripts in service pages, and how they're validated.
//!
//! SPEC: "Injection layer and bridge". Every message is untrusted: the page
//! shares the main world with the bridge and can forge anything. The worst a
//! valid message can do is change the sender's own runtime state.

use serde::Deserialize;
use serde_json::Value;

use crate::badges::Unread;

pub const CHANNEL: &str = "pingilot";
pub const VERSION: u64 = 1;
/// Messages over this size are rejected.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;
/// At most this many messages per second per service; the rest are dropped.
pub const MAX_MESSAGES_PER_SECOND: u32 = 20;
/// Badge updates are applied at most this often per service.
pub const BADGE_COALESCE_MS: u64 = 250;

const MAX_TEXT_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// A raw message as the page sends it, after the envelope (`ch`, `v`) is checked.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Raw {
    Badge {
        direct: i64,
        #[serde(default)]
        indirect: i64,
    },
    DialogTitle {
        title: String,
    },
    Ready {
        recipe: String,
        recipe_version: String,
    },
    Log {
        level: LogLevel,
        msg: String,
    },
    InjectJs {
        file: String,
    },
    Media {
        capturing: bool,
    },
    Notification {
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        tag: Option<String>,
        #[serde(default)]
        silent: bool,
    },
    LoginForm {
        password: bool,
        otp: bool,
    },
}

/// A validated message, safe to act on for the sending service only.
#[derive(Debug, Clone, PartialEq)]
pub enum PageMessage {
    Badge(Unread),
    DialogTitle(String),
    Ready {
        recipe: String,
        recipe_version: String,
    },
    Log {
        level: LogLevel,
        msg: String,
    },
    /// A file name from the sender's own recipe asset map. No path separators.
    InjectJs {
        file: String,
    },
    Media {
        capturing: bool,
    },
    Notification {
        title: String,
        body: String,
        tag: Option<String>,
        silent: bool,
    },
    LoginForm {
        password: bool,
        otp: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BridgeError {
    #[error("message is over {MAX_MESSAGE_BYTES} bytes")]
    TooLarge,
    #[error("message is not JSON")]
    NotJson,
    #[error("message is not on the pingilot channel")]
    WrongChannel,
    #[error("unsupported bridge version")]
    UnsupportedVersion,
    #[error("invalid message: {0}")]
    Invalid(String),
    #[error("invalid file name for injectJs")]
    BadFileName,
}

impl BridgeError {
    /// A fixed label for logging. Unlike `Display`, never echoes page-controlled text.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::TooLarge => "too_large",
            Self::NotJson => "not_json",
            Self::WrongChannel => "wrong_channel",
            Self::UnsupportedVersion => "unsupported_version",
            Self::Invalid(_) => "invalid",
            Self::BadFileName => "bad_file_name",
        }
    }
}

/// Parse and validate one message received through `WebMessageReceived`.
pub fn parse(raw: &str) -> Result<PageMessage, BridgeError> {
    if raw.len() > MAX_MESSAGE_BYTES {
        return Err(BridgeError::TooLarge);
    }
    let value: Value = serde_json::from_str(raw).map_err(|_| BridgeError::NotJson)?;
    if value.get("ch").and_then(Value::as_str) != Some(CHANNEL) {
        return Err(BridgeError::WrongChannel);
    }
    if value.get("v").and_then(Value::as_u64) != Some(VERSION) {
        return Err(BridgeError::UnsupportedVersion);
    }
    let msg: Raw =
        serde_json::from_value(value).map_err(|e| BridgeError::Invalid(e.to_string()))?;
    Ok(match msg {
        Raw::Badge { direct, indirect } => PageMessage::Badge(Unread::clamped(direct, indirect)),
        Raw::DialogTitle { title } => PageMessage::DialogTitle(cap(title)),
        Raw::Ready {
            recipe,
            recipe_version,
        } => PageMessage::Ready {
            recipe: cap(recipe),
            recipe_version: cap(recipe_version),
        },
        Raw::Log { level, msg } => PageMessage::Log {
            level,
            msg: cap(msg),
        },
        Raw::InjectJs { file } => {
            if !is_plain_file_name(&file) {
                return Err(BridgeError::BadFileName);
            }
            PageMessage::InjectJs { file }
        }
        Raw::Media { capturing } => PageMessage::Media { capturing },
        Raw::Notification {
            title,
            body,
            tag,
            silent,
        } => PageMessage::Notification {
            title: cap(title),
            body: cap(body),
            tag: tag.map(cap),
            silent,
        },
        Raw::LoginForm { password, otp } => PageMessage::LoginForm { password, otp },
    })
}

fn cap(s: String) -> String {
    if s.chars().count() <= MAX_TEXT_CHARS {
        s
    } else {
        s.chars().take(MAX_TEXT_CHARS).collect()
    }
}

fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.contains(['/', '\\', ':'])
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Per-service limiter: at most [`MAX_MESSAGES_PER_SECOND`] in any one-second window.
#[derive(Debug, Default, Clone)]
pub struct RateLimiter {
    window_start_ms: u64,
    count: u32,
}

impl RateLimiter {
    /// Returns false when the message must be dropped.
    pub fn allow(&mut self, now_ms: u64) -> bool {
        if now_ms.saturating_sub(self.window_start_ms) >= 1_000 {
            self.window_start_ms = now_ms;
            self.count = 0;
        }
        self.count += 1;
        self.count <= MAX_MESSAGES_PER_SECOND
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn msg(body: &str) -> String {
        format!(r#"{{"ch":"pingilot","v":1,{body}}}"#)
    }

    #[test]
    fn badge_is_clamped() {
        assert_eq!(
            parse(&msg(r#""type":"badge","direct":3,"indirect":12"#)).unwrap(),
            PageMessage::Badge(Unread {
                direct: 3,
                indirect: 12
            })
        );
        assert_eq!(
            parse(&msg(r#""type":"badge","direct":-4,"indirect":999999999"#)).unwrap(),
            PageMessage::Badge(Unread {
                direct: 0,
                indirect: crate::badges::MAX_COUNT
            })
        );
        assert_eq!(
            parse(&msg(r#""type":"badge","direct":2"#)).unwrap(),
            PageMessage::Badge(Unread {
                direct: 2,
                indirect: 0
            })
        );
    }

    #[test]
    fn camel_case_fields() {
        assert_eq!(
            parse(&msg(
                r#""type":"ready","recipe":"whatsapp","recipeVersion":"1.2.0""#
            ))
            .unwrap(),
            PageMessage::Ready {
                recipe: "whatsapp".into(),
                recipe_version: "1.2.0".into()
            }
        );
        assert_eq!(
            parse(&msg(r#""type":"loginForm","password":true,"otp":false"#)).unwrap(),
            PageMessage::LoginForm {
                password: true,
                otp: false
            }
        );
    }

    #[test]
    fn envelope_is_enforced() {
        assert_eq!(parse("not json"), Err(BridgeError::NotJson));
        assert_eq!(
            parse(r#"{"ch":"other","v":1,"type":"badge","direct":1}"#),
            Err(BridgeError::WrongChannel)
        );
        assert_eq!(
            parse(r#"{"ch":"pingilot","v":2,"type":"badge","direct":1}"#),
            Err(BridgeError::UnsupportedVersion)
        );
        assert!(matches!(
            parse(&msg(r#""type":"nope""#)),
            Err(BridgeError::Invalid(_))
        ));
        assert!(matches!(
            parse(&msg(r#""type":"badge""#)),
            Err(BridgeError::Invalid(_))
        ));
    }

    #[test]
    fn oversized_is_rejected() {
        let big = msg(&format!(
            r#""type":"log","level":"info","msg":"{}""#,
            "x".repeat(MAX_MESSAGE_BYTES)
        ));
        assert_eq!(parse(&big), Err(BridgeError::TooLarge));
    }

    #[test]
    fn long_text_is_capped() {
        let m = parse(&msg(&format!(
            r#""type":"dialogTitle","title":"{}""#,
            "a".repeat(5_000)
        )))
        .unwrap();
        let PageMessage::DialogTitle(t) = m else {
            panic!("wrong variant")
        };
        assert_eq!(t.chars().count(), MAX_TEXT_CHARS);
    }

    #[test]
    fn inject_js_file_names() {
        assert_eq!(
            parse(&msg(r#""type":"injectJs","file":"extra.js""#)).unwrap(),
            PageMessage::InjectJs {
                file: "extra.js".into()
            }
        );
        for bad in ["../x.js", "a/b.js", r"a\\b.js", "C:x.js", "", "evil .js"] {
            let m = msg(&format!(r#""type":"injectJs","file":"{bad}""#));
            assert_eq!(parse(&m), Err(BridgeError::BadFileName), "{bad}");
        }
    }

    #[test]
    fn rate_limiter() {
        let mut rl = RateLimiter::default();
        let allowed = (0..30).filter(|_| rl.allow(5_000)).count();
        assert_eq!(allowed, MAX_MESSAGES_PER_SECOND as usize);
        assert!(rl.allow(6_000), "new window resets the count");
    }
}
