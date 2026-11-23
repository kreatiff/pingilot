//! The registry values behind "Start with Windows", behind safe wrappers.
//!
//! [`RegistryRunKey`] implements [`pingilot_core::autostart::StartupRegistry`] against
//! `HKEY_CURRENT_USER`. The rules (quoting, what to write and delete, the legacy fix-up) live
//! in `pingilot-core`; this file only reads, writes and deletes values.

use pingilot_core::autostart::{
    RUN_KEY, RegistryError, STARTUP_APPROVED_ENABLED, STARTUP_APPROVED_KEY, StartupRegistry,
};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR};

/// `HKCU` `Run` and `StartupApproved\Run` values.
pub struct RegistryRunKey {
    run_subkey: String,
    approved_subkey: String,
}

impl RegistryRunKey {
    /// The real keys Windows reads at sign-in and Task Manager's Startup tab shows.
    pub fn current_user() -> Self {
        Self::with_subkeys(RUN_KEY, STARTUP_APPROVED_KEY)
    }

    /// Other subkeys of `HKEY_CURRENT_USER`, for tests that must not touch the real entries.
    pub fn with_subkeys(run_subkey: &str, approved_subkey: &str) -> Self {
        Self {
            run_subkey: run_subkey.to_string(),
            approved_subkey: approved_subkey.to_string(),
        }
    }
}

