//! Where `config.json` lives: `--config <path>` beats a `location.json` pointer in the default
//! data folder, which beats the default. A location that is not usable (a drive that is not
//! plugged in) falls back to the default and says so. SPEC "Config portability".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const POINTER_FILE: &str = "location.json";
pub const DEFAULT_FILE: &str = "config.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Default,
    Pointer,
    /// `--config` on the command line: not changeable from Settings.
    Flag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub path: PathBuf,
    pub source: Source,
    /// Why a chosen location was ignored.
    pub warning: Option<String>,
}

/// What the UI shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigLocation {
    pub path: String,
    pub default_path: String,
    pub source: Source,
    pub warning: Option<String>,
}

impl ConfigLocation {
    pub fn new(resolved: &Resolved, default_path: &Path) -> Self {
        Self {
            path: resolved.path.display().to_string(),
            default_path: default_path.display().to_string(),
            source: resolved.source,
            warning: resolved.warning.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Pointer {
    config_path: PathBuf,
}

/// `--config <path>` or `--config=<path>`.
pub fn parse_config_arg(args: &[String]) -> Option<PathBuf> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--config" {
            return iter.next().filter(|v| !v.is_empty()).map(PathBuf::from);
        }
        if let Some(value) = arg.strip_prefix("--config=") {
            return (!value.is_empty()).then(|| PathBuf::from(value));
        }
    }
    None
}

pub fn read_pointer(default_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(default_dir.join(POINTER_FILE)).ok()?;
    let pointer: Pointer = serde_json::from_str(&text).ok()?;
    Some(pointer.config_path)
}

/// Point at `target`, or remove the pointer (back to the default) for `None`.
pub fn write_pointer(default_dir: &Path, target: Option<&Path>) -> std::io::Result<()> {
    let file = default_dir.join(POINTER_FILE);
    match target {
        None => match std::fs::remove_file(&file) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        },
        Some(path) => {
            std::fs::create_dir_all(default_dir)?;
            let json = serde_json::to_vec_pretty(&Pointer {
                config_path: path.to_path_buf(),
            })?;
            std::fs::write(file, json)
        }
    }
}

/// Why `path` cannot hold the config, or `None` when it can.
pub fn unusable_reason(path: &Path) -> Option<String> {
    if path.is_dir() {
        return Some("it is a folder, not a file".into());
    }
    if path.exists() {
        return std::fs::File::open(path)
            .err()
            .map(|err| format!("it cannot be read ({err})"));
    }
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() && !parent.is_dir() => {
            Some("its folder does not exist".into())
        }
        _ => None,
    }
}

pub fn resolve(default_dir: &Path, args: &[String]) -> Resolved {
    let default_path = default_dir.join(DEFAULT_FILE);
    let (wanted, source) = match parse_config_arg(args) {
        Some(path) => (Some(path), Source::Flag),
        None => (read_pointer(default_dir), Source::Pointer),
    };
    let Some(path) = wanted else {
        return Resolved {
            path: default_path,
            source: Source::Default,
            warning: None,
        };
    };
    match unusable_reason(&path) {
        None => Resolved {
            path,
            source,
            warning: None,
        },
        Some(reason) => Resolved {
            warning: Some(format!(
                "The config location {} is not available ({reason}). Using the default location instead.",
                path.display()
            )),
            path: default_path,
            source: Source::Default,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_both_flag_spellings() {
        assert_eq!(
            parse_config_arg(&args(&["pingilot.exe", "--config", "D:\\c.json"])),
            Some(PathBuf::from("D:\\c.json"))
        );
        assert_eq!(
            parse_config_arg(&args(&["--minimized", "--config=D:\\c.json"])),
            Some(PathBuf::from("D:\\c.json"))
        );
        assert_eq!(parse_config_arg(&args(&["--config"])), None);
        assert_eq!(parse_config_arg(&args(&["--config="])), None);
        assert_eq!(parse_config_arg(&args(&["--minimized"])), None);
    }

    #[test]
    fn default_then_pointer_then_flag() {
        let dir = tempfile::tempdir().expect("tempdir");
        let elsewhere = tempfile::tempdir().expect("tempdir");
        let default_dir = dir.path();

        let r = resolve(default_dir, &[]);
        assert_eq!(r.path, default_dir.join("config.json"));
        assert_eq!(r.source, Source::Default);

        let pointed = elsewhere.path().join("mine.json");
        write_pointer(default_dir, Some(&pointed)).expect("pointer");
        let r = resolve(default_dir, &[]);
        assert_eq!(
            (r.path.clone(), r.source),
            (pointed.clone(), Source::Pointer)
        );

        let flagged = elsewhere.path().join("flag.json");
        let r = resolve(
            default_dir,
            &args(&["--config", flagged.to_str().expect("utf8")]),
        );
        assert_eq!((r.path, r.source), (flagged, Source::Flag));

        write_pointer(default_dir, None).expect("remove pointer");
        write_pointer(default_dir, None).expect("removing twice is fine");
        assert_eq!(resolve(default_dir, &[]).source, Source::Default);
    }

    #[test]
    fn an_unusable_location_falls_back_with_a_warning() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("no-such-drive").join("config.json");
        write_pointer(dir.path(), Some(&missing)).expect("pointer");
        let r = resolve(dir.path(), &[]);
        assert_eq!(r.path, dir.path().join("config.json"));
        assert_eq!(r.source, Source::Default);
        assert!(
            r.warning
                .is_some_and(|w| w.contains("folder does not exist"))
        );

        // A folder where a file is expected is unusable too.
        assert!(unusable_reason(dir.path()).is_some());
    }

    #[test]
    fn a_corrupt_pointer_is_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(POINTER_FILE), "{ nope").expect("write");
        assert_eq!(resolve(dir.path(), &[]).source, Source::Default);
    }
}
