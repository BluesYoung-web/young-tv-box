//! Safe wrapper over libmpv's client and OpenGL render APIs used by the
//! embedded macOS video view.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde_json::{Map, Value};

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;

const MPV_RENDER_UPDATE_FRAME: u64 = 1 << 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MpvRenderParam {
    pub type_: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenGlInitParams {
    pub get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenGlFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

unsafe extern "C" {
    fn mpv_create() -> *mut MpvHandle;
    fn mpv_initialize(ctx: *mut MpvHandle) -> c_int;
    fn mpv_set_option_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;
    fn mpv_set_property_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;
    fn mpv_get_property_string(ctx: *mut MpvHandle, name: *const c_char) -> *mut c_char;
    fn mpv_command(ctx: *mut MpvHandle, args: *mut *const c_char) -> c_int;
    fn mpv_free(data: *mut c_void);
    fn mpv_terminate_destroy(ctx: *mut MpvHandle);
    fn mpv_error_string(error: c_int) -> *const c_char;
    fn mpv_request_log_messages(ctx: *mut MpvHandle, min_level: *const c_char) -> c_int;
    fn mpv_wait_event(ctx: *mut MpvHandle, timeout: f64) -> *const MpvEvent;

    fn mpv_render_context_create(
        res: *mut *mut MpvRenderContext,
        mpv: *mut MpvHandle,
        params: *mut MpvRenderParam,
    ) -> c_int;
    fn mpv_render_context_set_update_callback(
        ctx: *mut MpvRenderContext,
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        callback_ctx: *mut c_void,
    );
    fn mpv_render_context_update(ctx: *mut MpvRenderContext) -> u64;
    fn mpv_render_context_render(ctx: *mut MpvRenderContext, params: *mut MpvRenderParam) -> c_int;
    fn mpv_render_context_free(ctx: *mut MpvRenderContext);
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

const MPV_EVENT_LOG_MESSAGE: c_int = 2;

pub fn log_line(prefix: *const c_char, level: *const c_char, text: *const c_char) -> String {
    fn s(p: *const c_char) -> std::borrow::Cow<'static, str> {
        if p.is_null() {
            "?".into()
        } else {
            unsafe { CStr::from_ptr(p) }
                .to_string_lossy()
                .into_owned()
                .into()
        }
    }
    format!("mpv[{}/{}] {}", s(prefix), s(level), s(text).trim_end())
}

pub fn err_string(code: c_int) -> String {
    unsafe {
        let p = mpv_error_string(code);
        if p.is_null() {
            return format!("mpv error {code}");
        }
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

fn cstr(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| format!("string contains NUL: {s:?}"))
}

/// Stream headers passed to mpv's HTTP layer.
#[derive(Debug, Clone, Default)]
pub struct HttpHeaders {
    pub user_agent: Option<String>,
    pub referrer: Option<String>,
    pub fields: Vec<(String, String)>,
}

/// One libmpv instance. Methods are serialized by an internal mutex.
pub struct Mpv {
    handle: *mut MpvHandle,
    lock: Mutex<()>,
    stop: Arc<AtomicBool>,
    event_thread: Mutex<Option<JoinHandle<()>>>,
}

// The handle is only touched under `lock`; libmpv's control API is
// thread-safe, and the mutex keeps command/property sequences ordered.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    /// Creates a libmpv instance configured for the render API. It still
    /// needs [`Mpv::initialize`] before a render context or playback can be
    /// created.
    pub fn new() -> Result<Self, String> {
        let handle = unsafe { mpv_create() };
        if handle.is_null() {
            return Err("mpv_create returned null".to_owned());
        }
        let player = Mpv {
            handle,
            lock: Mutex::new(()),
            stop: Arc::new(AtomicBool::new(false)),
            event_thread: Mutex::new(None),
        };
        player.set_option("config", "no")?;
        player.set_option("terminal", "no")?;
        player.set_option("idle", "yes")?;
        player.set_option("keep-open", "yes")?;
        player.set_option("force-window", "no")?;
        player.set_option("input-default-bindings", "no")?;
        player.set_option("input-vo-keyboard", "no")?;
        player.set_option("osc", "no")?;
        player.set_option("hwdec", "auto-safe")?;
        player.set_option("audio-display", "no")?;
        player.set_option("cache", "yes")?;
        player.set_option("vo", "libmpv")?;
        // The render timer runs on the main thread; keep its blocking wait
        // short so UI input stays responsive.
        player.set_option("video-timing-offset", "0.005")?;
        Ok(player)
    }

    pub fn raw_handle(&self) -> *mut MpvHandle {
        self.handle
    }

    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap();
        let n = cstr(name)?;
        let v = cstr(value)?;
        let rc = unsafe { mpv_set_option_string(self.handle, n.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            return Err(format!(
                "mpv_set_option_string({name}) failed: {}",
                err_string(rc)
            ));
        }
        Ok(())
    }

    /// Initializes after options are set, then starts the event/log drain
    /// thread. libmpv must be initialized before events are requested.
    pub fn initialize(&self) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap();
        let rc = unsafe { mpv_initialize(self.handle) };
        if rc < 0 {
            return Err(format!("mpv_initialize failed: {}", err_string(rc)));
        }
        let stop_thread = self.stop.clone();
        let ctx = self.handle as usize;
        let event_thread = std::thread::Builder::new()
            .name("youngtv-mpv-events".to_owned())
            .spawn(move || {
                let ctx = ctx as *mut MpvHandle;
                let request_level = cstr("info").unwrap();
                unsafe { mpv_request_log_messages(ctx, request_level.as_ptr()) };
                while !stop_thread.load(Ordering::Relaxed) {
                    let event = unsafe { mpv_wait_event(ctx, 0.05) };
                    if event.is_null() {
                        continue;
                    }
                    let event = unsafe { &*event };
                    if event.event_id == MPV_EVENT_LOG_MESSAGE && !event.data.is_null() {
                        let msg = unsafe { &*(event.data as *const MpvEventLogMessage) };
                        log::info!("{}", log_line(msg.prefix, msg.level, msg.text));
                    }
                }
            })
            .map_err(|e| format!("mpv event thread: {e}"))?;
        *self.event_thread.lock().unwrap() = Some(event_thread);
        Ok(())
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap();
        let cs: Vec<CString> = args.iter().map(|a| cstr(a)).collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = cs.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { mpv_command(self.handle, ptrs.as_mut_ptr()) };
        if rc < 0 {
            return Err(format!("mpv_command({args:?}) failed: {}", err_string(rc)));
        }
        Ok(())
    }

    pub fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap();
        let n = cstr(name)?;
        let v = cstr(value)?;
        let rc = unsafe { mpv_set_property_string(self.handle, n.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            return Err(format!(
                "mpv_set_property_string({name}) failed: {}",
                err_string(rc)
            ));
        }
        Ok(())
    }

    pub fn get_property(&self, name: &str) -> Option<String> {
        let _guard = self.lock.lock().unwrap();
        let n = cstr(name).ok()?;
        let p = unsafe { mpv_get_property_string(self.handle, n.as_ptr()) };
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() };
        unsafe { mpv_free(p as *mut c_void) };
        Some(s)
    }

    /// Applies stream headers and starts `url`, replacing current playback.
    /// `start_seconds` resumes past 1 second; otherwise playback starts at 0.
    pub fn load(
        &self,
        url: &str,
        headers: &HttpHeaders,
        start_seconds: Option<f64>,
    ) -> Result<(), String> {
        self.set_property("pause", "no")?;
        self.set_property(
            "user-agent",
            headers.user_agent.as_deref().unwrap_or("libmpv"),
        )?;
        self.set_property("referrer", headers.referrer.as_deref().unwrap_or(""))?;
        let mut fields: Vec<String> = headers
            .fields
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        if let Some(ua) = &headers.user_agent {
            fields.push(format!("User-Agent: {ua}"));
        }
        if let Some(referrer) = &headers.referrer {
            fields.push(format!("Referer: {referrer}"));
        }
        // mpv's http-header-fields is a string list; comma separates items.
        self.set_property("http-header-fields", &fields.join(","))?;
        match start_seconds {
            Some(seconds) if seconds > 1.0 => {
                self.set_property("start", &format!("{seconds:.3}"))?;
            }
            _ => {
                self.set_property("start", "none")?;
            }
        }
        self.command(&["loadfile", url, "replace"])
    }

    pub fn stop(&self) -> Result<(), String> {
        self.command(&["stop"])
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.set_property("pause", if paused { "yes" } else { "no" })
    }

    pub fn seek_absolute(&self, seconds: f64) -> Result<(), String> {
        self.command(&["seek", &format!("{seconds:.3}"), "absolute+exact"])
    }

    pub fn seek_relative(&self, seconds: f64) -> Result<(), String> {
        self.command(&["seek", &format!("{seconds:.3}"), "relative+exact"])
    }

    pub fn set_volume(&self, volume: f64) -> Result<(), String> {
        self.set_property("volume", &format!("{volume:.1}"))
    }

    /// Position and timing properties for the UI slider.
    pub fn progress_snapshot(&self) -> Value {
        let mut map = Map::new();
        for name in ["time-pos", "duration", "percent-pos"] {
            map.insert(
                name.to_owned(),
                match self.get_property(name) {
                    Some(v) => Value::String(v),
                    None => Value::Null,
                },
            );
        }
        Value::Object(map)
    }

    /// Properties that prove what the vo, demuxer and audio output are doing.
    pub fn snapshot(&self) -> Value {
        const PROPERTIES: &[&str] = &[
            "path",
            "idle-active",
            "vo-configured",
            "video-format",
            "video-codec",
            "width",
            "height",
            "video-params/w",
            "video-params/h",
            "time-pos",
            "duration",
            "percent-pos",
            "pause",
            "eof-reached",
            "audio-params",
            "current-ao",
            "volume",
            "cache-buffering-state",
            "core-idle",
        ];
        let mut map = Map::new();
        for name in PROPERTIES {
            let value = self.get_property(name);
            map.insert(
                (*name).to_owned(),
                match value {
                    Some(v) => Value::String(v),
                    None => Value::Null,
                },
            );
        }
        Value::Object(map)
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.event_thread.lock().unwrap().take() {
            let _ = thread.join();
        }
        unsafe { mpv_terminate_destroy(self.handle) };
    }
}

