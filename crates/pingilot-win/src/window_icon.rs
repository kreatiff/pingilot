//! The main window's large icon, which the taskbar button shows.
//!
//! Tauri's window icon sets only `ICON_SMALL` (tao's `with_window_icon`), and the window class
//! has no icon. An installed copy hides that gap: Windows takes its taskbar icon from the
//! Start-menu shortcut that carries the same AppUserModelID. A copy started straight from its
//! exe (a build folder, later portable mode) has no shortcut to fall back on, so its taskbar
//! button had no icon. [`set_large_icon_from_exe`] sets `ICON_BIG` from the icon that
//! `tauri-build` embeds in the exe, which fixes both cases.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, ICON_BIG, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CYICON,
    SendMessageW, WM_SETICON,
};
use windows::core::PCWSTR;

/// The resource ID `tauri-build` (2.6) gives the app icon: `set_icon_with_id(.., "32512")`.
const APP_ICON_RESOURCE_ID: u16 = 32512;

/// Why the large icon could not be set.
#[derive(Debug, thiserror::Error)]
pub enum WindowIconError {
    #[error("could not get this program's module handle: {0}")]
    Module(windows::core::Error),
    #[error("the program has no embedded app icon: {0}")]
    Load(windows::core::Error),
}

/// Set the window's `ICON_BIG` to the app icon embedded in the running exe, at the system's
/// large-icon size. `hwnd` is the top-level window handle as an integer (`window.hwnd()?.0`).
pub fn set_large_icon_from_exe(hwnd: isize) -> Result<(), WindowIconError> {
    // SAFETY: a null name asks for the handle of the running exe; nothing is borrowed.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(WindowIconError::Module)?;
    // SAFETY: plain metric queries with no pointers.
    let (cx, cy) = unsafe { (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)) };
    // SAFETY: `module` is this exe's handle, valid for the life of the process. The name is an
    // integer resource ID (MAKEINTRESOURCEW), which `LoadImageW` never dereferences. With
    // `LR_SHARED` the system owns the icon, so it is never destroyed here and stays valid for
    // as long as the window uses it.
    let icon = unsafe {
        LoadImageW(
            Some(module.into()),
            PCWSTR(usize::from(APP_ICON_RESOURCE_ID) as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_SHARED,
        )
    }
    .map_err(WindowIconError::Load)?;
    // SAFETY: `WM_SETICON` only stores the icon handle on the window; an invalid `hwnd` makes
    // the call fail without touching memory. `icon` is a valid shared icon (see above).
    unsafe {
        SendMessageW(
            HWND(hwnd as *mut core::ffi::c_void),
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
    }
    Ok(())
}
