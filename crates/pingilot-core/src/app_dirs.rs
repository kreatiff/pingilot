//! Launch command lines for the Windows `Run` key.
//!
//! The installed build and (later) portable mode both register "Start with Windows" by writing a
//! command line to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Windows splits that
//! string on spaces unless the program path is quoted, so an unquoted path under a user name
//! with a space (`C:\Users\Jo Smith\...`) is the classic unquoted-path problem: Windows tries
//! `C:\Users\Jo.exe` first. [`run_command`] always quotes the program path.
//!
//! Path helpers for portable mode belong in this module too.

use std::path::Path;

/// Why a launch command could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunCommandError {
    /// A double quote or NUL cannot appear in a Windows path, and would break the quoting.
    #[error("the program path contains a character that cannot be quoted")]
    BadPath,
    /// Arguments are static flags; one with a quote or NUL is a bug.
    #[error("an argument contains a character that cannot be quoted")]
    BadArg,
}

/// The command line for the `Run` key: the quoted program path, then each argument separated by
/// one space. An argument that contains whitespace (or is empty) is quoted as well.
///
/// `run_command(r"C:\Users\Jo Smith\app.exe", &["--minimized"])` gives
/// `"C:\Users\Jo Smith\app.exe" --minimized`.
pub fn run_command(exe: &Path, args: &[&str]) -> Result<String, RunCommandError> {
    let exe = exe.to_str().ok_or(RunCommandError::BadPath)?;
    if exe.is_empty() || exe.contains(['"', '\0']) {
        return Err(RunCommandError::BadPath);
    }
    let mut command = format!("\"{exe}\"");
    for arg in args {
        if arg.contains(['"', '\0']) {
            return Err(RunCommandError::BadArg);
        }
        command.push(' ');
        if arg.is_empty() || arg.contains(char::is_whitespace) {
            command.push('"');
            command.push_str(arg);
            command.push('"');
        } else {
            command.push_str(arg);
        }
    }
    Ok(command)
}

/// How a stored `Run` value relates to this program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunValue {
    /// Starts `exe`, with the program path quoted. Nothing to fix.
    Quoted,
    /// Starts `exe` with the path written bare (older builds, through `auto-launch`). Holds the
    /// same command with the path quoted and the arguments kept as they were.
    Unquoted { fixed: String },
    /// Anything else: another program, another install, or empty. Leave it alone.
    Other,
}