/// Create the OpenGL render context on the thread that currently has the
/// GL context bound.
///
/// # Safety
///
/// `mpv` must be an initialized libmpv handle, the current thread must have a
/// valid OpenGL context bound, and `get_proc_address` must resolve GL symbols
/// for that context.
pub unsafe fn create_render_context(
    mpv: *mut MpvHandle,
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
) -> Result<*mut MpvRenderContext, String> {
    let mut init = MpvOpenGlInitParams {
        get_proc_address: Some(get_proc_address),
        get_proc_address_ctx: ptr::null_mut(),
    };
    let mut api = b"opengl\0".to_vec();
    let mut params = [
        MpvRenderParam {
            type_: MPV_RENDER_PARAM_API_TYPE,
            data: api.as_mut_ptr() as *mut c_void,
        },
        MpvRenderParam {
            type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
            data: &mut init as *mut _ as *mut c_void,
        },
        MpvRenderParam {
            type_: 0,
            data: ptr::null_mut(),
        },
    ];
    let mut ctx: *mut MpvRenderContext = ptr::null_mut();
    let rc = unsafe { mpv_render_context_create(&mut ctx, mpv, params.as_mut_ptr()) };
    if rc < 0 {
        return Err(format!(
            "mpv_render_context_create failed: {}",
            err_string(rc)
        ));
    }
    Ok(ctx)
}

