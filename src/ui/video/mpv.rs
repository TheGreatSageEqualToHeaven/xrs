//! Dynamically loaded libmpv playback API.

use anyhow::{Context, Result, anyhow};
use libloading::Library;
use std::ffi::{CString, c_char, c_int, c_void};

type Create = unsafe extern "C" fn() -> *mut c_void;
type Initialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type SetOption = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type Command = unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int;
type GetProperty = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type GetPropertyString = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char;
type Free = unsafe extern "C" fn(*mut c_void);
type Destroy = unsafe extern "C" fn(*mut c_void);
type RenderCreate =
    unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *const RenderParam) -> c_int;
type RenderFrame = unsafe extern "C" fn(*mut c_void, *const RenderParam) -> c_int;
type RenderFree = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}

/// One libmpv instance. The optional runtime stays loaded until the player is dropped.
pub struct Mpv {
    library: Library,
    handle: *mut c_void,
    render: *mut c_void,
}

impl Mpv {
    /// Checks that the optional DLL can be loaded before constructing a player view.
    pub fn ensure_available() -> Result<()> {
        drop(load_library()?);
        Ok(())
    }

    /// Starts playback with libmpv's software render API.
    pub fn open(url: &str, looping: bool, muted: bool) -> Result<Self> {
        let library = load_library()?;
        // SAFETY: these function pointers are obtained from libmpv and kept alive in this object.
        let create: Create = unsafe { *library.get(b"mpv_create\0")? };
        // SAFETY: function signature follows the libmpv public C API.
        let initialize: Initialize = unsafe { *library.get(b"mpv_initialize\0")? };
        // SAFETY: function signature follows the libmpv public C API.
        let set_option: SetOption = unsafe { *library.get(b"mpv_set_option_string\0")? };
        // SAFETY: function signature follows the libmpv public C API.
        let command: Command = unsafe { *library.get(b"mpv_command\0")? };
        // SAFETY: render API symbols follow the libmpv public render header.
        let render_create: RenderCreate = unsafe { *library.get(b"mpv_render_context_create\0")? };
        // SAFETY: mpv_create returns an owned handle or null.
        let handle = unsafe { create() };
        if handle.is_null() {
            return Err(anyhow!("libmpv could not create a player"));
        }
        let mut player = Self {
            library,
            handle,
            render: std::ptr::null_mut(),
        };
        player.option(set_option, "terminal", "no")?;
        player.option(set_option, "vo", "libmpv")?;
        player.option(
            set_option,
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        )?;
        player.option(set_option, "loop-file", if looping { "inf" } else { "no" })?;
        player.option(set_option, "mute", if muted { "yes" } else { "no" })?;
        // SAFETY: the handle is valid and initialization is called once.
        let status = unsafe { initialize(handle) };
        if status < 0 {
            return Err(anyhow!("libmpv initialization failed with code {status}"));
        }
        let api_type = b"sw\0";
        let create_params = [
            RenderParam {
                kind: 1,
                data: api_type.as_ptr().cast_mut().cast(),
            },
            RenderParam {
                kind: 0,
                data: std::ptr::null_mut(),
            },
        ];
        let mut render = std::ptr::null_mut();
        // SAFETY: render parameters point to valid API type data and a null terminator.
        let status = unsafe { render_create(&raw mut render, handle, create_params.as_ptr()) };
        if status < 0 || render.is_null() {
            return Err(anyhow!(
                "libmpv software renderer creation failed with code {status}"
            ));
        }
        player.render = render;
        let loadfile = CString::new("loadfile")?;
        let target = CString::new(url)?;
        let replace = CString::new("replace")?;
        let args = [
            loadfile.as_ptr(),
            target.as_ptr(),
            replace.as_ptr(),
            std::ptr::null(),
        ];
        // SAFETY: the NUL-terminated list and strings remain alive during this call.
        let status = unsafe { command(handle, args.as_ptr()) };
        if status < 0 {
            return Err(anyhow!("libmpv failed to load media with code {status}"));
        }
        Ok(player)
    }

