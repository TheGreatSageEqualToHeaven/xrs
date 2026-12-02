//! The Win32 calls the shell needs outside gpui: the single-instance mutex,
//! raising our own window, a native crash alert and the image file picker.
//!
//! The project denies unsafe code by policy. These operations are raw Win32 C
//! (and COM) calls with no safe wrapper in std, so this module is the
//! documented exception: every block names the contract it relies on. Only
//! handles this process created, or the hwnd it published for itself, are
//! touched.

#![expect(
    unsafe_code,
    reason = "the Win32 mutex, focus, crash alert and file dialog APIs have no safe std equivalent"
)]

/// The one executable allowed to forward a link to the running shell: the app
/// itself, started again for a deep link or a toast activation.
const LINK_SENDER_IMAGE: &str = "xrs.exe";

/// Whether a `WM_COPYDATA` link came from an `xrs.exe` in this executable's
/// own directory.
///
/// The path is the image the sending process was started from, so another
/// program (or a copy planted elsewhere) never matches, whatever it looks up
/// in the window marker. Both paths compare case-insensitively, as Windows
/// file names do.
fn sender_is_ours(sender: &str, ours: &str) -> bool {
    let sender = std::path::Path::new(sender);
    let ours = std::path::Path::new(ours);
    let Some(name) = sender.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !LINK_SENDER_IMAGE.eq_ignore_ascii_case(name) {
        return false;
    }
    match (sender.parent(), ours.parent()) {
        (Some(sender_dir), Some(our_dir)) => sender_dir
            .to_string_lossy()
            .eq_ignore_ascii_case(&our_dir.to_string_lossy()),
        _ => false,
    }
}

