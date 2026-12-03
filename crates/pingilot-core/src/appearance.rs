//! Per-service look in the rail: an optional icon (a short text or emoji, or an
//! uploaded picture) and an optional box background. Everything arrives from the
//! UI, so [`Appearance::validated`] checks and normalises it before it is saved.

use serde::{Deserialize, Serialize};

/// A custom picture is stored in `config.json` as a data URL, so keep it small.
/// The UI downsizes uploads to 96x96, far below this.
pub const MAX_IMAGE_BYTES: usize = 150_000;
pub const MAX_TEXT_CHARS: usize = 8;

const IMAGE_PREFIXES: [&str; 3] = [
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/webp;base64,",
];

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// A letter, a few characters or an emoji shown instead of the recipe icon.
    pub text: Option<String>,
    /// PNG, JPEG or WebP data URL shown instead of the recipe icon (wins over `text`).
    pub image: Option<String>,
    /// Box background as `#rrggbb`.
    pub background: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppearanceError {
    #[error("the icon text is longer than {MAX_TEXT_CHARS} characters")]
    TextTooLong,
    #[error("the icon text contains control characters")]
    TextControl,
    #[error("the colour must look like #1a2b3c")]
    BadColor,
    #[error("the picture must be a PNG, JPEG or WebP data URL")]
    BadImage,
    #[error("the picture is too large ({0} bytes, at most {MAX_IMAGE_BYTES})")]
    ImageTooLarge(usize),
}

impl Appearance {
    pub fn is_default(&self) -> bool {
        self.text.is_none() && self.image.is_none() && self.background.is_none()
    }

    /// Check every field and normalise it: blanks become `None`, text is
    /// trimmed, colours become lowercase `#rrggbb`.
    pub fn validated(self) -> Result<Self, AppearanceError> {
        Ok(Self {
            text: clean_text(self.text)?,
            image: clean_image(self.image)?,
            background: clean_color(self.background)?,
        })
    }
}

fn clean_text(text: Option<String>) -> Result<Option<String>, AppearanceError> {
    let Some(text) = text else { return Ok(None) };
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().any(char::is_control) {
        return Err(AppearanceError::TextControl);
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(AppearanceError::TextTooLong);
    }
    Ok(Some(text.to_owned()))
}

pub(crate) fn clean_color(color: Option<String>) -> Result<Option<String>, AppearanceError> {
    let Some(color) = color else { return Ok(None) };
    let color = color.trim();
    if color.is_empty() {
        return Ok(None);
    }
    let hex = color.strip_prefix('#').ok_or(AppearanceError::BadColor)?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppearanceError::BadColor);
    }
    let full = match hex.len() {
        6 => hex.to_ascii_lowercase(),
        3 => hex
            .chars()
            .flat_map(|c| [c, c])
            .collect::<String>()
            .to_ascii_lowercase(),
        _ => return Err(AppearanceError::BadColor),
    };
    Ok(Some(format!("#{full}")))
}

pub(crate) fn clean_image(image: Option<String>) -> Result<Option<String>, AppearanceError> {
    let Some(image) = image else { return Ok(None) };
    let image = image.trim();
    if image.is_empty() {
        return Ok(None);
    }
    let prefix = IMAGE_PREFIXES
        .iter()
        .find(|p| image.starts_with(**p))
        .ok_or(AppearanceError::BadImage)?;
    if image.len() > MAX_IMAGE_BYTES {
        return Err(AppearanceError::ImageTooLarge(image.len()));
    }
    let payload = &image[prefix.len()..];
    let base64_ok = !payload.is_empty()
        && payload
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='));
    if !base64_ok {
        return Err(AppearanceError::BadImage);
    }
    Ok(Some(image.to_owned()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn text(t: &str) -> Appearance {
        Appearance {
            text: Some(t.into()),
            ..Appearance::default()
        }
    }

    fn color(c: &str) -> Appearance {
        Appearance {
            background: Some(c.into()),
            ..Appearance::default()
        }
    }

    fn image(i: &str) -> Appearance {
        Appearance {
            image: Some(i.into()),
            ..Appearance::default()
        }
    }

    #[test]
    fn default_is_empty_and_valid() {
        let a = Appearance::default();
        assert!(a.is_default());
        assert_eq!(a.clone().validated().unwrap(), a);
    }

    #[test]
    fn text_is_trimmed_and_limited() {
        assert_eq!(
            text("  AB ").validated().unwrap().text.as_deref(),
            Some("AB")
        );
        assert_eq!(text("🙂").validated().unwrap().text.as_deref(), Some("🙂"));
        assert_eq!(text("   ").validated().unwrap().text, None);
        assert_eq!(
            text("123456789").validated(),
            Err(AppearanceError::TextTooLong)
        );
        assert_eq!(text("a\nb").validated(), Err(AppearanceError::TextControl));
        assert!(text("12345678").validated().is_ok());
    }

    #[test]
    fn colours_are_normalised() {
        assert_eq!(
            color("#ABCDEF").validated().unwrap().background.as_deref(),
            Some("#abcdef")
        );
        assert_eq!(
            color(" #f0a ").validated().unwrap().background.as_deref(),
            Some("#ff00aa")
        );
        assert_eq!(color("").validated().unwrap().background, None);
        for bad in [
            "red",
            "abcdef",
            "#12345",
            "#gggggg",
            "#1234567",
            "rgb(1,2,3)",
            "#fff;x",
        ] {
            assert_eq!(
                color(bad).validated(),
                Err(AppearanceError::BadColor),
                "{bad}"
            );
        }
    }

    #[test]
    fn images_must_be_small_raster_data_urls() {
        let ok = "data:image/png;base64,iVBORw0KGgo=";
        assert_eq!(image(ok).validated().unwrap().image.as_deref(), Some(ok));
        assert!(image("data:image/jpeg;base64,/9j/4AAQ").validated().is_ok());
        assert!(image("data:image/webp;base64,UklGRg==").validated().is_ok());
        assert_eq!(image("").validated().unwrap().image, None);
        for bad in [
            "https://example.com/a.png",
            "data:image/svg+xml;base64,PHN2Zz4=",
            "data:text/html;base64,PGI+",
            "data:image/png;base64,",
            "data:image/png;base64,@@@@",
            "javascript:alert(1)",
        ] {
            assert_eq!(
                image(bad).validated(),
                Err(AppearanceError::BadImage),
                "{bad}"
            );
        }
        let huge = format!("data:image/png;base64,{}", "A".repeat(MAX_IMAGE_BYTES));
        assert!(matches!(
            image(&huge).validated(),
            Err(AppearanceError::ImageTooLarge(_))
        ));
    }

    #[test]
    fn old_configs_without_the_field_load_as_default() {
        let a: Appearance = serde_json::from_str("{}").unwrap();
        assert!(a.is_default());
    }
}
