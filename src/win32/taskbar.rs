//! One overlay on the main window; Explorer owns its copy of the icon.
use std::{cell::Cell, sync::OnceLock};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::{
        Shell::{ITaskbarList3, TaskbarList},
        WindowsAndMessaging::{CreateIconFromResource, DestroyIcon, HICON, RegisterWindowMessageW},
    },
};
use windows::core::w;

thread_local! { static DOT: Cell<Option<u32>> = const { Cell::new(None) }; }

pub(super) fn button_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: the registered name is a static NUL-terminated string.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) })
}

fn dot(count: i64, accent: u32) -> Option<u32> {
    (count > 0).then_some(accent)
}

pub fn update(window: &gpui::Window, count: i64, accent: u32) {
    let next = dot(count, accent);
    if let Some(hwnd) = super::window_hwnd(window)
        && DOT.replace(next) != next
    {
        apply(HWND(hwnd as *mut _), next);
    }
}

pub(super) fn recreate(hwnd: HWND) {
    if let Some(accent) = DOT.get() {
        apply(hwnd, Some(accent));
    }
}

fn apply(hwnd: HWND, accent: Option<u32>) {
    // SAFETY: GPUI initialized COM on this UI thread, and hwnd is our window.
    // Explorer copies the icon during SetOverlayIcon; we destroy our handle after.
    let result = unsafe {
        (|| {
            let taskbar: ITaskbarList3 =
                CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            taskbar.HrInit()?;
            let icon = accent.map(dot_icon).transpose()?.unwrap_or_default();
            let result = taskbar.SetOverlayIcon(hwnd, icon, w!("Unread activity"));
            if !icon.is_invalid() {
                drop(DestroyIcon(icon));
            }
            result
        })()
    };
    match result {
        Ok(()) => log::debug!("taskbar unread dot: {}", accent.is_some()),
        Err(err) => log::debug!("taskbar overlay unavailable: {err}"),
    }
}

fn dot_icon(rgba: u32) -> windows::core::Result<HICON> {
    // 16x16 32-bit icon DIB: 40-byte header, BGRA XOR pixels and padded AND mask.
    let mut dib = [0; 40 + 16 * 16 * 4 + 16 * 4];
    for (offset, value) in [(0, 40), (4, 16), (8, 32), (12, 0x0020_0001_u32)] {
        dib[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let [r, g, b, _] = rgba.to_be_bytes();
    for y in 0..16 {
        for x in 0..16 {
            if (2 * x - 15_i32).pow(2) + (2 * y - 15_i32).pow(2) <= 100 {
                let start = 40 + 4 * usize::try_from(y * 16 + x).unwrap_or_default();
                dib[start..start + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    }
    // SAFETY: the buffer is a complete RT_ICON resource and lives for the call.
    unsafe { CreateIconFromResource(&dib, true, 0x0003_0000) }
}

#[cfg(test)]
#[test]
fn only_positive_unread_counts_show_the_accent_dot() {
    assert_eq!(dot(-1, 7), None);
    assert_eq!(dot(0, 7), None);
    assert_eq!(dot(1, 7), Some(7));
    assert_eq!(dot(i64::MAX, 7), Some(7));
}