/// `path` as Windows sees it, so the two spellings one executable can have
/// (`C:\Apps\xrs.exe` and `\\?\C:\Apps\xrs.exe`) compare equal.
pub(crate) fn resolved_image(path: &std::path::Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

/// Whether the window handle a `WM_COPYDATA` names as its sender belongs to
/// this application.
fn sender_allowed(sender: isize, image: impl Fn(isize) -> Option<String>) -> bool {
    if sender == 0 {
        return false;
    }
    let Some(sender) = image(sender) else {
        return false;
    };
    let Ok(ours) = std::env::current_exe() else {
        return false;
    };
    sender_is_ours(
        &resolved_image(std::path::Path::new(&sender)),
        &resolved_image(&ours),
    )
}

/// Most pending links a shell keeps; a flood of launches cannot grow it.
const MAX_QUEUED_LINKS: usize = 32;

/// Pushes `link`, dropping the oldest when the queue is full; true when one
/// was dropped.
fn queue_link(links: &mut Vec<String>, link: String) -> bool {
    let dropped = links.len() >= MAX_QUEUED_LINKS;
    if dropped {
        links.remove(0);
    }
    links.push(link);
    dropped
}

#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
pub use taskbar::update as update_unread_overlay;
#[cfg(not(windows))]
pub fn update_unread_overlay(_window: &gpui::Window, _count: i64, _accent: u32) {}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use parking_lot::Mutex;
    use windows::Win32::Foundation::{
        HWND as LinkHwnd, LPARAM as LinkLparam, LRESULT as LinkLresult, WPARAM as LinkWparam,
    };
    use windows::Win32::System::Com::{
        COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::Shell::{
        DefSubclassProc, SetCurrentProcessExplicitAppUserModelID, SetWindowSubclass,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA, WM_SETTINGCHANGE, WM_THEMECHANGED,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_UNAWARE,
        GetAwarenessFromDpiAwarenessContext, GetThreadDpiAwarenessContext,
        SetProcessDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId,
        HWND_MESSAGE, IsIconic, IsWindow, MB_ICONERROR, MB_OK, MessageBoxW, SW_RESTORE,
        SetForegroundWindow, ShowWindow, WS_POPUP,
    };

    /// This thread's COM apartment, entered for one call and released when it
    /// drops.
    ///
    /// A worker thread that talks to `WinRT` needs one, and so does a shell
    /// object taken through COM. `RPC_E_CHANGED_MODE` means another caller
    /// (gpui, the share sheet) already gave the thread an apartment: that
    /// caller owns the matching release, so this guard stays unowned and its
    /// `Drop` leaves the count alone.
    pub struct Apartment {
        /// Whether this call set the apartment; only then does it release it.
        owned: bool,
    }

    impl Apartment {
        /// The multi-threaded apartment a short-lived worker thread uses.
        pub fn multi_threaded() -> Self {
            Self::enter(COINIT_MULTITHREADED)
        }

        /// The single-threaded apartment a UI-thread shell object needs.
        pub fn single_threaded() -> Self {
            Self::enter(COINIT_APARTMENTTHREADED)
        }

        fn enter(model: COINIT) -> Self {
            // SAFETY: CoInitializeEx only sets this thread's apartment model
            // and the call has no other side effect; Drop releases it exactly
            // when this call set it.
            let owned = unsafe { CoInitializeEx(None, model) }.is_ok();
            Self { owned }
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            if !self.owned {
                return;
            }
            // SAFETY: this guard's enter set the apartment and this is its
            // one matching release.
            unsafe {
                CoUninitialize();
            }
        }
    }

    /// The mutex handle that keeps this process the only instance; dropped when
    /// the process exits.
    #[derive(Debug)]
    pub struct Instance {
        handle: isize,
    }

    impl Drop for Instance {
        fn drop(&mut self) {
            if self.handle == 0 {
                return;
            }
            // SAFETY: the handle came from CreateMutexW and is closed once.
            unsafe {
                CloseHandle(self.handle as *mut c_void);
            }
        }
    }

    /// NUL-terminated UTF-16 for the W APIs.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Claims the named mutex. Returns the held instance, or None when another
    /// process already holds it.
    pub fn claim(name: &str) -> Option<Instance> {
        let name = wide(name);
        // SAFETY: a null security descriptor inherits the default, and the
        // name is a valid NUL-terminated UTF-16 string for the call.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            log::warn!("could not create the single-instance mutex");
            return Some(Instance { handle: 0 });
        }
        // SAFETY: no Win32 call ran between CreateMutexW and this read, so the
        // thread's last error is the mutex creation result.
        let created = unsafe { GetLastError() };
        if created == ERROR_ALREADY_EXISTS {
            // SAFETY: handle is a valid mutex handle from CreateMutexW.
            unsafe {
                CloseHandle(handle);
            }
            return None;
        }
        Some(Instance {
            handle: handle as isize,
        })
    }

    /// Whether the handle names a live window.
    pub fn is_window(hwnd: isize) -> bool {
        // SAFETY: IsWindow only reads the window table; any value is accepted.
        unsafe { IsWindow(hwnd as HWND) != 0 }
    }

    /// The process that owns the window, when it is live.
    pub fn owner_pid(hwnd: isize) -> Option<u32> {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        if !is_window(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        // SAFETY: the window is live and pid points at a writable u32.
        unsafe {
            GetWindowThreadProcessId(hwnd as HWND, &raw mut pid);
        }
        (pid != 0).then_some(pid)
    }

    /// Raises our window: restores it when minimised and brings it to the front.
    pub fn focus(hwnd: isize) -> bool {
        if !is_window(hwnd) {
            return false;
        }
        // SAFETY: this is a live window of the current user's session.
        unsafe {
            if IsIconic(hwnd as HWND) != 0 {
                ShowWindow(hwnd as HWND, SW_RESTORE);
            }
            SetForegroundWindow(hwnd as HWND) != 0
        }
    }

    /// A native error alert, used only from the panic hook in release builds
    /// (a dialog cannot be drawn by the crashed UI thread).
    pub fn message_box(title: &str, text: &str) {
        let title = wide(title);
        let text = wide(text);
        // SAFETY: both buffers are valid NUL-terminated UTF-16 that outlive the
        // call, and no owner window is wanted.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    /// Opens Windows' own image picker over `hwnd` and returns the file the
    /// viewer chose.
    ///
    /// The dialog is the system `IFileOpenDialog` in file-open mode with the
    /// Edit profile extension filter. It runs its own modal message loop, so it
    /// blocks the caller until it closes; `None` means the viewer cancelled (or
    /// the dialog could not start).
    pub fn open_image_dialog(
        hwnd: isize,
        title: &str,
        filter_name: &str,
        filter_spec: &str,
    ) -> Option<std::path::PathBuf> {
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::core::w;
        if hwnd == 0 {
            return None;
        }
        // The arrays must outlive the dialog call below.
        let name_wide: Vec<u16> = filter_name.encode_utf16().chain(Some(0)).collect();
        let spec_wide: Vec<u16> = filter_spec.encode_utf16().chain(Some(0)).collect();
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: windows::core::PCWSTR(name_wide.as_ptr()),
                pszSpec: windows::core::PCWSTR(spec_wide.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("All files"),
                pszSpec: w!("*.*"),
            },
        ];
        // SAFETY: every call below is a COM call on the UI thread. The dialog
        // is created, configured, shown and dropped on this thread; the
        // returned shell item and its display name are interface/CoTaskMem
        // objects owned by the caller, released here once.
        // CoInitializeEx may answer RPC_E_CHANGED_MODE when gpui (or the WinRT
        // share sheet) already initialised COM in another model; that is fine
        // for this STA object, and CoUninitialize only runs after a successful
        // initialisation.
        unsafe {
            let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let chosen = pick_with(&filters, hwnd, title);
            if initialised {
                CoUninitialize();
            }
            chosen
        }
    }

    /// The composer's media picker: the same file-open dialog, allowing more
    /// than one file (a post may carry up to four photos). Returns every file
    /// the viewer picked, in the dialog's order; an empty list means cancel.
    pub fn open_media_dialog(
        hwnd: isize,
        title: &str,
        filter_name: &str,
        filter_spec: &str,
    ) -> Vec<std::path::PathBuf> {
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::core::w;
        if hwnd == 0 {
            return Vec::new();
        }
        let name_wide: Vec<u16> = filter_name.encode_utf16().chain(Some(0)).collect();
        let spec_wide: Vec<u16> = filter_spec.encode_utf16().chain(Some(0)).collect();
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: windows::core::PCWSTR(name_wide.as_ptr()),
                pszSpec: windows::core::PCWSTR(spec_wide.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("All files"),
                pszSpec: w!("*.*"),
            },
        ];
        // SAFETY: the same COM contract as open_image_dialog; the dialog lives
        // for this call and its shell items are read before it drops.
        unsafe {
            let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let chosen = pick_many_with(&filters, hwnd, title);
            if initialised {
                CoUninitialize();
            }
            chosen
        }
    }

    /// The multi-select dialog, split out like `pick_with`.
    fn pick_many_with(
        filters: &[windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC],
        hwnd: isize,
        title: &str,
    ) -> Vec<std::path::PathBuf> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
        use windows::Win32::UI::Shell::{
            FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
            FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
        };
        use windows::core::HSTRING;
        // SAFETY: COM is initialised on this thread by the caller.
        unsafe {
            let dialog: IFileOpenDialog =
                match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                    Ok(dialog) => dialog,
                    Err(error) => {
                        log::warn!("media picker: CoCreateInstance failed: {error:?}");
                        return Vec::new();
                    }
                };
            if let Err(error) = dialog.SetFileTypes(filters) {
                log::warn!("media picker: SetFileTypes failed: {error:?}");
                return Vec::new();
            }
            if let Err(error) = dialog.SetTitle(&HSTRING::from(title)) {
                log::warn!("media picker: SetTitle failed: {error:?}");
            }
            if let Err(error) = dialog.SetOptions(
                FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_ALLOWMULTISELECT,
            ) {
                log::warn!("media picker: SetOptions failed: {error:?}");
            }
            if let Err(error) = dialog.Show(Some(HWND(hwnd as *mut c_void))) {
                log::debug!("media picker closed: {error:?}");
                return Vec::new();
            }
            let results = match dialog.GetResults() {
                Ok(results) => results,
                Err(error) => {
                    log::warn!("media picker: GetResults failed: {error:?}");
                    return Vec::new();
                }
            };
            let count = results.GetCount().unwrap_or(0);
            let mut paths = Vec::with_capacity(count as usize);
            for index in 0..count {
                let Ok(item) = results.GetItemAt(index) else {
                    continue;
                };
                let Ok(name) = item.GetDisplayName(SIGDN_FILESYSPATH) else {
                    continue;
                };
                let text = name.to_string().unwrap_or_default();
                CoTaskMemFree(Some(name.0.cast::<c_void>()));
                if !text.is_empty() {
                    paths.push(std::path::PathBuf::from(text));
                }
            }
            paths
        }
    }

    /// The dialog itself, split out so the unsafe block above stays small.
    fn pick_with(
        filters: &[windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC],
        hwnd: isize,
        title: &str,
    ) -> Option<std::path::PathBuf> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
        use windows::Win32::UI::Shell::{
            FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FileOpenDialog,
            IFileOpenDialog, SIGDN_FILESYSPATH,
        };
        use windows::core::HSTRING;
        // SAFETY: COM is initialised on this thread by the caller; the dialog
        // lives for this function only.
        unsafe {
            let dialog: IFileOpenDialog =
                match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                    Ok(dialog) => dialog,
                    Err(error) => {
                        log::warn!("photo picker: CoCreateInstance failed: {error:?}");
                        return None;
                    }
                };
            if let Err(error) = dialog.SetFileTypes(filters) {
                log::warn!("photo picker: SetFileTypes failed: {error:?}");
                return None;
            }
            if let Err(error) = dialog.SetTitle(&HSTRING::from(title)) {
                log::warn!("photo picker: SetTitle failed: {error:?}");
            }
            if let Err(error) =
                dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM)
            {
                log::warn!("photo picker: SetOptions failed: {error:?}");
            }
            if let Err(error) = dialog.Show(Some(HWND(hwnd as *mut c_void))) {
                log::debug!("photo picker closed: {error:?}");
                return None;
            }
            let item = match dialog.GetResult() {
                Ok(item) => item,
                Err(error) => {
                    log::warn!("photo picker: GetResult failed: {error:?}");
                    return None;
                }
            };
            let name = match item.GetDisplayName(SIGDN_FILESYSPATH) {
                Ok(name) => name,
                Err(error) => {
                    log::warn!("photo picker: GetDisplayName failed: {error:?}");
                    return None;
                }
            };
            let text = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0.cast::<c_void>()));
            (!text.is_empty()).then(|| std::path::PathBuf::from(text))
        }
    }

    /// The window's rectangle on the screen, in physical pixels, as Windows
    /// has it now: the frame the web window centres over.
    pub fn window_rect(hwnd: isize) -> Option<(f32, f32, f32, f32)> {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
        if !is_window(hwnd) {
            return None;
        }
        let mut rect = RECT::default();
        // SAFETY: the window is live and rect is a writable RECT.
        if unsafe { GetWindowRect(hwnd as HWND, &raw mut rect) } == 0 {
            return None;
        }
        Some((
            rect.left as f32,
            rect.top as f32,
            (rect.right - rect.left) as f32,
            (rect.bottom - rect.top) as f32,
        ))
    }

    /// The native handle of a live gpui window.
    pub fn window_hwnd(window: &gpui::Window) -> Option<isize> {
        use raw_window_handle::RawWindowHandle;
        let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
            _ => None,
        }
    }

    /// Identifies an xrs link payload inside `WM_COPYDATA` ("xrs1").
    const LINK_TAG: usize = 0x7872_7331;
    /// The subclass id the link handler installs under.
    const LINK_SUBCLASS: usize = 0x7872_7331;
    /// Longest link accepted from another process; anything larger is dropped.
    const MAX_LINK_BYTES: usize = 8 * 1024;
    /// Longest a second launch waits for the first window to take its link.
    const LINK_TIMEOUT_MS: u32 = 2_000;

    /// Links forwarded by a second launch, waiting for the shell's poll.
    static PENDING_LINKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Set by the window subclass when Windows tells every window that a
    /// system setting changed; the shell drains it on a slow tick.
    static SETTINGS_CHANGED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    /// The window subclass that receives `WM_COPYDATA` link payloads.
    ///
    /// Runs on the UI thread inside the window's message loop: it only copies
    /// the string into the queue and returns TRUE, so the app never sees the
    /// message and nothing here can unwind into the window procedure.
    unsafe extern "system" fn link_messages(
        hwnd: LinkHwnd,
        message: u32,
        wparam: LinkWparam,
        lparam: LinkLparam,
        _id: usize,
        _data: usize,
    ) -> LinkLresult {
        if message != 0 && message == super::taskbar::button_created() {
            super::taskbar::recreate(hwnd);
        }
        if message == WM_SETTINGCHANGE || message == WM_THEMECHANGED {
            SETTINGS_CHANGED.store(true, std::sync::atomic::Ordering::Relaxed);
            // SAFETY: chaining with the same arguments is the subclass contract.
            return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
        }
        if message == WM_COPYDATA {
            // Anyone can read the window marker and send a "link", so the
            // sender's own image is checked before the payload is looked at.
            let trusted = super::sender_allowed(wparam.0.cast_signed(), sender_image);
            // SAFETY: for WM_COPYDATA the sender keeps the COPYDATASTRUCT
            // and its payload alive until this returns.
            let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if trusted && copy.dwData == LINK_TAG && !copy.lpData.is_null() {
                let len = copy.cbData as usize;
                if len > 0 && len <= MAX_LINK_BYTES {
                    // SAFETY: the sender guarantees cbData readable bytes.
                    let bytes =
                        unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), len) };
                    if let Some(link) = crate::single_instance::decode_link(bytes) {
                        push_link(link);
                    }
                }
            } else if !trusted {
                log::warn!("dropped a link from another program");
            }
            return LinkLresult(1);
        }
        // SAFETY: chaining to the previous subclass or window proc with the
        // same arguments is what the subclass contract requires.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    /// Queues one forwarded link, warning when the queue was full.
    fn push_link(link: String) {
        if super::queue_link(&mut PENDING_LINKS.lock(), link) {
            log::warn!("the link queue was full; dropped the oldest");
        }
    }

    /// Installs the `WM_COPYDATA` handler on our own window.
    pub fn subclass_links(hwnd: isize) -> bool {
        // SAFETY: hwnd is the window this process created and the callback is
        // a valid extern "system" function; the subclass lives until the
        // window is destroyed.
        let installed = unsafe {
            SetWindowSubclass(
                LinkHwnd(hwnd as *mut c_void),
                Some(link_messages),
                LINK_SUBCLASS,
                0,
            )
        };
        installed.as_bool()
    }

    /// A hidden message-only window owned by this process, so a forwarded link
    /// can name a sender Windows traces back to this executable.
    struct Sender(HWND);

    impl Sender {
        fn create() -> Option<Self> {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title: Vec<u16> = "xrs link sender\0".encode_utf16().collect();
            // SAFETY: a system class needs no registration, the parent is the
            // message-only pseudo-window and the style asks for nothing; Drop
            // destroys the handle.
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            (!hwnd.is_null()).then_some(Self(hwnd))
        }
    }

    impl Drop for Sender {
        fn drop(&mut self) {
            // SAFETY: the handle is this process's own message-only window and
            // is not used again after Drop.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    /// The executable behind the window handle a `WM_COPYDATA` names as its
    /// sender; `None` when the window or its process cannot be opened.
    fn sender_image(sender: isize) -> Option<String> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let mut pid = 0u32;
        // SAFETY: the handle is the sender's own window, alive for the call,
        // and pid is a valid out-parameter.
        let thread = unsafe { GetWindowThreadProcessId(sender as HWND, &raw mut pid) };
        if thread == 0 || pid == 0 {
            return None;
        }
        // SAFETY: a read-only query of a live process id is what the access
        // right allows; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut len = u32::try_from(buffer.len()).ok()?;
        // SAFETY: the buffer is writable for len UTF-16 units, and the call
        // reports how many it wrote.
        let queried =
            unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len) };
        // SAFETY: the handle came from OpenProcess above and is not reused.
        // The result is a plain status flag; the handle is released either way.
        unsafe {
            CloseHandle(process);
        }
        if queried == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(
            &buffer[..usize::try_from(len).ok()?],
        ))
    }

    /// Sends a link payload to our running window; true when it was accepted.
    pub fn send_link(hwnd: isize, payload: &[u8]) -> bool {
        if payload.len() > MAX_LINK_BYTES {
            return false;
        }
        // A sender window names this process, which the receiver checks before
        // it reads the payload.
        let Some(sender) = Sender::create() else {
            log::warn!("could not create a window to send the link from");
            return false;
        };
        let mut data = COPYDATASTRUCT {
            dwData: LINK_TAG,
            cbData: u32::try_from(payload.len()).unwrap_or(u32::MAX),
            lpData: payload.as_ptr().cast_mut().cast(),
        };
        let mut answer = 0usize;
        // SAFETY: WM_COPYDATA copies the payload synchronously before it
        // returns, the stack frame and the caller's bytes live for the call,
        // and the wait is bounded so a hung first instance cannot freeze this
        // launch.
        let sent = unsafe {
            SendMessageTimeoutW(
                LinkHwnd(hwnd as *mut c_void),
                WM_COPYDATA,
                LinkWparam(sender.0 as usize),
                LinkLparam((&raw mut data) as isize),
                SMTO_ABORTIFHUNG,
                LINK_TIMEOUT_MS,
                Some(&raw mut answer),
            )
        };
        if sent.0 == 0 {
            log::warn!("the running window did not answer the forwarded link");
            return false;
        }
        answer == 1
    }

    /// Whether Windows reported a system-setting change since the last call.
    pub fn take_settings_changed() -> bool {
        SETTINGS_CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// Drains the links forwarded to this window.
    pub fn take_pending_links() -> Vec<String> {
        std::mem::take(&mut *PENDING_LINKS.lock())
    }

    /// Declares the process per-monitor v2 DPI aware unless the manifest
    /// already did.
    ///
    /// `gpui-pre` links a `PerMonitorV2` manifest into every binary (see
    /// `resources/windows/gpui.manifest.xml`), so the check normally answers
    /// before the call: the syscall would then fail with access denied. This is
    /// the fallback for a build whose manifest step was stripped, which would
    /// otherwise leave the window bitmap-stretched at 125% and 150%.
    ///
    /// Must run before the first window exists. Returns whether it set the
    /// awareness itself.
    pub fn ensure_per_monitor_dpi() -> bool {
        // SAFETY: both calls read or set process-wide DPI awareness state and
        // borrow nothing; no window exists yet, which is what Windows requires.
        unsafe {
            let context = GetThreadDpiAwarenessContext();
            if GetAwarenessFromDpiAwarenessContext(context) != DPI_AWARENESS_UNAWARE {
                return false;
            }
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0
        }
    }
    /// Gives the process a stable taskbar identity, so the pinned icon and
    /// the thumbnail tooltip group under xrs instead of the executable path.
    /// Set before any window exists; a jump list would hang off the same id.
    pub fn set_app_user_model_id(id: &str) -> bool {
        let id = wide(id);
        // SAFETY: the id is a valid NUL-terminated UTF-16 string for the call.
        let result =
            unsafe { SetCurrentProcessExplicitAppUserModelID(windows::core::PCWSTR(id.as_ptr())) };
        result.is_ok()
    }

    /// Registers this app's AUMID with the shell under HKCU, so a toast the
    /// process raises is attributed to xrs instead of being dropped: the key
    /// carries the display name and the icon the notification header shows.
    /// Idempotent and per user; no elevation. Returns whether it was written.
    pub fn register_app_user_model_id(id: &str, exe: &std::path::Path) -> bool {
        let key = wide(&format!("Software\\Classes\\AppUserModelId\\{id}"));
        let mut handle: HKEY = std::ptr::null_mut();
        let mut disposition = 0u32;
        // SAFETY: HKEY_CURRENT_USER and the key path are valid for the call;
        // the out pointers refer to live locals.
        let opened = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &raw mut handle,
                &raw mut disposition,
            )
        };
        if opened != 0 {
            return false;
        }
        let icon = exe.to_string_lossy();
        let mut written = true;
        for (name, value) in [("DisplayName", "xrs"), ("IconUri", icon.as_ref())] {
            let name = wide(name);
            let data = wide(value);
            // SAFETY: the UTF-16 buffer is readable for its length in bytes
            // and borrowed for the call; handle is open for writing.
            let bytes =
                unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
            // SAFETY: handle came from RegCreateKeyExW and the name and data
            // pointers are valid for the call.
            let result = unsafe {
                RegSetValueExW(
                    handle,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    bytes.as_ptr(),
                    u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                )
            };
            written &= result == 0;
        }
        // SAFETY: handle came from RegCreateKeyExW and is closed once.
        unsafe {
            RegCloseKey(handle);
        }
        written
    }

    /// The job object this app keeps helper processes in; created once and
    /// held for the process's life, so Windows ends the helpers when it does.
    static HELPER_JOB: Mutex<isize> = Mutex::new(0);

    /// Puts a freshly spawned helper into the app's job object, which Windows
    /// ends when the app exits (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`): closing
    /// xrs closes its web window instead of leaving a helper behind, and a
    /// crash ends it too. Helpers the helper starts (the `WebView2` runtime)
    /// inherit the job.
    ///
    /// Returns whether the process was joined; a helper that already finished
    /// answers false without a warning.
    pub fn keep_with_app(child: &mut std::process::Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        let mut job = HELPER_JOB.lock();
        if *job == 0 {
            // SAFETY: a null security descriptor inherits the default, the job
            // has no name, and the handle is kept for the process's life.
            let created = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if created.is_null() {
                log::warn!("could not create the helper job object");
                return false;
            }
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the job handle came from CreateJobObjectW and limits is
            // a live struct of the size declared to the call.
            let configured = unsafe {
                SetInformationJobObject(
                    created,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(0),
                )
            };
            if configured == 0 {
                log::warn!("could not arm the helper job object");
                // SAFETY: the handle came from CreateJobObjectW and is closed
                // once, since it is not kept.
                unsafe {
                    CloseHandle(created);
                }
                return false;
            }
            *job = created as isize;
        }
        // A helper that handed its page over and exited has nothing to keep.
        if child.try_wait().ok().flatten().is_some() {
            return false;
        }
        // SAFETY: the child handle is this process's own spawned process and
        // the job handle was created above.
        let assigned = unsafe { AssignProcessToJobObject(*job as _, child.as_raw_handle().cast()) };
        if assigned == 0 {
            if child.try_wait().ok().flatten().is_none() {
                log::warn!("could not keep the helper with the app; it may outlive xrs");
            }
            return false;
        }
        true
    }

    /// Whether the window in front belongs to this process. A poll result is
    /// not worth a toast when the person is already looking at xrs.
    pub fn foreground_is_ours() -> bool {
        // SAFETY: both calls only read the current foreground window and the
        // process id behind it.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &raw mut pid);
            pid == std::process::id()
        }
    }

    /// Writes the per-user protocol registration under HKCU: only the keys
    /// the protocol module builds.
    pub fn register_protocol(exe: &std::path::Path) -> Result<(), String> {
        register_scheme(crate::protocol::registration(exe))
    }

    /// Registers the internal protocol used for native toast activation.
    pub fn register_toast_protocol(exe: &std::path::Path) -> Result<(), String> {
        register_scheme(crate::protocol::toast_registration(exe))
    }

    fn register_scheme(entries: Vec<crate::protocol::Entry>) -> Result<(), String> {
        for entry in entries {
            let key = wide(entry.key);
            let mut handle: HKEY = std::ptr::null_mut();
            let mut disposition = 0u32;
            // SAFETY: HKEY_CURRENT_USER and the key path are valid for the
            // call; the out pointers refer to live locals.
            let opened = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    0,
                    std::ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_WRITE,
                    std::ptr::null(),
                    &raw mut handle,
                    &raw mut disposition,
                )
            };
            if opened != 0 {
                return Err(format!("could not open {}", entry.key));
            }
            for value in &entry.values {
                let name = value.name.map(wide);
                let data = wide(&value.data);
                // SAFETY: the UTF-16 buffer is readable for its length in
                // bytes and borrowed for the duration of the call.
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2)
                };
                let name_ptr: *const u16 = name.as_ref().map_or(std::ptr::null(), Vec::as_ptr);
                // SAFETY: handle is open for writing; the name and data
                // pointers are valid for the call.
                let written = unsafe {
                    RegSetValueExW(
                        handle,
                        name_ptr,
                        0,
                        REG_SZ,
                        bytes.as_ptr(),
                        u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                    )
                };
                if written != 0 {
                    // SAFETY: handle came from RegCreateKeyExW and is closed once.
                    unsafe {
                        RegCloseKey(handle);
                    }
                    return Err(format!(
                        "could not write {} under {}",
                        value_name(value.name),
                        entry.key
                    ));
                }
            }
            // SAFETY: handle came from RegCreateKeyExW and is closed once.
            unsafe {
                RegCloseKey(handle);
            }
        }
        Ok(())
    }

    /// Removes the scheme key and everything below it.
    pub fn unregister_protocol() -> Result<(), String> {
        let key = wide(crate::protocol::ROOT_KEY);
        // SAFETY: HKEY_CURRENT_USER and the key path are valid for the call;
        // RegDeleteTreeW removes the subtree xrs created.
        let removed = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
        // 2 is ERROR_FILE_NOT_FOUND: nothing to remove is success here.
        if removed == 0 || removed == 2 {
            Ok(())
        } else {
            Err(format!("could not remove the scheme (error {removed})"))
        }
    }

    /// Whether this account already maps the scheme to xrs.
    pub fn protocol_registered() -> bool {
        let key = wide(crate::protocol::ROOT_KEY);
        let mut handle: HKEY = std::ptr::null_mut();
        // SAFETY: HKEY_CURRENT_USER and the key path are valid; handle is a
        // live local out pointer.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                KEY_READ,
                &raw mut handle,
            )
        };
        if opened != 0 {
            return false;
        }
        let name = wide("URL Protocol");
        let mut kind = 0u32;
        let mut data = [0u8; 4];
        let mut size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        // SAFETY: handle is open for reading and the buffers are live locals
        // sized by size.
        let found = unsafe {
            RegQueryValueExW(
                handle,
                name.as_ptr(),
                std::ptr::null(),
                &raw mut kind,
                data.as_mut_ptr(),
                &raw mut size,
            )
        };
        // SAFETY: handle came from RegOpenKeyExW and is closed once.
        unsafe {
            RegCloseKey(handle);
        }
        found == 0
    }

    /// A value's name for an error message.
    fn value_name(name: Option<&'static str>) -> &'static str {
        name.unwrap_or("(default)")
    }
}

