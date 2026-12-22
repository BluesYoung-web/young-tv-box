//! macOS native `young.tv.video` view backed by libmpv's OpenGL render API.
//!
//! macOS mpv no longer supports embedding via `wid` (NSView), so the view
//! owns an `NSOpenGLView` and draws libmpv frames itself into its default
//! framebuffer. An `NSTimer` on the main run loop drives rendering; all mpv
//! commands and property reads run on one worker thread.

#![allow(deprecated)]

use std::ffi::{c_char, c_void};
use std::os::raw::c_int;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock};
use std::thread::JoinHandle;
use std::time::Duration;

use block2::RcBlock;
use nsh_platform_macos::objc2::MainThreadMarker;
use nsh_platform_macos::objc2::rc::Retained;
use nsh_platform_macos::objc2_app_kit::{
    NSOpenGLContext, NSOpenGLPFAAccelerated, NSOpenGLPFAAlphaSize, NSOpenGLPFAColorSize,
    NSOpenGLPFADoubleBuffer, NSOpenGLPFAOpenGLProfile, NSOpenGLPixelFormat,
    NSOpenGLPixelFormatAttribute, NSOpenGLProfileVersion3_2Core, NSOpenGLView, NSView,
};
use nsh_platform_macos::objc2_foundation::{NSRect, NSTimer};
use nsh_platform_macos::{ComponentContext, Components, NativeComponent};
use serde_json::{Value, json};

use crate::{
    HttpHeaders, Mpv, MpvRenderContext, VIDEO_COMPONENT, create_render_context,
    free_render_context, render_context_frame, render_context_update, set_render_update_callback,
};

unsafe extern "C" {
    fn glViewport(x: c_int, y: c_int, width: c_int, height: c_int);
    fn glClearColor(red: f32, green: f32, blue: f32, alpha: f32);
    fn glClear(mask: u32);
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const GL_COLOR_BUFFER_BIT: u32 = 0x0000_4000;

fn open_gl_handle() -> *mut c_void {
    static HANDLE: LazyLock<usize> = LazyLock::new(|| unsafe {
        dlopen(
            c"/System/Library/Frameworks/OpenGL.framework/OpenGL".as_ptr(),
            1 | 4,
        ) as usize
    });
    if *HANDLE == 0 {
        // RTLD_DEFAULT on macOS.
        (-2isize) as *mut c_void
    } else {
        *HANDLE as *mut c_void
    }
}

unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return ptr::null_mut();
    }
    let symbol = unsafe { dlsym(open_gl_handle(), name) };
    if symbol.is_null() {
        unsafe { dlsym((-2isize) as *mut c_void, name) }
    } else {
        symbol
    }
}

struct RenderShared {
    view: *mut NSOpenGLView,
    gl_context: *mut NSOpenGLContext,
    render_ctx: AtomicPtr<MpvRenderContext>,
    update_pending: AtomicBool,
    live: AtomicBool,
    render_failed: AtomicBool,
    last_w: AtomicI32,
    last_h: AtomicI32,
}

// Raw AppKit pointers are only touched by the main-thread timer/Drop; the
// update callback touches `update_pending` only. The atomics keep that safe.
unsafe impl Send for RenderShared {}
unsafe impl Sync for RenderShared {}

unsafe extern "C" fn on_render_update(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let shared = unsafe { &*(ctx as *const RenderShared) };
    shared.update_pending.store(true, Ordering::Release);
}

