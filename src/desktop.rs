//! Screenshot/test aid: `XRS_DESKTOP=<n>` moves this process's main window to
//! the n-th Windows virtual desktop (1-based) right after it opens, so test
//! runs don't pop up on the desktop the user is working on.
//!
//! The desktop ids come from the shell's `VirtualDesktopIDs` registry value
//! (16-byte GUIDs in desktop order); the move is the documented
//! `IVirtualDesktopManager::MoveWindowToDesktop`, which only accepts windows
//! owned by the calling process.

#![expect(
    unsafe_code,
    reason = "IVirtualDesktopManager and the registry read are COM/Win32 calls with no safe std wrapper"
)]

use std::sync::atomic::{AtomicBool, Ordering};

/// Parses `XRS_DESKTOP` into a 0-based desktop index.
fn wanted_index(value: Option<&str>) -> Option<usize> {
    value?.trim().parse::<usize>().ok()?.checked_sub(1)
}

/// Splits the registry blob into 16-byte GUID chunks and picks one.
fn guid_bytes(blob: &[u8], index: usize) -> Option<[u8; 16]> {
    blob.as_chunks::<16>().0.get(index).copied()
}

static DONE: AtomicBool = AtomicBool::new(false);

/// The window's own virtual desktop, as its 0-based index in the shell's
/// desktop list; `None` when its id cannot be read or is not in the list.
///
/// This is how the app tells the web window which desktop to open on: the
/// helper reads the same registry list `XRS_DESKTOP` is counted against, so
/// the id travels as an index.
pub fn current_index(hwnd: isize) -> Option<usize> {
    let id = imp::window_desktop_id(hwnd).ok()?;
    let blob = imp::desktop_ids().ok()?;
    index_of(&blob, id)
}

/// The 0-based index of the desktop whose 16-byte id is `id`, or `None`.
fn index_of(blob: &[u8], id: [u8; 16]) -> Option<usize> {
    (0..blob.len() / 16).find(|&index| guid_bytes(blob, index) == Some(id))
}

/// Moves the window once per process when `XRS_DESKTOP` asks for it.
pub fn apply_once(window: &gpui::Window) {
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(index) = wanted_index(crate::dev_aid::value("XRS_DESKTOP").as_deref()) else {
        return;
    };
    let Some(hwnd) = crate::win32::window_hwnd(window) else {
        return;
    };
    match imp::move_to(hwnd, index) {
        Ok(()) => log::info!("moved window to virtual desktop {}", index + 1),
        Err(error) => log::warn!("XRS_DESKTOP={}: {error}", index + 1),
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
    use windows::core::GUID;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    pub fn desktop_ids() -> Result<Vec<u8>, String> {
        let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops");
        let name = wide("VirtualDesktopIDs");
        let mut blob = vec![0_u8; 16 * 64];
        let mut size = u32::try_from(blob.len()).map_err(|e| e.to_string())?;
        // SAFETY: key/name are NUL-terminated UTF-16 that outlive the call;
        // blob is writable for `size` bytes and size is updated in place.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                blob.as_mut_ptr().cast::<c_void>(),
                &raw mut size,
            )
        };
        if status != 0 {
            return Err(format!("VirtualDesktopIDs not readable (status {status})"));
        }
        blob.truncate(size as usize);
        Ok(blob)
    }

    /// The desktop a window of this process sits on, as its 16-byte id.
    pub fn window_desktop_id(hwnd: isize) -> Result<[u8; 16], String> {
        // gpui normally gave this thread its apartment already; the guard
        // then owns nothing and releases nothing.
        let _apartment = crate::win32::Apartment::single_threaded();
        // SAFETY: COM calls on the UI thread; hwnd is this process's own live
        // window, the GUID out-parameter is written by the call, and GUID is
        // repr(C) with exactly the 16 bytes read back.
        unsafe {
            let manager: IVirtualDesktopManager =
                CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL)
                    .map_err(|e| format!("VirtualDesktopManager: {e:?}"))?;
            let guid = manager
                .GetWindowDesktopId(HWND(hwnd as *mut c_void))
                .map_err(|e| format!("GetWindowDesktopId: {e:?}"))?;
            Ok(std::ptr::read((&raw const guid).cast::<[u8; 16]>()))
        }
    }

    pub fn move_to(hwnd: isize, index: usize) -> Result<(), String> {
        let blob = desktop_ids()?;
        let bytes = super::guid_bytes(&blob, index)
            .ok_or_else(|| format!("only {} virtual desktop(s) exist", blob.len() / 16))?;
        // The registry stores GUIDs in their in-memory (mixed-endian) layout,
        // which is exactly GUID's field layout on little-endian Windows.
        let guid = GUID {
            data1: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            data2: u16::from_le_bytes([bytes[4], bytes[5]]),
            data3: u16::from_le_bytes([bytes[6], bytes[7]]),
            data4: [
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ],
        };
        // gpui normally gave this thread its apartment already; the guard
        // then owns nothing and releases nothing.
        let _apartment = crate::win32::Apartment::single_threaded();
        // SAFETY: COM calls on the UI thread; the manager is dropped here and
        // hwnd is this process's own live window.
        unsafe {
            let manager: IVirtualDesktopManager =
                CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL)
                    .map_err(|e| format!("VirtualDesktopManager: {e:?}"))?;
            manager
                .MoveWindowToDesktop(HWND(hwnd as *mut c_void), &raw const guid)
                .map_err(|e| format!("MoveWindowToDesktop: {e:?}"))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn move_to(_hwnd: isize, _index: usize) -> Result<(), String> {
        Err("virtual desktops are Windows-only".to_owned())
    }

    pub fn desktop_ids() -> Result<Vec<u8>, String> {
        Err("virtual desktops are Windows-only".to_owned())
    }

    pub fn window_desktop_id(_hwnd: isize) -> Result<[u8; 16], String> {
        Err("virtual desktops are Windows-only".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{guid_bytes, index_of, wanted_index};

    #[test]
    fn the_desktop_index_is_one_based() {
        assert_eq!(wanted_index(Some("2")), Some(1));
        assert_eq!(wanted_index(Some(" 1 ")), Some(0));
        assert_eq!(wanted_index(Some("0")), None);
        assert_eq!(wanted_index(Some("x")), None);
        assert_eq!(wanted_index(None), None);
    }

    #[test]
    fn guids_are_sixteen_byte_chunks() {
        let blob: Vec<u8> = (0..32).collect();
        assert_eq!(guid_bytes(&blob, 1).map(|g| g[0]), Some(16));
        assert_eq!(guid_bytes(&blob, 2), None);
    }

    #[test]
    fn a_desktops_index_is_found_by_its_id() {
        // Three desktops, each id repeating its own index.
        let blob: Vec<u8> = (0..3_u8).flat_map(|index| [index; 16]).collect();
        assert_eq!(index_of(&blob, [0; 16]), Some(0));
        assert_eq!(index_of(&blob, [1; 16]), Some(1));
        assert_eq!(index_of(&blob, [2; 16]), Some(2));
        // An id no desktop carries, and a blob with no room for one.
        assert_eq!(index_of(&blob, [7; 16]), None);
        assert_eq!(index_of(&[], [0; 16]), None);
        // A trailing partial chunk is not a desktop.
        assert_eq!(index_of(&blob[..40], [2; 16]), None);
    }
}
