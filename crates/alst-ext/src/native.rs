//! Native extension runtime (SPEC §18.1): C ABI v1, library loading, call threads, cancel, crash marker.
//!
//! A library is loaded on the first call and never unloaded (Windows keeps loaded DLLs locked, and unloading
//! code that spawned threads is unsafe). Disabling an extension stops calls and runs `alst_native_shutdown`.

use crate::{Error, Result};
use libloading::Library;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

pub const ABI_VERSION: u32 = 1;
/// At most this many calls run at once per extension; the rest queue.
pub const MAX_CONCURRENT: usize = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AlstBuf {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl AlstBuf {
    pub const EMPTY: AlstBuf = AlstBuf { ptr: std::ptr::null_mut(), len: 0, cap: 0 };

    pub fn from_vec(v: Vec<u8>) -> AlstBuf {
        let mut v = std::mem::ManuallyDrop::new(v);
        AlstBuf { ptr: v.as_mut_ptr(), len: v.len(), cap: v.capacity() }
    }

    /// # Safety
    /// `self` must have been made by [`AlstBuf::from_vec`] in this module and not freed yet.
    pub unsafe fn into_vec(self) -> Vec<u8> {
        if self.ptr.is_null() { Vec::new() } else { unsafe { Vec::from_raw_parts(self.ptr, self.len, self.cap) } }
    }

    /// # Safety
    /// `ptr` and `len` must describe valid memory.
    pub unsafe fn bytes<'a>(&self) -> &'a [u8] {
        if self.ptr.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(self.ptr, self.len) } }
    }
}

#[repr(C)]
pub struct AlstHost {
    pub abi: u32,
    pub ctx: *mut std::ffi::c_void,
    pub call: extern "C" fn(*mut std::ffi::c_void, *const u8, usize, *const u8, usize) -> AlstBuf,
    pub pcm: extern "C" fn(*mut std::ffi::c_void, *const u8, usize, u64, u64, u32) -> AlstBuf,
    pub progress: extern "C" fn(*mut std::ffi::c_void, u64, f32, *const u8, usize),
    pub log: extern "C" fn(*mut std::ffi::c_void, u32, *const u8, usize),
    pub free: extern "C" fn(*mut std::ffi::c_void, AlstBuf),
}

/// What a library can ask of the app. Implemented by the shell, which checks the manifest's permissions.
pub trait Bridge: Send + Sync {
    fn call(&self, method: &str, params: Value) -> Result<Value>;
    /// f32 little-endian mono samples at `rate` (SPEC §18.3).
    fn pcm(&self, hash: &str, from_ms: u64, to_ms: u64, rate: u32) -> Result<Vec<f32>>;
    fn progress(&self, job: u64, fraction: f32, message: &str);
    fn log(&self, level: u32, message: &str);
}

struct HostCtx {
    bridge: Arc<dyn Bridge>,
}

fn ctx_of<'a>(p: *mut std::ffi::c_void) -> &'a HostCtx {
    unsafe { &*(p as *const HostCtx) }
}

fn reply(v: Value) -> AlstBuf {
    AlstBuf::from_vec(v.to_string().into_bytes())
}

fn guarded<T>(default: T, f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(default)
}

extern "C" fn host_call(ctx: *mut std::ffi::c_void, method: *const u8, mlen: usize, json: *const u8, jlen: usize) -> AlstBuf {
    guarded(reply(json!({"error": {"code": "panic", "message": "host call panicked"}})), || {
        let (m, j) = unsafe { (std::slice::from_raw_parts(method, mlen), std::slice::from_raw_parts(json, jlen)) };
        let method = String::from_utf8_lossy(m).into_owned();
        let params: Value = serde_json::from_slice(j).unwrap_or(Value::Null);
        match ctx_of(ctx).bridge.call(&method, params) {
            Ok(v) => reply(json!({ "result": v })),
            Err(e) => reply(json!({ "error": { "code": error_code(&e), "message": e.to_string() } })),
        }
    })
}