#[cfg(not(windows))]
mod imp {
    /// There is no COM apartment to enter off Windows.
    pub struct Apartment;

    impl Apartment {
        pub fn multi_threaded() -> Self {
            Self
        }

        pub fn single_threaded() -> Self {
            Self
        }
    }

    /// No single-instance rule outside Windows.
    #[derive(Debug)]
    pub struct Instance;

    pub fn claim(_name: &str) -> Option<Instance> {
        Some(Instance)
    }

    pub fn is_window(_hwnd: isize) -> bool {
        false
    }

    pub fn owner_pid(_hwnd: isize) -> Option<u32> {
        None
    }

    pub fn focus(_hwnd: isize) -> bool {
        false
    }

    pub fn message_box(_title: &str, _text: &str) {}

    pub fn window_hwnd(_window: &gpui::Window) -> Option<isize> {
        None
    }

    pub fn window_rect(_hwnd: isize) -> Option<(f32, f32, f32, f32)> {
        None
    }

    pub fn open_image_dialog(
        _hwnd: isize,
        _title: &str,
        _filter_name: &str,
        _filter_spec: &str,
    ) -> Option<std::path::PathBuf> {
        None
    }

    pub fn open_media_dialog(
        _hwnd: isize,
        _title: &str,
        _filter_name: &str,
        _filter_spec: &str,
    ) -> Vec<std::path::PathBuf> {
        Vec::new()
    }

