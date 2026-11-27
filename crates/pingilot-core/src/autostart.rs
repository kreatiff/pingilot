//! "Start with Windows": what is written to the registry, and when.
//!
//! The registry itself is behind [`StartupRegistry`] (implemented in `pingilot-win`), so the
//! rules run on any OS and are tested with a fake. Two registry values are involved, both under
//! `HKCU`, both named after the app:
//!
//! - `Software\Microsoft\Windows\CurrentVersion\Run` holds the command line
//!   (see [`crate::app_dirs::run_command`]).
//! - `Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run` is the on/off
//!   switch Task Manager's Startup tab reads. Turning the setting off must remove it too, or
//!   the entry lingers in that tab and in `reg query`.

use std::path::Path;

use crate::app_dirs::{self, RunCommandError, RunValue};

/// `Run` key path, relative to `HKEY_CURRENT_USER`.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// `StartupApproved\Run` key path, relative to `HKEY_CURRENT_USER`.
pub const STARTUP_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// What Task Manager writes for "Enabled": a 12-byte `REG_BINARY`, first byte 2 (an even first
/// byte means enabled; the other eight bytes are a disable timestamp and stay zero).
pub const STARTUP_APPROVED_ENABLED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The flag the autostart entry passes, so the app can tell a sign-in launch from a click.
pub const MINIMIZED_ARG: &str = "--minimized";

/// A failed registry call, as text (the OS error is all a user can act on).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct RegistryError(pub String);