extern "C" fn host_pcm(ctx: *mut std::ffi::c_void, hash: *const u8, hlen: usize, from: u64, to: u64, rate: u32) -> AlstBuf {
    guarded(AlstBuf::EMPTY, || {
        let h = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(hash, hlen) }).into_owned();
        match ctx_of(ctx).bridge.pcm(&h, from, to, rate) {
            Ok(samples) => {
                let mut bytes = Vec::with_capacity(samples.len() * 4);
                for s in samples {
                    bytes.extend_from_slice(&s.to_le_bytes());
                }
                AlstBuf::from_vec(bytes)
            }
            // An empty buffer with a null pointer means failure; the reason goes to the log.
            Err(e) => {
                ctx_of(ctx).bridge.log(3, &format!("pcm: {e}"));
                AlstBuf::EMPTY
            }
        }
    })
}

extern "C" fn host_progress(ctx: *mut std::ffi::c_void, job: u64, fraction: f32, msg: *const u8, mlen: usize) {
    guarded((), || {
        let m = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(msg, mlen) }).into_owned();
        ctx_of(ctx).bridge.progress(job, fraction, &m);
    })
}

extern "C" fn host_log(ctx: *mut std::ffi::c_void, level: u32, msg: *const u8, mlen: usize) {
    guarded((), || {
        let m = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(msg, mlen) }).into_owned();
        ctx_of(ctx).bridge.log(level, &m);
    })
}

extern "C" fn host_free(_ctx: *mut std::ffi::c_void, buf: AlstBuf) {
    drop(unsafe { buf.into_vec() });
}

fn error_code(e: &Error) -> &'static str {
    match e {
        Error::Permission(_) => "permission",
        Error::Invalid(_) | Error::Manifest(_) => "invalid",
        Error::Net(_) => "net",
        _ => "error",
    }
}

type AbiFn = unsafe extern "C" fn() -> u32;
type InitFn = unsafe extern "C" fn(*const AlstHost, *const u8, usize) -> i32;
type CallFn = unsafe extern "C" fn(u64, *const u8, usize, *const u8, usize) -> AlstBuf;
type CancelFn = unsafe extern "C" fn(u64);
type FreeFn = unsafe extern "C" fn(AlstBuf);
type ShutdownFn = unsafe extern "C" fn();

/// A loaded library. Function pointers stay valid because the `Library` is leaked, never unloaded.
struct Loaded {
    call: CallFn,
    cancel: CancelFn,
    free: FreeFn,
    shutdown: ShutdownFn,
    // `host` is read by the library for as long as it runs: it is leaked with the library.
    _host: &'static AlstHost,
}

unsafe impl Send for Loaded {}
unsafe impl Sync for Loaded {}

/// Counting gate: at most [`MAX_CONCURRENT`] calls in flight per extension.
#[derive(Default)]
struct Gate {
    running: Mutex<usize>,
    cv: Condvar,
}

impl Gate {
    fn enter(&self) {
        let mut n = self.running.lock().unwrap();
        while *n >= MAX_CONCURRENT {
            n = self.cv.wait(n).unwrap();
        }
        *n += 1;
    }
    fn leave(&self) {
        *self.running.lock().unwrap() -= 1;
        self.cv.notify_one();
    }
}

struct Entry {
    lib: Option<Loaded>,
    gate: Arc<Gate>,
    /// Set by `stop`: new calls fail. Cleared by `allow`.
    stopped: bool,
    /// Calls in flight, for the crash marker.
    inflight: usize,
}

pub struct NativeInit<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub data_dir: &'a Path,
    /// The extension's own (read-only) folder, for files shipped in the package (SPEC §18.1 `cfg.extDir`).
    pub ext_dir: &'a Path,
    pub platform: &'a str,
    pub library: &'a Path,
}