/// Set the callback invoked by mpv when a new frame or redraw is available.
///
/// # Safety
///
/// `ctx` must be a live render context and `callback_ctx` must remain valid
/// for as long as the callback is installed.
pub unsafe fn set_render_update_callback(
    ctx: *mut MpvRenderContext,
    callback: unsafe extern "C" fn(*mut c_void),
    callback_ctx: *mut c_void,
) {
    unsafe {
        mpv_render_context_set_update_callback(ctx, Some(callback), callback_ctx);
    }
}

/// Replace the render update callback with a no-op before freeing `ctx`.
///
/// # Safety
///
/// `ctx` must be a live render context.
pub unsafe fn clear_render_update_callback(ctx: *mut MpvRenderContext) {
    unsafe extern "C" fn noop(_: *mut c_void) {}
    unsafe {
        mpv_render_context_set_update_callback(ctx, Some(noop), ptr::null_mut());
    }
}

/// Process pending render updates and return the `MPV_RENDER_UPDATE_*` flags.
///
/// # Safety
///
/// `ctx` must be a live render context owned by the calling render thread.
pub unsafe fn render_context_update(ctx: *mut MpvRenderContext) -> u64 {
    unsafe { mpv_render_context_update(ctx) }
}

/// Draw the current mpv frame into the default framebuffer at `width` x
/// `height` pixels.
///
/// # Safety
///
/// `ctx` must be a live render context, the OpenGL context used to create it
/// must be current on this thread, and `width`/`height` must be positive.
pub unsafe fn render_context_frame(
    ctx: *mut MpvRenderContext,
    width: c_int,
    height: c_int,
) -> Result<(), String> {
    let mut fbo = MpvOpenGlFbo {
        fbo: 0,
        w: width,
        h: height,
        internal_format: 0,
    };
    let mut flip: c_int = 1;
    let mut params = [
        MpvRenderParam {
            type_: MPV_RENDER_PARAM_OPENGL_FBO,
            data: &mut fbo as *mut _ as *mut c_void,
        },
        MpvRenderParam {
            type_: MPV_RENDER_PARAM_FLIP_Y,
            data: &mut flip as *mut _ as *mut c_void,
        },
        MpvRenderParam {
            type_: 0,
            data: ptr::null_mut(),
        },
    ];
    let rc = unsafe { mpv_render_context_render(ctx, params.as_mut_ptr()) };
    if rc < 0 {
        return Err(format!(
            "mpv_render_context_render failed: {}",
            err_string(rc)
        ));
    }
    Ok(())
}

/// Destroy a render context created by [`create_render_context`].
///
/// # Safety
///
/// `ctx` must be a render context not yet freed, and no other thread may use
/// it after this call.
pub unsafe fn free_render_context(ctx: *mut MpvRenderContext) {
    unsafe { mpv_render_context_free(ctx) };
}

/// Native component name registered with the NSH platform.
pub const VIDEO_COMPONENT: &str = "young.tv.video";

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::register;