fn render_tick(shared: &RenderShared) {
    if !shared.live.load(Ordering::Acquire) {
        return;
    }
    let rc = shared.render_ctx.load(Ordering::Acquire);
    if rc.is_null() {
        return;
    }
    let view = unsafe { &*shared.view };
    let gl_context = unsafe { &*shared.gl_context };
    let backing = view.convertRectToBacking(view.bounds());
    let w = backing.size.width.round() as c_int;
    let h = backing.size.height.round() as c_int;
    if w <= 0 || h <= 0 {
        return;
    }
    let size_changed = shared.last_w.swap(w, Ordering::AcqRel) != w
        || shared.last_h.swap(h, Ordering::AcqRel) != h;
    let mut redraw = size_changed;
    if shared.update_pending.swap(false, Ordering::AcqRel) {
        let flags = unsafe { render_context_update(rc) };
        if flags & crate::MPV_RENDER_UPDATE_FRAME != 0 {
            redraw = true;
        }
    }
    if !redraw {
        return;
    }
    gl_context.makeCurrentContext();
    if size_changed && let Some(mtm) = MainThreadMarker::new() {
        gl_context.update(mtm);
    }
    unsafe {
        glViewport(0, 0, w, h);
        glClearColor(0.0, 0.0, 0.0, 1.0);
        glClear(GL_COLOR_BUFFER_BIT);
        if let Err(error) = render_context_frame(rc, w, h)
            && !shared.render_failed.swap(true, Ordering::AcqRel)
        {
            log::error!("{error}");
        }
        gl_context.flushBuffer();
    }
}

enum VideoCommand {
    Load {
        url: String,
        headers: HttpHeaders,
        start_seconds: Option<f64>,
    },
    SetPaused(bool),
    SeekAbsolute(f64),
    SeekRelative(f64),
    SetVolume(f64),
    Stop,
    Status(String),
    Shutdown,
}

fn emit_error(context: &ComponentContext, error: impl Into<String>) {
    context.emit("error", json!({ "message": error.into() }));
}

fn emit_mpv_error(context: &ComponentContext, error: String) {
    log::warn!("{error}");
    context.emit("error", json!({ "message": error }));
}

fn start_worker(
    player: Mpv,
    context: ComponentContext,
) -> Result<(Sender<VideoCommand>, JoinHandle<()>), String> {
    let (tx, rx) = mpsc::channel::<VideoCommand>();
    let handle = std::thread::Builder::new()
        .name("youngtv-mpv-control".to_owned())
        .spawn(move || worker_loop(player, context, rx))
        .map_err(|e| format!("mpv worker thread: {e}"))?;
    Ok((tx, handle))
}

