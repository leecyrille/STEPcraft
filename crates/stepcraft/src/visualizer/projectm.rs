//! The projectM 4 C API, loaded at run time.
//!
//! projectM is LGPL-2.1, so StepStream never links it: the library is a
//! separate, optional file (`projectM-4.dll` next to `stepcraft.exe` on
//! Windows, `libprojectM-4.so` next to the binary or installed on Linux)
//! opened with `libloading`. Only the plain C functions below are used.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

/// Library file names tried in each folder, best first.
#[cfg(windows)]
pub const LIB_NAMES: &[&str] = &["projectM-4.dll", "libprojectM-4.dll"];
#[cfg(target_os = "macos")]
pub const LIB_NAMES: &[&str] = &["libprojectM-4.dylib", "libprojectM-4.4.dylib"];
#[cfg(all(unix, not(target_os = "macos")))]
pub const LIB_NAMES: &[&str] = &["libprojectM-4.so", "libprojectM-4.so.4"];

/// Environment variable naming a projectM library file to use instead.
pub const LIB_ENV: &str = "STEPCRAFT_PROJECTM";

/// Where to look for the library: `$STEPCRAFT_PROJECTM` if set, else each
/// [`LIB_NAMES`] next to the executable. Returns the first file that exists.
pub fn find_library() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(LIB_ENV) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let dir = super::exe_dir()?;
    LIB_NAMES.iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// Where [`find_library`] looks, for the log.
pub fn search_description() -> String {
    let dir = super::exe_dir().map_or_else(|| "<exe dir>".into(), |d| d.display().to_string());
    format!("{} in {dir} (or ${LIB_ENV})", LIB_NAMES.join(" / "))
}

/// Opens a library; on Windows its own folder is searched first for the
/// DLLs it imports (glew32.dll beside a projectM 4.1 build).
///
/// # Safety
/// Runs the library's initialisers.
unsafe fn open(path: &Path) -> Result<libloading::Library, libloading::Error> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};
        // SAFETY: forwarded to the caller.
        unsafe { Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(Into::into)
    }
    #[cfg(not(windows))]
    {
        // SAFETY: forwarded to the caller.
        unsafe { libloading::Library::new(path) }
    }
}

/// projectM 4.1 for Windows reaches OpenGL through GLEW (glew32.dll beside
/// it), which the host must initialise once a context is current. projectM
/// 4.2, the one StepStream ships, finds OpenGL itself, so this only acts when
/// the library brought GLEW in (a 4.1 build put there by the user). Call on
/// the render thread after making the context current; does nothing
/// elsewhere. Returns the library handle to keep it loaded.
#[cfg(windows)]
pub fn init_glew() -> Result<Option<libloading::Library>, String> {
    // Only if already loaded, as projectM's import: a glew32.dll left over
    // from an older version stays unused.
    let Ok(lib) = libloading::os::windows::Library::open_already_loaded("glew32.dll") else {
        return Ok(None);
    };
    let lib: libloading::Library = lib.into();
    // SAFETY: GLEW 2.x exports `GLboolean glewExperimental` and
    // `GLenum glewInit(void)`; the context is current on this thread.
    unsafe {
        let experimental: libloading::Symbol<*mut u8> = lib
            .get(b"glewExperimental\0")
            .map_err(|e| format!("glewExperimental: {e}"))?;
        **experimental = 1;
        let init: libloading::Symbol<unsafe extern "C" fn() -> u32> = lib
            .get(b"glewInit\0")
            .map_err(|e| format!("glewInit: {e}"))?;
        let r = init();
        if r != 0 {
            return Err(format!("glewInit failed with error {r}"));
        }
    }
    Ok(Some(lib))
}

/// See the Windows version: nothing to do on other systems.
#[cfg(not(windows))]
pub fn init_glew() -> Result<Option<libloading::Library>, String> {
    Ok(None)
}

type Handle = *mut c_void;
const STEREO: c_int = 2;

/// Called by projectM when a preset fails to load.
pub type FailedCallback = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void);

