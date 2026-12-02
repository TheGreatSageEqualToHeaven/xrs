//! Windows' own share sheet, which is what x-web's "Share via…" opens.
//!
//! The sheet is `WinRT`'s `DataTransferManager`, which desktop apps reach
//! through `IDataTransferManagerInterop::GetForWindow` (there is no
//! `CoreWindow` in a Win32 process) and show with
//! `ShowShareUIForWindow`. The data package carries the post's permalink as
//! its web link, plus a title and the post's text as the description, which is
//! what the sheet previews before the reader picks a target app.
//!
//! Every unsafe call in the project lives in this file, under one
//! `#[expect(unsafe_code)]`, because `WinRT` is called through raw COM
//! pointers; see the SAFETY comments on each block.

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::{TypedEventHandler, Uri};
use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::HSTRING;

/// Why the share sheet could not be shown.
#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    /// The window has no Win32 handle (only possible off Windows).
    #[error("the window has no Win32 handle")]
    NoWindow,
    /// The share UI is not available on this machine.
    #[error("the Windows share sheet is unavailable: {0}")]
    Unavailable(String),
    /// `WinRT` refused a step.
    #[error("the Windows share sheet failed: {0}")]
    Failed(String),
}

thread_local! {
    /// Keeps the manager alive while the sheet is open: `WinRT` delivers the
    /// request asynchronously, so dropping the manager here would cancel it.
    static MANAGER: std::cell::RefCell<Option<DataTransferManager>> =
        const { std::cell::RefCell::new(None) };

    /// Whether this thread's apartment is ready for `WinRT`. It is kept for
    /// the thread's life: the manager above and the sheet's asynchronous
    /// delivery outlive every call, so an apartment is never released here.
    static APARTMENT_READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes sure the UI thread has an apartment `WinRT` can use.
///
/// `RPC_E_CHANGED_MODE` means gpui (or another caller) already initialised
/// COM on this thread in its own model: that count belongs to that caller and
/// is left alone, unlike a failure, which is reported instead of ignored.
fn ensure_apartment() -> Result<(), ShareError> {
    APARTMENT_READY.with(|ready| {
        if ready.get() {
            return Ok(());
        }
        // SAFETY: RoInitialize only sets this thread's WinRT apartment and has
        // no other side effect; it is called at most once per thread because
        // the flag above records the answer.
        match unsafe { RoInitialize(RO_INIT_SINGLETHREADED) } {
            Ok(()) => {
                ready.set(true);
                Ok(())
            }
            Err(error) if error.code() == RPC_E_CHANGED_MODE => {
                ready.set(true);
                Ok(())
            }
            Err(error) => Err(ShareError::Unavailable(error.message())),
        }
    })
}

/// Shows Windows' share sheet for `url`.
///
/// Must be called on the UI thread (the `WinRT` manager is apartment-bound).
pub fn share(window: &Window, url: &str, title: &str, description: &str) -> Result<(), ShareError> {
    // The inherent `Window::window_handle` returns gpui's own id; the trait's
    // method returns the platform handle this needs.
    let handle = HasWindowHandle::window_handle(window)
        .map_err(|error| ShareError::Unavailable(error.to_string()))?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return Err(ShareError::NoWindow);
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
    let url = HSTRING::from(url);
    let title = HSTRING::from(title);
    let description = HSTRING::from(description);

    ensure_apartment()?;
    // SAFETY: the factory lookup only reads the class name; the resulting
    // pointer is an owned COM reference.
    let interop: IDataTransferManagerInterop =
        windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()
            .map_err(|error| ShareError::Unavailable(error.message()))?;
    // SAFETY: `hwnd` belongs to the live gpui window for the duration of the
    // call, and the returned manager is an owned reference anchored to it.
    let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd) }
        .map_err(|error| ShareError::Failed(error.message()))?;
    // SAFETY: the handler captures only owned HSTRINGs and returns its own
    // errors; `WinRT` owns the handler until the manager drops.
    manager
        .DataRequested(&TypedEventHandler::<
            DataTransferManager,
            DataRequestedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let request = args.Request()?;
            let data = request.Data()?;
            let properties = data.Properties()?;
            properties.SetTitle(&title)?;
            properties.SetDescription(&description)?;
            data.SetWebLink(&Uri::CreateUri(&url)?)?;
            Ok(())
        }))
        .map_err(|error| ShareError::Failed(error.message()))?;
    MANAGER.with(|slot| *slot.borrow_mut() = Some(manager.clone()));
    // SAFETY: the window is still alive and the manager was obtained for it;
    // the sheet is drawn by the shell on the caller's UI thread.
    unsafe { interop.ShowShareUIForWindow(hwnd) }
        .map_err(|error| ShareError::Failed(error.message()))
}
