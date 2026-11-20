//! Keyboard shortcuts: the in-app table and the global-hotkey validator.
//!
//! SPEC: "Keyboard shortcuts". The table below must stay exactly the spec's.
//! Handled keys are hidden from the page, so adding a combination here takes it
//! away from every service (that is why the switcher is `Ctrl+Shift+K`, not
//! `Ctrl+K`, which Slack, Discord and Teams use).

use std::fmt;

/// Windows virtual-key codes used by the table (`VK_*`).
mod vk {
    pub const TAB: u32 = 0x09;
    pub const LEFT: u32 = 0x25;
    pub const RIGHT: u32 = 0x27;
    pub const KEY_0: u32 = 0x30;
    pub const KEY_1: u32 = 0x31;
    pub const KEY_9: u32 = 0x39;
    pub const KEY_K: u32 = 0x4B;
    pub const KEY_M: u32 = 0x4D;
    pub const KEY_Q: u32 = 0x51;
    pub const KEY_R: u32 = 0x52;
    pub const NUMPAD_0: u32 = 0x60;
    pub const NUMPAD_ADD: u32 = 0x6B;
    pub const NUMPAD_SUBTRACT: u32 = 0x6D;
    pub const F5: u32 = 0x74;
    pub const F12: u32 = 0x7B;
    pub const OEM_PLUS: u32 = 0xBB;
    pub const OEM_COMMA: u32 = 0xBC;
    pub const OEM_MINUS: u32 = 0xBD;
    pub const OEM_5: u32 = 0xDC; // backslash on a US layout
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shortcut {
    QuickSwitcher,
    /// 1 to 9, the Nth service in the current workspace.
    NthService(u8),
    NextService,
    PrevService,
    /// 1 to 9.
    NthWorkspace(u8),
    Reload,
    HardReload,
    Back,
    Forward,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleDnd,
    OpenSettings,
    DevTools,
    /// `Ctrl+\`: the 1Password fill action.
    FillOnePassword,
    /// `Ctrl+Q`: quit (after a confirmation when the setting is on).
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Modifiers {
    pub const NONE: Self = Self::new(false, false, false);
    pub const CTRL: Self = Self::new(true, false, false);
    pub const CTRL_SHIFT: Self = Self::new(true, true, false);
    pub const CTRL_ALT: Self = Self::new(true, false, true);
    pub const ALT: Self = Self::new(false, false, true);

    pub const fn new(ctrl: bool, shift: bool, alt: bool) -> Self {
        Self { ctrl, shift, alt }
    }
}

/// Map a key press to a shortcut. `vk` is the Windows virtual-key code.
/// Anything not in the table returns `None` and must reach the page untouched.
pub fn from_key(vk: u32, m: Modifiers, debug_build: bool) -> Option<Shortcut> {
    let digit = |code: u32| u8::try_from(code - vk::KEY_0).ok();
    match (vk, m) {
        (vk::KEY_K, Modifiers::CTRL_SHIFT) => Some(Shortcut::QuickSwitcher),
        (vk::KEY_1..=vk::KEY_9, Modifiers::CTRL) => digit(vk).map(Shortcut::NthService),
        (vk::KEY_1..=vk::KEY_9, Modifiers::CTRL_ALT) => digit(vk).map(Shortcut::NthWorkspace),
        (vk::TAB, Modifiers::CTRL) => Some(Shortcut::NextService),
        (vk::TAB, Modifiers::CTRL_SHIFT) => Some(Shortcut::PrevService),
        (vk::KEY_R, Modifiers::CTRL) | (vk::F5, Modifiers::NONE) => Some(Shortcut::Reload),
        (vk::KEY_R, Modifiers::CTRL_SHIFT) => Some(Shortcut::HardReload),
        (vk::LEFT, Modifiers::ALT) => Some(Shortcut::Back),
        (vk::RIGHT, Modifiers::ALT) => Some(Shortcut::Forward),
        // `Ctrl+=` is `Ctrl+Shift+=` ("+") on most layouts, so Shift is optional here.
        (vk::OEM_PLUS | vk::NUMPAD_ADD, Modifiers::CTRL | Modifiers::CTRL_SHIFT) => {
            Some(Shortcut::ZoomIn)
        }
        (vk::OEM_MINUS | vk::NUMPAD_SUBTRACT, Modifiers::CTRL) => Some(Shortcut::ZoomOut),
        (vk::KEY_0 | vk::NUMPAD_0, Modifiers::CTRL) => Some(Shortcut::ZoomReset),
        (vk::KEY_M, Modifiers::CTRL_SHIFT) => Some(Shortcut::ToggleDnd),
        (vk::OEM_COMMA, Modifiers::CTRL) => Some(Shortcut::OpenSettings),
        (vk::F12, Modifiers::NONE) if debug_build => Some(Shortcut::DevTools),
        (vk::OEM_5, Modifiers::CTRL) => Some(Shortcut::FillOnePassword),
        (vk::KEY_Q, Modifiers::CTRL) => Some(Shortcut::Quit),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Global hotkey accelerator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AcceleratorError {
    #[error("the shortcut is empty")]
    Empty,
    #[error("the shortcut has no key, only modifiers")]
    ModifierOnly,
    #[error("a global shortcut needs at least one of Ctrl, Alt or Win")]
    NeedsModifier,
    #[error("Shift alone with a letter, digit or punctuation would break typing everywhere")]
    ShiftOnly,
    #[error("unknown key `{0}`")]
    UnknownKey(String),
    #[error("more than one key in the shortcut")]
    MultipleKeys,
    #[error("repeated modifier `{0}`")]
    DuplicateModifier(&'static str),
    #[error("{0} is reserved by Windows")]
    Reserved(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accelerator {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
    /// Canonical key name: `A`..`Z`, `0`..`9`, `F1`..`F24`, `Space`, `Enter`, `Tab`,
    /// `Escape`, `Backspace`, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`,
    /// `Up`, `Down`, `Left`, `Right`.
    pub key: String,
}

impl fmt::Display for Accelerator {
    /// Canonical form, accepted by `tauri-plugin-global-shortcut` and by [`parse_accelerator`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        if self.win {
            f.write_str("Super+")?;
        }
        f.write_str(&self.key)
    }
}

/// Parse and validate a global hotkey such as `Ctrl+Alt+Space`.
///
/// Rejects empty strings, modifier-only strings, strings with no Ctrl/Alt/Win
/// (a bare key or Shift+key would swallow normal typing system-wide), unknown
/// keys, and combinations Windows owns.
pub fn parse_accelerator(input: &str) -> Result<Accelerator, AcceleratorError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AcceleratorError::Empty);
    }
    let mut acc = Accelerator {
        ctrl: false,
        shift: false,
        alt: false,
        win: false,
        key: String::new(),
    };
    let mut key: Option<String> = None;
    for part in trimmed.split('+').map(str::trim) {
        // "Ctrl++" splits into ["Ctrl", "", ""]: an empty token after a modifier is "+".
        let lower = part.to_ascii_lowercase();
        let slot = match lower.as_str() {
            "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => Some(("Ctrl", &mut acc.ctrl)),
            "alt" | "option" => Some(("Alt", &mut acc.alt)),
            "shift" => Some(("Shift", &mut acc.shift)),
            "super" | "win" | "windows" | "meta" | "cmd" | "command" => Some(("Win", &mut acc.win)),
            _ => None,
        };
        if let Some((name, flag)) = slot {
            if *flag {
                return Err(AcceleratorError::DuplicateModifier(name));
            }
            *flag = true;
            continue;
        }
        let canonical = canonical_key(&lower).ok_or_else(|| {
            if part.is_empty() {
                AcceleratorError::Empty
            } else {
                AcceleratorError::UnknownKey(part.to_owned())
            }
        })?;
        if key.replace(canonical).is_some() {
            return Err(AcceleratorError::MultipleKeys);
        }
    }
    let Some(key) = key else {
        return Err(AcceleratorError::ModifierOnly);
    };
    if !(acc.ctrl || acc.alt || acc.win) {
        return Err(if acc.shift {
            AcceleratorError::ShiftOnly
        } else {
            AcceleratorError::NeedsModifier
        });
    }
    acc.key = key;
    if let Some(reason) = reserved(&acc) {
        return Err(AcceleratorError::Reserved(reason.to_owned()));
    }
    Ok(acc)
}

fn canonical_key(lower: &str) -> Option<String> {
    let named = match lower {
        "space" | "spacebar" => "Space",
        "enter" | "return" => "Enter",
        "tab" => "Tab",
        "esc" | "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" => "PageDown",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_owned());
    }
    let mut chars = lower.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase().to_string()),
        (Some('f'), Some(_)) => {
            let n: u8 = lower[1..].parse().ok()?;
            (1..=24).contains(&n).then(|| format!("F{n}"))
        }
        _ => None,
    }
}