/// The functions StepStream calls.
pub struct Api {
    create: unsafe extern "C" fn() -> Handle,
    destroy: unsafe extern "C" fn(Handle),
    load_preset_file: unsafe extern "C" fn(Handle, *const c_char, bool),
    set_window_size: unsafe extern "C" fn(Handle, usize, usize),
    render_frame: unsafe extern "C" fn(Handle),
    pcm_add_float: unsafe extern "C" fn(Handle, *const f32, u32, c_int),
    pcm_get_max_samples: unsafe extern "C" fn() -> u32,
    set_preset_duration: unsafe extern "C" fn(Handle, f64),
    set_soft_cut_duration: unsafe extern "C" fn(Handle, f64),
    set_hard_cut_enabled: unsafe extern "C" fn(Handle, bool),
    set_fps: unsafe extern "C" fn(Handle, i32),
    set_mesh_size: unsafe extern "C" fn(Handle, usize, usize),
    set_texture_search_paths: unsafe extern "C" fn(Handle, *const *const c_char, usize),
    set_preset_switch_failed_event_callback:
        unsafe extern "C" fn(Handle, FailedCallback, *mut c_void),
    get_version_string: Option<unsafe extern "C" fn() -> *mut c_char>,
    free_string: Option<unsafe extern "C" fn(*mut c_char)>,
    // Keep the library loaded as long as the pointers above are used.
    _lib: libloading::Library,
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {{
        // SAFETY: the type matches projectM 4's C header for this symbol.
        let s = unsafe { $lib.get(concat!($name, "\0").as_bytes()) }
            .map_err(|e| format!("{}: {e}", $name))?;
        *s
    }};
}

macro_rules! opt_sym {
    ($lib:expr, $name:literal) => {{
        // SAFETY: as in `sym!`.
        unsafe { $lib.get(concat!($name, "\0").as_bytes()) }
            .ok()
            .map(|s| *s)
    }};
}

impl Api {
    /// Opens the library and looks up every function.
    pub fn load(path: &Path) -> Result<Self, String> {
        // SAFETY: loading runs the library's initialisers; projectM's only
        // set up C++ statics.
        let lib = unsafe { open(path) }.map_err(|e| format!("loading {}: {e}", path.display()))?;
        Ok(Api {
            create: sym!(lib, "projectm_create"),
            destroy: sym!(lib, "projectm_destroy"),
            load_preset_file: sym!(lib, "projectm_load_preset_file"),
            set_window_size: sym!(lib, "projectm_set_window_size"),
            render_frame: sym!(lib, "projectm_opengl_render_frame"),
            pcm_add_float: sym!(lib, "projectm_pcm_add_float"),
            pcm_get_max_samples: sym!(lib, "projectm_pcm_get_max_samples"),
            set_preset_duration: sym!(lib, "projectm_set_preset_duration"),
            set_soft_cut_duration: sym!(lib, "projectm_set_soft_cut_duration"),
            set_hard_cut_enabled: sym!(lib, "projectm_set_hard_cut_enabled"),
            set_fps: sym!(lib, "projectm_set_fps"),
            set_mesh_size: sym!(lib, "projectm_set_mesh_size"),
            set_texture_search_paths: sym!(lib, "projectm_set_texture_search_paths"),
            set_preset_switch_failed_event_callback: sym!(
                lib,
                "projectm_set_preset_switch_failed_event_callback"
            ),
            get_version_string: opt_sym!(lib, "projectm_get_version_string"),
            free_string: opt_sym!(lib, "projectm_free_string"),
            _lib: lib,
        })
    }

    /// The library's version text, e.g. "4.1.8".
    pub fn version(&self) -> String {
        let (Some(get), Some(free)) = (self.get_version_string, self.free_string) else {
            return "4.x".into();
        };
        // SAFETY: projectM returns a NUL-terminated string we must free
        // with projectm_free_string.
        unsafe {
            let p = get();
            if p.is_null() {
                return "4.x".into();
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            free(p);
            s
        }
    }
}

/// One projectM instance. Create, use and drop it on the thread whose
/// OpenGL context is current.
pub struct Instance<'a> {
    api: &'a Api,
    handle: Handle,
}