    /// Renders one frame into tightly packed BGR0 bytes at the requested dimensions.
    pub fn render_frame(&self, width: u32, height: u32) -> Result<Vec<u8>> {
        let render: RenderFrame =
            // SAFETY: render symbol belongs to the still-loaded libmpv library.
            unsafe { *self.library.get(b"mpv_render_context_render\0")? };
        let stride: c_int = width
            .checked_mul(4)
            .and_then(|value| value.try_into().ok())
            .context("video frame stride is too large")?;
        let width: c_int = width.try_into().context("video frame width is too large")?;
        let height: c_int = height
            .try_into()
            .context("video frame height is too large")?;
        let frame_bytes = usize::try_from(stride)
            .context("video frame stride cannot be represented")?
            .saturating_mul(usize::try_from(height).context("video frame height is invalid")?);
        let mut pixels = vec![0_u8; frame_bytes];
        let size = [width, height];
        let format = b"bgr0\0";
        let output_stride = stride;
        let params = [
            RenderParam {
                kind: 17,
                data: (&raw const size).cast_mut().cast(),
            },
            RenderParam {
                kind: 18,
                data: format.as_ptr().cast_mut().cast(),
            },
            RenderParam {
                kind: 19,
                data: (&raw const output_stride).cast_mut().cast(),
            },
            RenderParam {
                kind: 20,
                data: pixels.as_mut_ptr().cast(),
            },
            RenderParam {
                kind: 0,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: render context is valid and all parameters point to live frame buffers.
        let status = unsafe { render(self.render, params.as_ptr()) };
        if status < 0 {
            return Err(anyhow!("libmpv frame rendering failed with code {status}"));
        }
        Ok(pixels)
    }

    /// Sends a small command such as pause, mute, or an absolute seek to mpv.
    pub fn command(&self, arguments: &[&str]) -> Result<()> {
        let command: Command =
            // SAFETY: command symbol belongs to the live libmpv library.
            unsafe { *self.library.get(b"mpv_command\0")? };
        let values: Vec<CString> = arguments
            .iter()
            .map(|argument| CString::new(*argument))
            .collect::<std::result::Result<_, _>>()?;
        let mut pointers: Vec<*const c_char> = values.iter().map(|value| value.as_ptr()).collect();
        pointers.push(std::ptr::null());
        // SAFETY: arguments are nul-terminated, and their strings outlive this call.
        let status = unsafe { command(self.handle, pointers.as_ptr()) };
        if status < 0 {
            return Err(anyhow!("libmpv command failed with code {status}"));
        }
        Ok(())
    }

    /// Reads one playback clock property without blocking for an update.
    pub fn property_double(&self, name: &str) -> Result<Option<f64>> {
        let get: GetProperty =
            // SAFETY: property symbol belongs to the live libmpv library.
            unsafe { *self.library.get(b"mpv_get_property\0")? };
        let name = CString::new(name)?;
        let mut value = 0.0_f64;
        // SAFETY: the output points to a live f64 matching MPV_FORMAT_DOUBLE.
        let status = unsafe { get(self.handle, name.as_ptr(), 5, (&raw mut value).cast()) };
        if status < 0 {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    }

    /// Reads one string property without blocking for an update.
    pub fn property_string(&self, name: &str) -> Result<Option<String>> {
        let get: GetPropertyString =
            // SAFETY: property symbol belongs to the live libmpv library.
            unsafe { *self.library.get(b"mpv_get_property_string\0")? };
        let free: Free =
            // SAFETY: free symbol belongs to the live libmpv library.
            unsafe { *self.library.get(b"mpv_free\0")? };
        let name = CString::new(name)?;
        // SAFETY: the handle is valid and the string is owned by mpv until freed.
        let value = unsafe { get(self.handle, name.as_ptr()) };
        if value.is_null() {
            return Ok(None);
        }
        // SAFETY: mpv_get_property_string returns a NUL-terminated allocation.
        let text = unsafe { std::ffi::CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: the pointer came from this library and is not used again.
        unsafe { free(value.cast()) };
        Ok(Some(text))
    }

    /// Whether the loaded media carries a subtitle track (x-web's captions).
    ///
    /// X's tweet payload has no captions flag: the tracks live in the HLS
    /// manifest (EXT-X-MEDIA:TYPE=SUBTITLES), which mpv exposes as a sub
    /// entry in its track list once the file is parsed.
    pub fn has_subtitles(&self) -> bool {
        let Some(count) = self.property_string("track-list/count").ok().flatten() else {
            return false;
        };
        let Ok(count) = count.trim().parse::<usize>() else {
            return false;
        };
        (0..count).any(|ix| {
            self.property_string(&format!("track-list/{ix}/type"))
                .ok()
                .flatten()
                .is_some_and(|kind| kind == "sub")
        })
    }

    fn option(&self, set: SetOption, name: &str, value: &str) -> Result<()> {
        let name = CString::new(name)?;
        let value = CString::new(value)?;
        // SAFETY: the handle and strings are valid during the synchronous API call.
        let status = unsafe { set(self.handle, name.as_ptr(), value.as_ptr()) };
        if status < 0 {
            return Err(anyhow!("libmpv rejected an option with code {status}"));
        }
        Ok(())
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: render context is owned by this instance and is released before its core.
        // SAFETY: symbol resolution uses the live libmpv library retained by this object.
        let free = unsafe { self.library.get::<RenderFree>(b"mpv_render_context_free\0") };
        if !self.render.is_null()
            && let Ok(free) = free
        {
            // SAFETY: render is valid until this free call.
            unsafe { free(self.render) };
        }
        // SAFETY: handle belongs to this instance and this API destroys it exactly once.
        if let Ok(destroy) = unsafe { self.library.get::<Destroy>(b"mpv_terminate_destroy\0") } {
            // SAFETY: handle remains valid until this call.
            unsafe { destroy(self.handle) };
        }
    }
}

fn load_library() -> Result<Library> {
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        let beside = directory.join("libmpv-2.dll");
        if beside.is_file() {
            // SAFETY: Library is held for the lifetime of every symbol/function pointer.
            return unsafe { Library::new(&beside) }.context("failed to load libmpv-2.dll");
        }
    }
    // A developer build also finds the vendored copy next to the sources. A
    // release build only ever loads the DLL shipped beside the executable, so
    // a writable checkout cannot inject code into it.
    #[cfg(debug_assertions)]
    {
        let vendored =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor/mpv/libmpv-2.dll");
        if vendored.is_file() {
            // SAFETY: same contract as the copy beside the executable.
            return unsafe { Library::new(&vendored) }.context("failed to load libmpv-2.dll");
        }
    }
    Err(anyhow!("libmpv-2.dll was not found"))
}