fn reserved(a: &Accelerator) -> Option<&'static str> {
    let only_ctrl = a.ctrl && !a.alt && !a.shift && !a.win;
    let only_alt = a.alt && !a.ctrl && !a.shift && !a.win;
    let only_win = a.win && !a.ctrl && !a.alt && !a.shift;
    match a.key.as_str() {
        "Delete" if a.ctrl && a.alt => Some("Ctrl+Alt+Delete"),
        "F4" if only_alt => Some("Alt+F4"),
        "Tab" if only_alt => Some("Alt+Tab"),
        "Escape" if only_alt => Some("Alt+Esc"),
        "Escape" if only_ctrl => Some("Ctrl+Esc"),
        "Escape" if a.ctrl && a.shift && !a.alt && !a.win => Some("Ctrl+Shift+Esc"),
        "L" if only_win => Some("Win+L"),
        "D" if only_win => Some("Win+D"),
        "Tab" if only_win => Some("Win+Tab"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const fn m(ctrl: bool, shift: bool, alt: bool) -> Modifiers {
        Modifiers::new(ctrl, shift, alt)
    }

    #[test]
    fn spec_table() {
        use Shortcut::*;
        let cases: &[(u32, Modifiers, Option<Shortcut>)] = &[
            (0x4B, Modifiers::CTRL_SHIFT, Some(QuickSwitcher)),
            (0x31, Modifiers::CTRL, Some(NthService(1))),
            (0x39, Modifiers::CTRL, Some(NthService(9))),
            (0x31, Modifiers::CTRL_ALT, Some(NthWorkspace(1))),
            (0x39, Modifiers::CTRL_ALT, Some(NthWorkspace(9))),
            (0x09, Modifiers::CTRL, Some(NextService)),
            (0x09, Modifiers::CTRL_SHIFT, Some(PrevService)),
            (0x52, Modifiers::CTRL, Some(Reload)),
            (0x74, Modifiers::NONE, Some(Reload)),
            (0x52, Modifiers::CTRL_SHIFT, Some(HardReload)),
            (0x25, Modifiers::ALT, Some(Back)),
            (0x27, Modifiers::ALT, Some(Forward)),
            (0xBB, Modifiers::CTRL, Some(ZoomIn)),
            (0xBB, Modifiers::CTRL_SHIFT, Some(ZoomIn)),
            (0x6B, Modifiers::CTRL, Some(ZoomIn)),
            (0xBD, Modifiers::CTRL, Some(ZoomOut)),
            (0x6D, Modifiers::CTRL, Some(ZoomOut)),
            (0x30, Modifiers::CTRL, Some(ZoomReset)),
            (0x60, Modifiers::CTRL, Some(ZoomReset)),
            (0x4D, Modifiers::CTRL_SHIFT, Some(ToggleDnd)),
            (0xBC, Modifiers::CTRL, Some(OpenSettings)),
            (0xDC, Modifiers::CTRL, Some(FillOnePassword)),
            (0x51, Modifiers::CTRL, Some(Quit)),
            (0x51, Modifiers::CTRL_SHIFT, None),
            (0x51, Modifiers::NONE, None),
        ];
        for (vk, mods, want) in cases {
            assert_eq!(from_key(*vk, *mods, false), *want, "vk {vk:#x} {mods:?}");
        }
    }

    #[test]
    fn keys_the_page_owns_are_never_handled() {
        // Ctrl+K is Slack, Discord and Teams' own switcher.
        assert_eq!(from_key(0x4B, Modifiers::CTRL, true), None);
        // Plain typing, Ctrl+C/V/A/F, Ctrl+W, F5 with a modifier, digit 0 and zero-ish keys.
        for (vk, mods) in [
            (0x41, Modifiers::NONE),
            (0x43, Modifiers::CTRL),
            (0x56, Modifiers::CTRL),
            (0x46, Modifiers::CTRL),
            (0x57, Modifiers::CTRL),
            (0x74, Modifiers::CTRL),
            (0x31, Modifiers::NONE),
            (0x31, Modifiers::ALT),
            (0x31, Modifiers::CTRL_SHIFT),
            (0x30, Modifiers::CTRL_SHIFT),
            (0x25, Modifiers::NONE),
            (0x25, Modifiers::CTRL),
            (0x20, Modifiers::CTRL),
            (0x52, Modifiers::NONE),
            (0x52, Modifiers::ALT),
            (0x52, m(true, true, true)),
            (0xBD, Modifiers::CTRL_SHIFT),
            (0xDC, Modifiers::NONE),
            (0xDC, Modifiers::CTRL_SHIFT),
        ] {
            assert_eq!(from_key(vk, mods, true), None, "vk {vk:#x} {mods:?}");
        }
    }

    #[test]
    fn devtools_only_in_debug_builds() {
        assert_eq!(
            from_key(0x7B, Modifiers::NONE, true),
            Some(Shortcut::DevTools)
        );
        assert_eq!(from_key(0x7B, Modifiers::NONE, false), None);
        assert_eq!(from_key(0x7B, Modifiers::CTRL, true), None);
    }

    #[test]
    fn digits_map_to_one_through_nine_only() {
        for n in 1u8..=9 {
            let code = 0x30 + u32::from(n);
            assert_eq!(
                from_key(code, Modifiers::CTRL, false),
                Some(Shortcut::NthService(n))
            );
        }
        // Ctrl+0 is zoom reset, never NthService(0).
        assert_eq!(
            from_key(0x30, Modifiers::CTRL, false),
            Some(Shortcut::ZoomReset)
        );
        // The vk just before '1' and just after '9' are not digits.
        assert_eq!(from_key(0x2F, Modifiers::CTRL, false), None);
        assert_eq!(from_key(0x3A, Modifiers::CTRL, false), None);
    }

    #[test]
    fn parses_and_canonicalises() {
        let cases = [
            ("Ctrl+Alt+Space", "Ctrl+Alt+Space"),
            ("  control + alt + space ", "Ctrl+Alt+Space"),
            ("alt+ctrl+SPACE", "Ctrl+Alt+Space"),
            ("CommandOrControl+Shift+p", "Ctrl+Shift+P"),
            ("Win+Shift+9", "Shift+Super+9"),
            ("Ctrl+F12", "Ctrl+F12"),
            ("Ctrl+f24", "Ctrl+F24"),
            ("Alt+Left", "Alt+Left"),
        ];
        for (input, want) in cases {
            assert_eq!(
                parse_accelerator(input).unwrap().to_string(),
                want,
                "{input}"
            );
        }
        // Modifier order in the input does not matter for the reserved check either.
        assert!(matches!(
            parse_accelerator("Ctrl+Esc+Shift"),
            Err(AcceleratorError::Reserved(_))
        ));
    }

    #[test]
    fn canonical_form_round_trips() {
        for input in ["Ctrl+Alt+Space", "Ctrl+Shift+K", "Alt+F9", "Super+Alt+1"] {
            let first = parse_accelerator(input).unwrap();
            let second = parse_accelerator(&first.to_string()).unwrap();
            assert_eq!(first, second);
        }
    }

    #[test]
    fn rejects_bad_input() {
        use AcceleratorError::*;
        let cases: &[(&str, AcceleratorError)] = &[
            ("", Empty),
            ("   ", Empty),
            ("Ctrl+", Empty),
            ("Ctrl+Alt", ModifierOnly),
            ("Ctrl", ModifierOnly),
            ("Space", NeedsModifier),
            ("F9", NeedsModifier),
            ("Shift+A", ShiftOnly),
            ("Shift+F9", ShiftOnly),
            ("Ctrl+Ctrl+A", DuplicateModifier("Ctrl")),
            ("Ctrl+control+A", DuplicateModifier("Ctrl")),
            ("Ctrl+A+B", MultipleKeys),
            ("Ctrl+Banana", UnknownKey("Banana".into())),
            ("Ctrl+F25", UnknownKey("F25".into())),
            ("Ctrl+F0", UnknownKey("F0".into())),
            ("Ctrl+Ä", UnknownKey("Ä".into())),
        ];
        for (input, want) in cases {
            assert_eq!(parse_accelerator(input).unwrap_err(), *want, "{input:?}");
        }
    }

    #[test]
    fn rejects_combinations_windows_owns() {
        for input in [
            "Ctrl+Alt+Delete",
            "Alt+F4",
            "Alt+Tab",
            "Alt+Esc",
            "Ctrl+Esc",
            "Ctrl+Shift+Esc",
            "Win+L",
            "Win+D",
            "Win+Tab",
        ] {
            assert!(
                matches!(parse_accelerator(input), Err(AcceleratorError::Reserved(_))),
                "{input}"
            );
        }
        // Close relatives are fine.
        for input in ["Ctrl+Alt+F4", "Win+Alt+D", "Ctrl+Alt+Tab", "Win+Shift+L"] {
            assert!(parse_accelerator(input).is_ok(), "{input}");
        }
    }

    #[test]
    fn the_default_hotkey_is_valid() {
        let acc = parse_accelerator("Ctrl+Alt+Space").unwrap();
        assert!(acc.ctrl && acc.alt && !acc.shift && !acc.win);
        assert_eq!(acc.key, "Space");
    }
}