impl<'a> Instance<'a> {
    /// A new instance rendering `size` pixels. Needs a current OpenGL 3.3
    /// context.
    pub fn new(api: &'a Api, size: [u32; 2], fps: i32) -> Option<Self> {
        // SAFETY: plain C calls on a handle projectM gave us.
        unsafe {
            let handle = (api.create)();
            if handle.is_null() {
                return None;
            }
            (api.set_window_size)(handle, size[0] as usize, size[1] as usize);
            (api.set_fps)(handle, fps);
            (api.set_mesh_size)(handle, 48, 32);
            // StepStream picks presets itself; projectM never switches alone.
            (api.set_preset_duration)(handle, 1.0e7);
            (api.set_hard_cut_enabled)(handle, false);
            (api.set_soft_cut_duration)(handle, 2.5);
            Some(Instance { api, handle })
        }
    }

    pub fn set_texture_paths(&self, dirs: &[PathBuf]) {
        let c: Vec<CString> = dirs
            .iter()
            .filter_map(|d| CString::new(d.to_string_lossy().into_owned()).ok())
            .collect();
        let ptrs: Vec<*const c_char> = c.iter().map(|s| s.as_ptr()).collect();
        // SAFETY: projectM copies the strings before returning.
        unsafe { (self.api.set_texture_search_paths)(self.handle, ptrs.as_ptr(), ptrs.len()) };
    }

    /// `user` must stay valid until the instance is dropped.
    pub fn set_failed_callback(&self, cb: FailedCallback, user: *mut c_void) {
        // SAFETY: see above.
        unsafe { (self.api.set_preset_switch_failed_event_callback)(self.handle, cb, user) };
    }

    /// Starts showing a preset (blending from the last one if `smooth`).
    pub fn load_preset(&self, path: &Path, smooth: bool) -> bool {
        let Ok(c) = CString::new(path.to_string_lossy().into_owned()) else {
            return false;
        };
        // SAFETY: projectM copies the path.
        unsafe { (self.api.load_preset_file)(self.handle, c.as_ptr(), smooth) };
        true
    }

    /// Seconds a smooth [`Self::load_preset`] takes from here on.
    pub fn set_blend(&self, seconds: f64) {
        // SAFETY: plain C call.
        unsafe { (self.api.set_soft_cut_duration)(self.handle, seconds) };
    }

    /// Feeds interleaved stereo samples (only the newest projectM keeps).
    pub fn add_pcm(&self, samples: &[f32]) {
        // SAFETY: plain C call.
        let max = unsafe { (self.api.pcm_get_max_samples)() }.max(1) as usize;
        let frames = samples.len() / 2;
        if frames == 0 {
            return;
        }
        let take = frames.min(max);
        let tail = &samples[(frames - take) * 2..frames * 2];
        // SAFETY: `tail` holds `take` stereo frames.
        unsafe { (self.api.pcm_add_float)(self.handle, tail.as_ptr(), take as u32, STEREO) };
    }

    /// Changes the render size (projectM rebuilds its buffers).
    pub fn set_size(&self, size: [u32; 2]) {
        // SAFETY: plain C call.
        unsafe { (self.api.set_window_size)(self.handle, size[0] as usize, size[1] as usize) };
    }

    /// Renders one frame into the current context's default framebuffer.
    pub fn render(&self) {
        // SAFETY: plain C call; the caller made the context current.
        unsafe { (self.api.render_frame)(self.handle) };
    }
}

impl Drop for Instance<'_> {
    fn drop(&mut self) {
        // SAFETY: the handle came from projectm_create and is dropped once.
        unsafe { (self.api.destroy)(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `STEPCRAFT_PROJECTM` pointing at a real projectM 4 library,
    /// every function resolves (skipped otherwise).
    #[test]
    fn loads_a_real_library_when_given_one() {
        let Some(path) = std::env::var_os(LIB_ENV) else {
            return;
        };
        let api = Api::load(std::path::Path::new(&path)).expect("projectM loads");
        assert!(api.version().starts_with('4'), "{}", api.version());
        assert_eq!(find_library(), Some(PathBuf::from(path)));
    }

    #[test]
    fn a_missing_or_bogus_library_is_an_error_not_a_crash() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join(LIB_NAMES[0]);
        assert!(Api::load(&missing).is_err());
        let bogus = tmp.path().join("bogus-projectM");
        std::fs::write(&bogus, b"not a library").unwrap();
        assert!(Api::load(&bogus).is_err());
    }
}