    pub fn subclass_links(_hwnd: isize) -> bool {
        false
    }

    pub fn send_link(_hwnd: isize, _payload: &[u8]) -> bool {
        false
    }

    pub fn take_pending_links() -> Vec<String> {
        Vec::new()
    }

    /// No window messages exist off Windows, so no setting change is ever seen.
    pub fn take_settings_changed() -> bool {
        false
    }

    pub fn ensure_per_monitor_dpi() -> bool {
        false
    }

    pub fn register_protocol(_exe: &std::path::Path) -> Result<(), String> {
        Err(String::from(
            "the xrs: scheme can only be registered on Windows",
        ))
    }

    pub fn register_toast_protocol(_exe: &std::path::Path) -> Result<(), String> {
        Err(String::from(
            "toast activation is unavailable on this platform",
        ))
    }

    pub fn unregister_protocol() -> Result<(), String> {
        Ok(())
    }

    pub fn protocol_registered() -> bool {
        false
    }

    pub fn register_app_user_model_id(_id: &str, _exe: &std::path::Path) -> bool {
        false
    }

    pub fn foreground_is_ours() -> bool {
        true
    }

    pub fn keep_with_app(_child: &mut std::process::Child) -> bool {
        false
    }
}

pub use imp::*;

#[cfg(test)]
mod sender_tests {
    use super::{MAX_QUEUED_LINKS, queue_link, sender_is_ours};