/// Classify a stored `Run` value for the program at `exe`.
///
/// An unquoted value cannot be split reliably in general (the path may hold spaces), so this only
/// recognises a value that begins with `exe` itself (compared case-insensitively, as Windows
/// does) followed by the end of the string or whitespace.
pub fn classify_run_value(value: &str, exe: &Path) -> RunValue {
    let Some(exe) = exe.to_str().filter(|e| !e.is_empty()) else {
        return RunValue::Other;
    };
    let value = value.trim();
    if let Some(rest) = value.strip_prefix('"') {
        let Some((quoted, _)) = rest.split_once('"') else {
            return RunValue::Other;
        };
        return if quoted.eq_ignore_ascii_case(exe) {
            RunValue::Quoted
        } else {
            RunValue::Other
        };
    }
    let Some(head) = value.get(..exe.len()) else {
        return RunValue::Other;
    };
    if !head.eq_ignore_ascii_case(exe) {
        return RunValue::Other;
    }
    let rest = &value[exe.len()..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        // `app.exe2`, or `app.exe.bak`: a different file that shares a prefix.
        return RunValue::Other;
    }
    RunValue::Unquoted {
        fixed: format!("\"{exe}\"{rest}"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use std::path::PathBuf;

    const SPACED: &str = r"C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe";

    #[test]
    fn quotes_a_path_with_spaces() {
        let cmd = run_command(Path::new(SPACED), &["--minimized"]).unwrap();
        assert_eq!(cmd, format!("\"{SPACED}\" --minimized"));
    }

    #[test]
    fn quotes_a_path_without_spaces_too() {
        let cmd = run_command(Path::new(r"C:\Apps\p.exe"), &[]).unwrap();
        assert_eq!(cmd, r#""C:\Apps\p.exe""#);
    }

    #[test]
    fn joins_several_arguments_and_quotes_those_with_spaces() {
        let cmd = run_command(Path::new(r"C:\p.exe"), &["--a", "two words", ""]).unwrap();
        assert_eq!(cmd, r#""C:\p.exe" --a "two words" """#);
    }

    #[test]
    fn rejects_characters_that_would_break_the_quoting() {
        assert_eq!(
            run_command(Path::new("C:\\a\"b.exe"), &[]),
            Err(RunCommandError::BadPath)
        );
        assert_eq!(
            run_command(Path::new(""), &[]),
            Err(RunCommandError::BadPath)
        );
        assert_eq!(
            run_command(Path::new(r"C:\p.exe"), &["--x=\"y\""]),
            Err(RunCommandError::BadArg)
        );
    }

    #[test]
    fn a_value_we_wrote_is_quoted() {
        let exe = PathBuf::from(SPACED);
        let value = run_command(&exe, &["--minimized"]).unwrap();
        assert_eq!(classify_run_value(&value, &exe), RunValue::Quoted);
    }

    #[test]
    fn quoted_comparison_ignores_case() {
        let value = format!("\"{}\" --minimized", SPACED.to_uppercase());
        assert_eq!(
            classify_run_value(&value, Path::new(SPACED)),
            RunValue::Quoted
        );
    }

    #[test]
    fn the_old_unquoted_value_is_found_and_fixed_keeping_its_arguments() {
        let value = format!("{SPACED} --minimized");
        assert_eq!(
            classify_run_value(&value, Path::new(SPACED)),
            RunValue::Unquoted {
                fixed: format!("\"{SPACED}\" --minimized"),
            }
        );
    }

    #[test]
    fn the_old_value_for_a_path_without_arguments_is_fixed() {
        // `auto-launch` wrote a trailing space when there were no arguments.
        let value = format!("{SPACED} ");
        let RunValue::Unquoted { fixed } = classify_run_value(&value, Path::new(SPACED)) else {
            panic!("expected an unquoted value");
        };
        assert_eq!(fixed, format!("\"{SPACED}\""));
    }

    #[test]
    fn unquoted_matching_ignores_case_and_keeps_the_real_path_spelling() {
        let value = format!("{} --minimized", SPACED.to_lowercase());
        let RunValue::Unquoted { fixed } = classify_run_value(&value, Path::new(SPACED)) else {
            panic!("expected an unquoted value");
        };
        assert_eq!(fixed, format!("\"{SPACED}\" --minimized"));
    }

    #[test]
    fn other_programs_and_lookalikes_are_left_alone() {
        let exe = Path::new(SPACED);
        assert_eq!(
            classify_run_value(r"C:\Other\thing.exe --minimized", exe),
            RunValue::Other
        );
        assert_eq!(
            classify_run_value(&format!("{SPACED}.bak --minimized"), exe),
            RunValue::Other
        );
        assert_eq!(
            classify_run_value(r#""C:\Other\thing.exe" --minimized"#, exe),
            RunValue::Other
        );
        assert_eq!(classify_run_value("", exe), RunValue::Other);
        assert_eq!(classify_run_value(r#""unterminated"#, exe), RunValue::Other);
    }

    #[test]
    fn short_or_non_ascii_values_do_not_panic() {
        // The slice at `exe.len()` must not land inside a multi-byte character.
        let exe = Path::new(r"C:\a.exe");
        assert_eq!(classify_run_value("é", exe), RunValue::Other);
        assert_eq!(classify_run_value(r"C:\ééé\a.exe", exe), RunValue::Other);
    }
}