/// Owns every loaded library. One per app.
pub struct Natives {
    app_data: PathBuf,
    entries: Mutex<HashMap<String, Arc<Mutex<Entry>>>>,
    next_job: AtomicU64,
    /// Extensions that took the app down in a previous run: `(id, method)`.
    pub crashed: Vec<(String, String)>,
}

impl Natives {
    /// `app_data` holds `native-running/` (markers of calls in flight) and `native-crashed/` (reasons).
    /// Leftover markers from a previous run become crash records.
    pub fn new(app_data: &Path) -> Natives {
        let running = app_data.join("native-running");
        let crashed_dir = app_data.join("native-crashed");
        let mut crashed = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&running) {
            for e in rd.flatten() {
                let id = e.file_name().to_string_lossy().into_owned();
                let method = std::fs::read_to_string(e.path()).unwrap_or_default();
                let _ = std::fs::create_dir_all(&crashed_dir);
                let _ = std::fs::write(crashed_dir.join(&id), &method);
                let _ = std::fs::remove_file(e.path());
                crashed.push((id, method));
            }
        }
        Natives { app_data: app_data.to_path_buf(), entries: Mutex::default(), next_job: AtomicU64::new(1), crashed, }
    }

    pub fn new_job(&self) -> u64 {
        self.next_job.fetch_add(1, Ordering::SeqCst)
    }

    /// The method that crashed the app for `id`, if its crash record exists.
    pub fn crash_reason(app_data: &Path, id: &str) -> Option<String> {
        std::fs::read_to_string(app_data.join("native-crashed").join(id)).ok()
    }

    /// The user enabled the extension again: forget the crash.
    pub fn clear_crash(app_data: &Path, id: &str) {
        let _ = std::fs::remove_file(app_data.join("native-crashed").join(id));
    }

    fn entry(&self, id: &str) -> Arc<Mutex<Entry>> {
        self.entries
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(Entry { lib: None, gate: Arc::default(), stopped: false, inflight: 0 })))
            .clone()
    }

    fn marker(&self, id: &str) -> PathBuf {
        self.app_data.join("native-running").join(id)
    }

    /// Load the library for `init` if it isn't loaded yet.
    fn ensure_loaded(&self, e: &mut Entry, init: &NativeInit, bridge: Arc<dyn Bridge>) -> Result<()> {
        if e.lib.is_some() {
            return Ok(());
        }
        let load_err = |m: String| Error::Invalid(format!("can't load {}: {m}", init.library.display()));
        let lib = unsafe { Library::new(init.library) }.map_err(|e| load_err(e.to_string()))?;
        let abi: AbiFn = unsafe { *lib.get::<AbiFn>(b"alst_native_abi\0").map_err(|e| load_err(format!("missing alst_native_abi: {e}")))? };
        let v = unsafe { abi() };
        if v != ABI_VERSION {
            return Err(load_err(format!("native ABI {v}, this app supports {ABI_VERSION}")));
        }
        macro_rules! get {
            ($t:ty, $n:literal) => {
                unsafe { *lib.get::<$t>(concat!($n, "\0").as_bytes()).map_err(|e| load_err(format!("missing {}: {e}", $n)))? }
            };
        }
        let init_fn: InitFn = get!(InitFn, "alst_native_init");
        let call: CallFn = get!(CallFn, "alst_native_call");
        let cancel: CancelFn = get!(CancelFn, "alst_native_cancel");
        let free: FreeFn = get!(FreeFn, "alst_native_free");
        let shutdown: ShutdownFn = get!(ShutdownFn, "alst_native_shutdown");
        let ctx = Box::into_raw(Box::new(HostCtx { bridge })) as *mut std::ffi::c_void;
        let host: &'static AlstHost = Box::leak(Box::new(AlstHost {
            abi: ABI_VERSION,
            ctx,
            call: host_call,
            pcm: host_pcm,
            progress: host_progress,
            log: host_log,
            free: host_free,
        }));
        std::fs::create_dir_all(init.data_dir)?;
        let cfg = json!({
            "id": init.id, "version": init.version,
            "dataDir": init.data_dir.to_string_lossy(), "extDir": init.ext_dir.to_string_lossy(), "platform": init.platform,
        })
        .to_string();
        let rc = unsafe { init_fn(host, cfg.as_ptr(), cfg.len()) };
        if rc != 0 {
            return Err(load_err(format!("alst_native_init returned {rc}")));
        }
        // Never unload.
        std::mem::forget(lib);
        e.lib = Some(Loaded { call, cancel, free, shutdown, _host: host });
        Ok(())
    }

    /// Run `method` with `input` on the calling thread (the shell calls this from a blocking thread). Waits for a
    /// free slot (at most [`MAX_CONCURRENT`] per extension). The result is the library's `result` value; a library
    /// `error` becomes an [`Error::Invalid`] carrying `code: message`.
    pub fn call(&self, init: &NativeInit, bridge: Arc<dyn Bridge>, job: u64, method: &str, input: &Value) -> Result<Value> {
        let entry = self.entry(init.id);
        let gate = {
            let mut e = entry.lock().unwrap();
            if e.stopped {
                return Err(Error::Invalid(format!("'{}' is stopped; restart the app to use it again", init.id)));
            }
            self.ensure_loaded(&mut e, init, bridge)?;
            e.gate.clone()
        };
        gate.enter();
        let _leave = Defer(|| gate.leave());
        let (call, free) = {
            let mut e = entry.lock().unwrap();
            if e.stopped {
                return Err(Error::Invalid(format!("'{}' is stopped", init.id)));
            }
            e.inflight += 1;
            let _ = std::fs::create_dir_all(self.app_data.join("native-running"));
            let _ = std::fs::write(self.marker(init.id), method);
            let l = e.lib.as_ref().unwrap();
            (l.call, l.free)
        };
        let _marker = Defer(|| {
            let mut e = entry.lock().unwrap();
            e.inflight -= 1;
            if e.inflight == 0 {
                let _ = std::fs::remove_file(self.marker(init.id));
            }
        });
        let input = input.to_string();
        let out = unsafe { call(job, method.as_ptr(), method.len(), input.as_ptr(), input.len()) };
        let bytes = unsafe { out.bytes() }.to_vec();
        unsafe { free(out) };
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| Error::Invalid(format!("native library returned invalid JSON: {e}")))?;
        if let Some(err) = v.get("error") {
            let code = err.get("code").and_then(Value::as_str).unwrap_or("error");
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("");
            return Err(Error::Invalid(format!("{code}: {msg}")));
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Ask a running call to stop (`alst_native_cancel`). Does nothing if the library isn't loaded.
    pub fn cancel(&self, id: &str, job: u64) {
        let entry = self.entry(id);
        let f = entry.lock().unwrap().lib.as_ref().map(|l| l.cancel);
        if let Some(f) = f {
            unsafe { f(job) };
        }
    }

    /// Disable or uninstall: no more calls, `alst_native_shutdown` once. The library stays mapped.
    pub fn stop(&self, id: &str) {
        let entry = self.entry(id);
        let mut e = entry.lock().unwrap();
        if e.stopped {
            return;
        }
        e.stopped = true;
        if let Some(l) = e.lib.take() {
            unsafe { (l.shutdown)() };
            // Keep `_host` alive: the library may still hold it for a moment; it was leaked on purpose.
            let _ = l._host;
        }
    }

    /// Is a library loaded for `id` (used to say "takes effect after restart")?
    pub fn is_loaded(&self, id: &str) -> bool {
        self.entries.lock().unwrap().get(id).is_some_and(|e| {
            let e = e.lock().unwrap();
            e.lib.is_some() || e.stopped
        })
    }
}

struct Defer<F: FnMut()>(F);
impl<F: FnMut()> Drop for Defer<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}