    #[test]
    fn the_link_queue_keeps_the_newest_links_and_drops_the_oldest() {
        let mut links: Vec<String> = (0..MAX_QUEUED_LINKS).map(|ix| ix.to_string()).collect();
        assert!(
            queue_link(&mut links, String::from("new")),
            "a full queue drops one"
        );
        assert_eq!(links.len(), MAX_QUEUED_LINKS);
        assert_eq!(links.first().map(String::as_str), Some("1"));
        assert_eq!(links.last().map(String::as_str), Some("new"));
        // Below the cap nothing is dropped.
        let mut short = vec![String::from("a")];
        assert!(!queue_link(&mut short, String::from("b")));
        assert_eq!(short, ["a", "b"]);
    }

    #[test]
    fn only_this_apps_own_executable_may_forward_a_link() {
        let ours = r"C:\Users\me\AppData\Local\Programs\xrs\xrs.exe";
        assert!(sender_is_ours(ours, ours));
        assert!(
            sender_is_ours(r"c:\users\me\appdata\local\programs\xrs\XRS.EXE", ours),
            "Windows file names compare without case"
        );
        assert!(!sender_is_ours(r"C:\Windows\System32\xrs.exe", ours,));
        assert!(!sender_is_ours(
            r"C:\Users\me\AppData\Local\Programs\xrs\xrs-login.exe",
            ours,
        ));
        assert!(!sender_is_ours(
            r"C:\Users\me\AppData\Local\Programs\xrs\other.exe",
            ours
        ));
        assert!(!sender_is_ours("", ours));
    }
}

#[cfg(all(test, windows))]
mod tests {
    /// The binary links gpui-pre's `PerMonitorV2` manifest, so asking for the
    /// awareness finds it already set and leaves the process alone. A build
    /// that lost the manifest resource fails here, before it ships blurry.
    #[test]
    fn the_manifest_already_made_us_per_monitor_aware() {
        assert!(!super::ensure_per_monitor_dpi());
    }
}