/// Why turning autostart on or off failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AutostartError {
    #[error("the program path cannot be used in a start-up command: {0}")]
    Command(#[from] RunCommandError),
    #[error("registry: {0}")]
    Registry(#[from] RegistryError),
}

/// The two values, read and written by name. Every `delete_*` succeeds when the value is
/// already gone.
pub trait StartupRegistry {
    /// The string in the `Run` key, or `None` when the value does not exist (or is not a string).
    fn run_value(&self, name: &str) -> Result<Option<String>, RegistryError>;
    fn set_run_value(&self, name: &str, command: &str) -> Result<(), RegistryError>;
    fn delete_run_value(&self, name: &str) -> Result<(), RegistryError>;
    /// Write [`STARTUP_APPROVED_ENABLED`] under `name`, creating the key if needed.
    fn set_startup_approved_enabled(&self, name: &str) -> Result<(), RegistryError>;
    fn delete_startup_approved(&self, name: &str) -> Result<(), RegistryError>;
}

/// Turn "Start with Windows" on: write the quoted command and mark it enabled for Task Manager.
pub fn enable(
    registry: &dyn StartupRegistry,
    name: &str,
    exe: &Path,
    args: &[&str],
) -> Result<(), AutostartError> {
    let command = app_dirs::run_command(exe, args)?;
    registry.set_run_value(name, &command)?;
    registry.set_startup_approved_enabled(name)?;
    Ok(())
}

/// Turn it off: remove both values. Both deletions are attempted even if the first fails, and
/// the first error is the one reported.
pub fn disable(registry: &dyn StartupRegistry, name: &str) -> Result<(), AutostartError> {
    let run = registry.delete_run_value(name);
    let approved = registry.delete_startup_approved(name);
    run?;
    approved?;
    Ok(())
}

/// Older builds wrote the program path without quotes. If the stored value starts this program
/// with a bare path, rewrite it quoted (arguments kept) and return `true`. A missing value, an
/// already quoted one, or one that starts something else is left untouched.
pub fn requote_legacy(
    registry: &dyn StartupRegistry,
    name: &str,
    exe: &Path,
) -> Result<bool, AutostartError> {
    let Some(value) = registry.run_value(name)? else {
        return Ok(false);
    };
    match app_dirs::classify_run_value(&value, exe) {
        RunValue::Unquoted { fixed } => {
            registry.set_run_value(name, &fixed)?;
            Ok(true)
        }
        RunValue::Quoted | RunValue::Other => Ok(false),
    }
}

/// Point the entry at `exe` when it starts some other copy of the program (a dev build, or an
/// older install elsewhere), keeping it on. Returns `true` when it rewrote the value.
///
/// The caller decides when this copy may claim the entry: only the installed copy, and only
/// while "Start with Windows" is on. A missing entry is left missing (the setting decides
/// whether one exists), and an entry already starting `exe` is left as it is.
pub fn claim(
    registry: &dyn StartupRegistry,
    name: &str,
    exe: &Path,
    args: &[&str],
) -> Result<bool, AutostartError> {
    let Some(value) = registry.run_value(name)? else {
        return Ok(false);
    };
    match app_dirs::classify_run_value(&value, exe) {
        RunValue::Quoted => Ok(false),
        RunValue::Unquoted { .. } | RunValue::Other => {
            enable(registry, name, exe, args)?;
            Ok(true)
        }
    }
}

/// Whether `exe` is an installed copy: the NSIS installer puts `uninstall.exe` beside it, and a
/// build under `target\` has none.
pub fn is_installed_copy(exe: &Path) -> bool {
    exe.parent()
        .is_some_and(|dir| dir.join("uninstall.exe").is_file())
}

#[cfg(test)]
mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// An in-memory registry; `fail_*` make a call fail so error paths can be tested.
    #[derive(Default)]
    pub struct FakeRegistry {
        pub run: RefCell<BTreeMap<String, String>>,
        pub approved: RefCell<BTreeMap<String, Vec<u8>>>,
        pub fail_delete_run: bool,
        pub fail_delete_approved: bool,
        pub fail_set_run: bool,
    }

    impl StartupRegistry for FakeRegistry {
        fn run_value(&self, name: &str) -> Result<Option<String>, RegistryError> {
            Ok(self.run.borrow().get(name).cloned())
        }
        fn set_run_value(&self, name: &str, command: &str) -> Result<(), RegistryError> {
            if self.fail_set_run {
                return Err(RegistryError("set failed".into()));
            }
            self.run.borrow_mut().insert(name.into(), command.into());
            Ok(())
        }
        fn delete_run_value(&self, name: &str) -> Result<(), RegistryError> {
            if self.fail_delete_run {
                return Err(RegistryError("delete run failed".into()));
            }
            self.run.borrow_mut().remove(name);
            Ok(())
        }
        fn set_startup_approved_enabled(&self, name: &str) -> Result<(), RegistryError> {
            self.approved
                .borrow_mut()
                .insert(name.into(), STARTUP_APPROVED_ENABLED.to_vec());
            Ok(())
        }
        fn delete_startup_approved(&self, name: &str) -> Result<(), RegistryError> {
            if self.fail_delete_approved {
                return Err(RegistryError("delete approved failed".into()));
            }
            self.approved.borrow_mut().remove(name);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::fake::FakeRegistry;
    use super::*;
    use std::path::PathBuf;

    const EXE: &str = r"C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe";

    fn exe() -> PathBuf {
        PathBuf::from(EXE)
    }

    #[test]
    fn enable_writes_the_quoted_command_and_the_approved_flag() {
        let reg = FakeRegistry::default();
        enable(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap();
        assert_eq!(
            reg.run.borrow().get("Pingilot").unwrap(),
            &format!("\"{EXE}\" --minimized")
        );
        assert_eq!(
            reg.approved.borrow().get("Pingilot").unwrap(),
            &STARTUP_APPROVED_ENABLED.to_vec()
        );
    }

    #[test]
    fn enable_twice_leaves_one_value() {
        let reg = FakeRegistry::default();
        enable(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap();
        enable(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap();
        assert_eq!(reg.run.borrow().len(), 1);
        assert_eq!(reg.approved.borrow().len(), 1);
    }

    #[test]
    fn enable_with_an_unusable_path_writes_nothing() {
        let reg = FakeRegistry::default();
        let err = enable(&reg, "Pingilot", Path::new("C:\\a\"b.exe"), &[]).unwrap_err();
        assert!(matches!(err, AutostartError::Command(_)));
        assert!(reg.run.borrow().is_empty());
        assert!(reg.approved.borrow().is_empty());
    }

    #[test]
    fn a_failed_run_write_does_not_mark_it_approved() {
        let reg = FakeRegistry {
            fail_set_run: true,
            ..FakeRegistry::default()
        };
        assert!(enable(&reg, "Pingilot", &exe(), &[]).is_err());
        assert!(reg.approved.borrow().is_empty());
    }

    #[test]
    fn disable_removes_both_values() {
        let reg = FakeRegistry::default();
        enable(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap();
        disable(&reg, "Pingilot").unwrap();
        assert!(reg.run.borrow().is_empty());
        assert!(reg.approved.borrow().is_empty());
    }

    #[test]
    fn disable_when_nothing_is_stored_is_fine() {
        let reg = FakeRegistry::default();
        disable(&reg, "Pingilot").unwrap();
    }

    #[test]
    fn disable_only_touches_its_own_name() {
        let reg = FakeRegistry::default();
        enable(&reg, "Pingilot", &exe(), &[]).unwrap();
        enable(&reg, "Other", Path::new(r"C:\o.exe"), &[]).unwrap();
        disable(&reg, "Pingilot").unwrap();
        assert!(reg.run.borrow().contains_key("Other"));
        assert!(reg.approved.borrow().contains_key("Other"));
    }

    #[test]
    fn disable_removes_the_approved_flag_even_when_the_run_delete_fails() {
        let reg = FakeRegistry {
            fail_delete_run: true,
            ..FakeRegistry::default()
        };
        enable(&reg, "Pingilot", &exe(), &[]).unwrap();
        let err = disable(&reg, "Pingilot").unwrap_err();
        assert_eq!(err.to_string(), "registry: delete run failed");
        assert!(reg.approved.borrow().is_empty());
    }

    #[test]
    fn disable_reports_a_failed_approved_delete() {
        let reg = FakeRegistry {
            fail_delete_approved: true,
            ..FakeRegistry::default()
        };
        enable(&reg, "Pingilot", &exe(), &[]).unwrap();
        assert!(disable(&reg, "Pingilot").is_err());
        assert!(reg.run.borrow().is_empty());
    }

    #[test]
    fn requote_fixes_an_old_unquoted_value() {
        let reg = FakeRegistry::default();
        reg.run
            .borrow_mut()
            .insert("Pingilot".into(), format!("{EXE} --minimized"));
        assert!(requote_legacy(&reg, "Pingilot", &exe()).unwrap());
        assert_eq!(
            reg.run.borrow().get("Pingilot").unwrap(),
            &format!("\"{EXE}\" --minimized")
        );
        // Running it again changes nothing.
        assert!(!requote_legacy(&reg, "Pingilot", &exe()).unwrap());
    }

    #[test]
    fn requote_does_not_create_or_touch_other_values() {
        let reg = FakeRegistry::default();
        assert!(!requote_legacy(&reg, "Pingilot", &exe()).unwrap());
        assert!(reg.run.borrow().is_empty());
        assert!(reg.approved.borrow().is_empty());

        reg.run.borrow_mut().insert(
            "Pingilot".into(),
            r"C:\Elsewhere\pingilot.exe --minimized".into(),
        );
        assert!(!requote_legacy(&reg, "Pingilot", &exe()).unwrap());
        assert_eq!(
            reg.run.borrow().get("Pingilot").unwrap(),
            r"C:\Elsewhere\pingilot.exe --minimized"
        );
    }

    #[test]
    fn requote_leaves_the_approved_flag_alone() {
        let reg = FakeRegistry::default();
        reg.run
            .borrow_mut()
            .insert("Pingilot".into(), format!("{EXE} --minimized"));
        reg.approved
            .borrow_mut()
            .insert("Pingilot".into(), vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        requote_legacy(&reg, "Pingilot", &exe()).unwrap();
        // The user turned it off in Task Manager; fixing the path must not switch it back on.
        assert_eq!(reg.approved.borrow().get("Pingilot").unwrap()[0], 3);
    }

    const DEV_EXE: &str = r"H:\dev\pingilot\target\release\pingilot.exe";

    #[test]
    fn claim_repoints_an_entry_that_starts_another_copy() {
        let reg = FakeRegistry::default();
        enable(&reg, "Pingilot", Path::new(DEV_EXE), &[MINIMIZED_ARG]).unwrap();
        assert!(claim(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap());
        assert_eq!(
            reg.run.borrow().get("Pingilot").unwrap(),
            &format!("\"{EXE}\" --minimized")
        );
        assert_eq!(
            reg.approved.borrow().get("Pingilot").unwrap(),
            &STARTUP_APPROVED_ENABLED.to_vec()
        );
    }

    #[test]
    fn claim_leaves_an_entry_already_starting_this_copy() {
        let reg = FakeRegistry::default();
        reg.run
            .borrow_mut()
            .insert("Pingilot".into(), format!("\"{EXE}\" --minimized"));
        assert!(!claim(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap());
        // Not re-marked approved: a user who disabled it in Task Manager keeps that choice.
        assert!(reg.approved.borrow().is_empty());
    }

    #[test]
    fn claim_never_creates_a_missing_entry() {
        let reg = FakeRegistry::default();
        assert!(!claim(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).unwrap());
        assert!(reg.run.borrow().is_empty());
        assert!(reg.approved.borrow().is_empty());
    }

    #[test]
    fn claim_reports_a_failed_write() {
        let reg = FakeRegistry::default();
        reg.run
            .borrow_mut()
            .insert("Pingilot".into(), format!("\"{DEV_EXE}\" --minimized"));
        let reg = FakeRegistry {
            fail_set_run: true,
            ..reg
        };
        assert!(claim(&reg, "Pingilot", &exe(), &[MINIMIZED_ARG]).is_err());
    }

    #[test]
    fn installed_copy_is_the_one_with_an_uninstaller_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pingilot.exe");
        std::fs::write(&exe, b"").unwrap();
        assert!(!is_installed_copy(&exe));
        std::fs::write(dir.path().join("uninstall.exe"), b"").unwrap();
        assert!(is_installed_copy(&exe));
        assert!(!is_installed_copy(Path::new("pingilot.exe")));
    }
}