fn worker_loop(player: Mpv, context: ComponentContext, rx: Receiver<VideoCommand>) {
    let mut playing = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(VideoCommand::Shutdown) => break,
            Ok(command) => {
                handle_command(&player, &context, command, &mut playing);
            }
            Err(RecvTimeoutError::Timeout) => {
                if playing {
                    context.emit("progress", player.progress_snapshot());
                    if player.get_property("eof-reached").as_deref() == Some("yes") {
                        playing = false;
                        context.emit("end", json!({}));
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    log::debug!("mpv worker stopped");
}

fn handle_command(
    player: &Mpv,
    context: &ComponentContext,
    command: VideoCommand,
    playing: &mut bool,
) {
    match command {
        VideoCommand::Load {
            url,
            headers,
            start_seconds,
        } => match player.load(&url, &headers, start_seconds) {
            Ok(()) => {
                *playing = true;
                log::info!("mpv loading {url}");
                context.emit("loaded", json!({ "url": url }));
            }
            Err(error) => emit_mpv_error(context, error),
        },
        VideoCommand::SetPaused(paused) => {
            if let Err(error) = player.set_paused(paused) {
                emit_mpv_error(context, error);
            }
        }
        VideoCommand::SeekAbsolute(seconds) => {
            if let Err(error) = player.seek_absolute(seconds) {
                emit_mpv_error(context, error);
            } else {
                *playing = true;
            }
        }
        VideoCommand::SeekRelative(delta) => {
            if let Err(error) = player.seek_relative(delta) {
                emit_mpv_error(context, error);
            } else {
                *playing = true;
            }
        }
        VideoCommand::SetVolume(volume) => {
            if let Err(error) = player.set_volume(volume) {
                emit_mpv_error(context, error);
            }
        }
        VideoCommand::Stop => {
            if let Err(error) = player.stop() {
                emit_mpv_error(context, error);
            }
            *playing = false;
        }
        VideoCommand::Status(request_id) => {
            context.emit(
                "status",
                json!({ "requestId": request_id, "status": player.snapshot() }),
            );
        }
        VideoCommand::Shutdown => {}
    }
}

struct VideoComponent {
    context: ComponentContext,
    ns_view: Retained<NSView>,
    gl_view: Option<Retained<NSOpenGLView>>,
    gl_context: Option<Retained<NSOpenGLContext>>,
    shared: Option<Arc<RenderShared>>,
    timer: Option<Retained<NSTimer>>,
    tx: Option<Sender<VideoCommand>>,
    worker: Option<JoinHandle<()>>,
    last_token: Option<String>,
    last_paused: Option<bool>,
    last_volume: Option<f64>,
}

impl VideoComponent {
    fn create(context: ComponentContext) -> Box<dyn NativeComponent> {
        let mtm = MainThreadMarker::new().expect("young.tv.video is a main-thread component");
        let mut component = VideoComponent {
            context: context.clone(),
            ns_view: NSView::new(mtm),
            gl_view: None,
            gl_context: None,
            shared: None,
            timer: None,
            tx: None,
            worker: None,
            last_token: None,
            last_paused: None,
            last_volume: None,
        };
        match setup(&context, mtm) {
            Ok((view, gl_context, shared, timer, tx, worker)) => {
                component.ns_view = Retained::into_super(view.clone());
                component.gl_view = Some(view);
                component.gl_context = Some(gl_context);
                component.shared = Some(shared);
                component.timer = Some(timer);
                component.tx = Some(tx);
                component.worker = Some(worker);
            }
            Err(error) => {
                log::error!("young.tv.video init failed: {error}");
                emit_error(&context, error);
            }
        }
        Box::new(component)
    }

    fn dispatch(&self, command: VideoCommand) {
        match &self.tx {
            Some(tx) => {
                if let Err(error) = tx.send(command) {
                    log::warn!("mpv command channel closed: {error}");
                    emit_error(&self.context, "mpv control channel closed");
                }
            }
            None => log::warn!("mpv component is not initialized"),
        }
    }
}

impl NativeComponent for VideoComponent {
    fn view(&self) -> Retained<NSView> {
        self.ns_view.clone()
    }

    fn set_prop(&mut self, name: &str, value: Option<&Value>) {
        let Some(value) = value else {
            return;
        };
        match name {
            "play" => {
                let Some(object) = value.as_object() else {
                    return;
                };
                let token = object
                    .get("token")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                if let Some(token) = &token
                    && self.last_token.as_deref() == Some(token.as_str())
                {
                    return;
                }
                let Some(url) = object
                    .get("url")
                    .and_then(|v| v.as_str())
                    .filter(|url| !url.is_empty())
                else {
                    return;
                };
                let start_seconds = object.get("startSeconds").and_then(|v| v.as_f64());
                if let Some(token) = token {
                    self.last_token = Some(token);
                }
                self.dispatch(VideoCommand::Load {
                    url: url.to_owned(),
                    headers: HttpHeaders::default(),
                    start_seconds,
                });
            }
            "paused" => {
                if let Some(paused) = value.as_bool()
                    && self.last_paused != Some(paused)
                {
                    self.last_paused = Some(paused);
                    self.dispatch(VideoCommand::SetPaused(paused));
                }
            }
            "volume" => {
                if let Some(volume) = value.as_f64()
                    && self.last_volume != Some(volume)
                {
                    self.last_volume = Some(volume);
                    self.dispatch(VideoCommand::SetVolume(volume));
                }
            }
            _ => log::debug!("young.tv.video: unknown prop {name}"),
        }
    }

    fn command(&mut self, name: &str, args: &Value) {
        match name {
            "seek" => {
                if let Some(seconds) = args.get("seconds").and_then(|v| v.as_f64()) {
                    self.dispatch(VideoCommand::SeekAbsolute(seconds));
                } else if let Some(delta) = args.get("delta").and_then(|v| v.as_f64()) {
                    self.dispatch(VideoCommand::SeekRelative(delta));
                }
            }
            "stop" => self.dispatch(VideoCommand::Stop),
            "status" => {
                let request_id = args
                    .get("requestId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                self.dispatch(VideoCommand::Status(request_id));
            }
            other => log::debug!("young.tv.video: unknown command {other}"),
        }
    }
}

impl Drop for VideoComponent {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
        if let Some(shared) = self.shared.take() {
            shared.live.store(false, Ordering::Release);
            let rc = shared.render_ctx.swap(ptr::null_mut(), Ordering::AcqRel);
            if !rc.is_null() {
                if let Some(context) = &self.gl_context {
                    context.makeCurrentContext();
                }
                unsafe {
                    crate::clear_render_update_callback(rc);
                    free_render_context(rc);
                }
            }
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(VideoCommand::Shutdown);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        log::debug!("young.tv.video dropped");
    }
}

type SetupResult = (
    Retained<NSOpenGLView>,
    Retained<NSOpenGLContext>,
    Arc<RenderShared>,
    Retained<NSTimer>,
    Sender<VideoCommand>,
    JoinHandle<()>,
);

fn setup(context: &ComponentContext, mtm: MainThreadMarker) -> Result<SetupResult, String> {
    let mut attrs: [NSOpenGLPixelFormatAttribute; 9] = [
        NSOpenGLPFAOpenGLProfile,
        NSOpenGLProfileVersion3_2Core,
        NSOpenGLPFAColorSize,
        24,
        NSOpenGLPFAAlphaSize,
        8,
        NSOpenGLPFADoubleBuffer,
        NSOpenGLPFAAccelerated,
        0,
    ];
    let pixel_format = unsafe {
        NSOpenGLPixelFormat::initWithAttributes(
            mtm.alloc::<NSOpenGLPixelFormat>(),
            NonNull::new(attrs.as_mut_ptr()).expect("attribute pointer"),
        )
    }
    .ok_or_else(|| "NSOpenGLPixelFormat could not be created".to_owned())?;
    let view = NSOpenGLView::initWithFrame_pixelFormat(
        mtm.alloc::<NSOpenGLView>(),
        NSRect::ZERO,
        Some(&pixel_format),
    )
    .ok_or_else(|| "NSOpenGLView could not be created".to_owned())?;
    view.setWantsBestResolutionOpenGLSurface(true);
    let gl_context = view
        .openGLContext()
        .ok_or_else(|| "NSOpenGLView has no OpenGL context".to_owned())?;
    gl_context.makeCurrentContext();

    let player = Mpv::new()?;
    player.initialize()?;
    let mpv_handle = player.raw_handle();
    let (tx, worker) = start_worker(player, context.clone())?;
    let render_ctx = match unsafe { create_render_context(mpv_handle, get_proc_address) } {
        Ok(render_ctx) => render_ctx,
        Err(error) => {
            let _ = tx.send(VideoCommand::Shutdown);
            let _ = worker.join();
            return Err(error);
        }
    };
    let shared = Arc::new(RenderShared {
        view: Retained::as_ptr(&view) as *mut NSOpenGLView,
        gl_context: Retained::as_ptr(&gl_context) as *mut NSOpenGLContext,
        render_ctx: AtomicPtr::new(render_ctx),
        update_pending: AtomicBool::new(true),
        live: AtomicBool::new(true),
        render_failed: AtomicBool::new(false),
        last_w: AtomicI32::new(0),
        last_h: AtomicI32::new(0),
    });
    unsafe {
        set_render_update_callback(
            render_ctx,
            on_render_update,
            Arc::as_ptr(&shared) as *mut c_void,
        );
    }
    let timer_shared = shared.clone();
    let block: RcBlock<dyn Fn(NonNull<NSTimer>)> =
        RcBlock::new(move |_: NonNull<NSTimer>| render_tick(&timer_shared));
    let timer =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0 / 60.0, true, &block) };
    Ok((view, gl_context, shared, timer, tx, worker))
}

/// Registers the embedded mpv native component with the NSH view.
pub fn register(components: &Components) {
    components.register(
        VIDEO_COMPONENT,
        std::rc::Rc::new(|context| VideoComponent::create(context)),
    );
}