fn describe(op: &str, code: WIN32_ERROR) -> RegistryError {
    RegistryError(format!("{op} failed (Windows error {})", code.0))
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    /// Open an existing subkey of `HKEY_CURRENT_USER`; `Ok(None)` when it does not exist.
    fn open(subkey: &str, access: REG_SAM_FLAGS) -> Result<Option<Self>, RegistryError> {
        let subkey = HSTRING::from(subkey);
        let mut key = HKEY::default();
        // SAFETY: `subkey` is a valid NUL-terminated UTF-16 string that outlives the call, and
        // `key` is a valid out pointer that receives the opened handle on success.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                access,
                &mut key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(describe("opening a registry key", status));
        }
        Ok(Some(Self(key)))
    }

    /// Open a subkey of `HKEY_CURRENT_USER`, creating it (and parents) when missing.
    fn create(subkey: &str) -> Result<Self, RegistryError> {
        let subkey = HSTRING::from(subkey);
        let mut key = HKEY::default();
        // SAFETY: `subkey` is a valid NUL-terminated UTF-16 string that outlives the call, and
        // `key` is a valid out pointer that receives the opened handle on success.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(describe("creating a registry key", status));
        }
        Ok(Self(key))
    }

    /// The raw bytes and type of a value; `None` when it does not exist.
    fn query(&self, name: &str) -> Result<Option<(REG_VALUE_TYPE, Vec<u8>)>, RegistryError> {
        let name = HSTRING::from(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        // SAFETY: `self.0` is an open key; `name` is NUL-terminated and outlives the call;
        // a null data pointer asks only for the size, written to `size`.
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(describe("reading a registry value", status));
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: as above; `data` has exactly `size` writable bytes and `size` is passed as
        // its capacity, so the call cannot write past the buffer.
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(describe("reading a registry value", status));
        }
        data.truncate(size as usize);
        Ok(Some((kind, data)))
    }

    fn set(&self, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<(), RegistryError> {
        let name = HSTRING::from(name);
        // SAFETY: `self.0` is an open key with `KEY_SET_VALUE`; `name` is NUL-terminated and
        // `data` is a valid slice, both alive for the call.
        let status =
            unsafe { RegSetValueExW(self.0, PCWSTR(name.as_ptr()), None, kind, Some(data)) };
        if status != ERROR_SUCCESS {
            return Err(describe("writing a registry value", status));
        }
        Ok(())
    }

    /// Delete a value; succeeds when it is already gone.
    fn delete(&self, name: &str) -> Result<(), RegistryError> {
        let name = HSTRING::from(name);
        // SAFETY: `self.0` is an open key with `KEY_SET_VALUE`; `name` is NUL-terminated and
        // outlives the call.
        let status = unsafe { RegDeleteValueW(self.0, PCWSTR(name.as_ptr())) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(describe("deleting a registry value", status));
        }
        Ok(())
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: `self.0` was opened by `RegOpenKeyExW` or `RegCreateKeyExW` and is closed
        // exactly once, here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// UTF-16 with a terminating NUL, as little-endian bytes (what `REG_SZ` stores).
fn to_reg_sz(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// A `REG_SZ` payload as text, cut at the first NUL. `None` for an odd byte count.
fn from_reg_sz(bytes: &[u8]) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

impl StartupRegistry for RegistryRunKey {
    fn run_value(&self, name: &str) -> Result<Option<String>, RegistryError> {
        let Some(key) = Key::open(&self.run_subkey, KEY_QUERY_VALUE)? else {
            return Ok(None);
        };
        Ok(key.query(name)?.and_then(|(kind, bytes)| {
            if kind == REG_SZ || kind == REG_EXPAND_SZ {
                from_reg_sz(&bytes)
            } else {
                None
            }
        }))
    }

    fn set_run_value(&self, name: &str, command: &str) -> Result<(), RegistryError> {
        Key::create(&self.run_subkey)?.set(name, REG_SZ, &to_reg_sz(command))
    }

    fn delete_run_value(&self, name: &str) -> Result<(), RegistryError> {
        match Key::open(&self.run_subkey, KEY_SET_VALUE)? {
            Some(key) => key.delete(name),
            None => Ok(()),
        }
    }

    fn set_startup_approved_enabled(&self, name: &str) -> Result<(), RegistryError> {
        Key::create(&self.approved_subkey)?.set(name, REG_BINARY, &STARTUP_APPROVED_ENABLED)
    }

    fn delete_startup_approved(&self, name: &str) -> Result<(), RegistryError> {
        match Key::open(&self.approved_subkey, KEY_SET_VALUE)? {
            Some(key) => key.delete(name),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use pingilot_core::autostart;
    use std::path::Path;
    use windows::Win32::System::Registry::RegDeleteKeyW;

    /// Throwaway keys under `HKCU\Software\Pingilot\Tests`, removed on drop, so the real `Run`
    /// key is never touched by a test.
    struct Scratch {
        parent: String,
        registry: RegistryRunKey,
    }

    impl Scratch {
        fn new() -> Self {
            let parent = format!(
                r"Software\Pingilot\Tests\run_key_{}_{:?}",
                std::process::id(),
                std::thread::current().id()
            )
            .replace(['(', ')'], "");
            let registry = RegistryRunKey::with_subkeys(
                &format!(r"{parent}\Run"),
                &format!(r"{parent}\Approved"),
            );
            Self { parent, registry }
        }

        fn delete_key(path: &str) {
            let path = HSTRING::from(path);
            // SAFETY: `path` is a valid NUL-terminated UTF-16 string that outlives the call.
            let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) };
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            Self::delete_key(&format!(r"{}\Run", self.parent));
            Self::delete_key(&format!(r"{}\Approved", self.parent));
            Self::delete_key(&self.parent);
            // Only succeed when empty, so a parallel test's keys are never removed.
            Self::delete_key(r"Software\Pingilot\Tests");
            Self::delete_key(r"Software\Pingilot");
        }
    }

    #[test]
    fn reg_sz_round_trips_with_spaces_quotes_and_non_ascii() {
        let text = "\"C:\\Users\\Jo Smith\\é\\app.exe\" --minimized";
        assert_eq!(from_reg_sz(&to_reg_sz(text)).as_deref(), Some(text));
        assert_eq!(from_reg_sz(&[0x41]), None);
    }

    #[test]
    fn enable_then_disable_leaves_no_values() {
        let scratch = Scratch::new();
        let exe = Path::new(r"C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe");
        let reg = &scratch.registry;

        assert_eq!(reg.run_value("Pingilot").unwrap(), None);
        autostart::enable(reg, "Pingilot", exe, &["--minimized"]).unwrap();
        assert_eq!(
            reg.run_value("Pingilot").unwrap().as_deref(),
            Some(r#""C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe" --minimized"#)
        );
        let approved = Key::open(&reg.approved_subkey, KEY_QUERY_VALUE)
            .unwrap()
            .unwrap()
            .query("Pingilot")
            .unwrap()
            .unwrap();
        assert_eq!(approved.0, REG_BINARY);
        assert_eq!(approved.1, STARTUP_APPROVED_ENABLED.to_vec());

        autostart::disable(reg, "Pingilot").unwrap();
        assert_eq!(reg.run_value("Pingilot").unwrap(), None);
        let approved = Key::open(&reg.approved_subkey, KEY_QUERY_VALUE)
            .unwrap()
            .unwrap();
        assert!(approved.query("Pingilot").unwrap().is_none());
        // Disabling again, and with the keys gone, is fine.
        autostart::disable(reg, "Pingilot").unwrap();
    }

    #[test]
    fn deleting_from_keys_that_do_not_exist_succeeds() {
        let scratch = Scratch::new();
        scratch.registry.delete_run_value("Pingilot").unwrap();
        scratch
            .registry
            .delete_startup_approved("Pingilot")
            .unwrap();
    }

    #[test]
    fn an_old_unquoted_value_is_requoted_in_place() {
        let scratch = Scratch::new();
        let reg = &scratch.registry;
        let exe = Path::new(r"C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe");
        reg.set_run_value(
            "Pingilot",
            r"C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe --minimized",
        )
        .unwrap();
        assert!(autostart::requote_legacy(reg, "Pingilot", exe).unwrap());
        assert_eq!(
            reg.run_value("Pingilot").unwrap().as_deref(),
            Some(r#""C:\Users\Jo Smith\AppData\Local\Pingilot\pingilot.exe" --minimized"#)
        );
    }
}
