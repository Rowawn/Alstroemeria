//! Helpers for writing an Alstroemeria native extension in Rust (C ABI v1, SPEC §18.1).
//!
//! ```ignore
//! struct Echo;
//! impl alst_native::Handler for Echo {
//!     fn new(_host: alst_native::Host, _cfg: alst_native::Config) -> Result<Self, String> { Ok(Echo) }
//!     fn call(&self, _job: &alst_native::Job, method: &str, input: serde_json::Value) -> Result<serde_json::Value, alst_native::Error> {
//!         Ok(input)
//!     }
//! }
//! alst_native::export!(Echo);
//! ```

pub use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AlstBuf {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

#[repr(C)]
pub struct AlstHost {
    pub abi: u32,
    pub ctx: *mut c_void,
    pub call: extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize) -> AlstBuf,
    pub pcm: extern "C" fn(*mut c_void, *const u8, usize, u64, u64, u32) -> AlstBuf,
    pub progress: extern "C" fn(*mut c_void, u64, f32, *const u8, usize),
    pub log: extern "C" fn(*mut c_void, u32, *const u8, usize),
    pub free: extern "C" fn(*mut c_void, AlstBuf),
}

impl AlstBuf {
    pub fn from_vec(v: Vec<u8>) -> AlstBuf {
        let mut v = std::mem::ManuallyDrop::new(v);
        AlstBuf { ptr: v.as_mut_ptr(), len: v.len(), cap: v.capacity() }
    }
    /// # Safety
    /// Made by `from_vec` in this library and not freed.
    pub unsafe fn into_vec(self) -> Vec<u8> {
        if self.ptr.is_null() { Vec::new() } else { unsafe { Vec::from_raw_parts(self.ptr, self.len, self.cap) } }
    }
}

/// A failure a call reports to the extension's worker.
#[derive(Debug, Clone)]
pub struct Error {
    pub code: String,
    pub message: String,
}

impl Error {
    pub fn new(code: &str, message: impl Into<String>) -> Error {
        Error { code: code.into(), message: message.into() }
    }
}

/// What `alst_native_init` receives.
#[derive(Debug, Clone)]
pub struct Config {
    pub id: String,
    pub version: String,
    pub data_dir: String,
    /// The extension's own folder (read-only): files shipped in the package.
    pub ext_dir: String,
    pub platform: String,
}

/// The running call: its id and whether the host asked it to stop.
pub struct Job {
    pub id: u64,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// The flag behind [`Job::is_cancelled`], for callbacks that must be `'static` (an engine's abort callback).
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }
}

/// Handle to the app. Copyable; valid until the library is shut down.
#[derive(Clone, Copy)]
pub struct Host {
    raw: &'static AlstHost,
}

unsafe impl Send for Host {}
unsafe impl Sync for Host {}

impl Host {
    pub fn call(&self, method: &str, params: &Value) -> Result<Value, Error> {
        let p = params.to_string();
        let out = (self.raw.call)(self.raw.ctx, method.as_ptr(), method.len(), p.as_ptr(), p.len());
        let bytes = unsafe { std::slice::from_raw_parts(out.ptr, out.len) }.to_vec();
        (self.raw.free)(self.raw.ctx, out);
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| Error::new("protocol", e.to_string()))?;
        match v.get("error") {
            Some(e) => Err(Error::new(
                e.get("code").and_then(Value::as_str).unwrap_or("error"),
                e.get("message").and_then(Value::as_str).unwrap_or(""),
            )),
            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
        }
    }

    /// Mono f32 samples of `[from_ms, to_ms)` of a media file at `rate` Hz.
    pub fn pcm(&self, hash: &str, from_ms: u64, to_ms: u64, rate: u32) -> Result<Vec<f32>, Error> {
        let out = (self.raw.pcm)(self.raw.ctx, hash.as_ptr(), hash.len(), from_ms, to_ms, rate);
        if out.ptr.is_null() {
            return Err(Error::new("pcm", "the host could not decode this audio"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(out.ptr, out.len) };
        let samples = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        (self.raw.free)(self.raw.ctx, out);
        Ok(samples)
    }

    pub fn progress(&self, job: &Job, fraction: f32, message: &str) {
        (self.raw.progress)(self.raw.ctx, job.id, fraction, message.as_ptr(), message.len());
    }

    /// `level`: 0 debug, 1 info, 2 warn, 3 error.
    pub fn log(&self, level: u32, message: &str) {
        (self.raw.log)(self.raw.ctx, level, message.as_ptr(), message.len());
    }
}

/// Implement this and call [`export!`].
pub trait Handler: Send + Sync + Sized + 'static {
    fn new(host: Host, cfg: Config) -> Result<Self, String>;
    fn call(&self, job: &Job, method: &str, input: Value) -> Result<Value, Error>;
    fn shutdown(&self) {}
}

#[doc(hidden)]
pub mod rt {
    use super::*;

    pub struct State<T> {
        pub handler: T,
    }

    fn cancels() -> &'static Mutex<HashMap<u64, Arc<AtomicBool>>> {
        static C: OnceLock<Mutex<HashMap<u64, Arc<AtomicBool>>>> = OnceLock::new();
        C.get_or_init(Default::default)
    }

    fn flag(job: u64) -> Arc<AtomicBool> {
        cancels().lock().unwrap().entry(job).or_default().clone()
    }

    pub fn cancel(job: u64) {
        flag(job).store(true, Ordering::Relaxed);
    }

    pub fn init<T: Handler>(slot: &OnceLock<State<T>>, host: *const AlstHost, cfg: *const u8, len: usize) -> i32 {
        let raw: &'static AlstHost = unsafe { &*host };
        let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(cfg, len) }).into_owned();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let config = Config { id: s("id"), version: s("version"), data_dir: s("dataDir"), ext_dir: s("extDir"), platform: s("platform") };
        match T::new(Host { raw }, config) {
            Ok(handler) => {
                let _ = slot.set(State { handler });
                0
            }
            Err(e) => {
                let m = format!("init failed: {e}");
                (raw.log)(raw.ctx, 3, m.as_ptr(), m.len());
                1
            }
        }
    }

    pub fn call<T: Handler>(slot: &OnceLock<State<T>>, job: u64, method: *const u8, mlen: usize, input: *const u8, ilen: usize) -> AlstBuf {
        let method = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(method, mlen) }).into_owned();
        let input: Value = serde_json::from_slice(unsafe { std::slice::from_raw_parts(input, ilen) }).unwrap_or(Value::Null);
        let out = match slot.get() {
            None => json!({"error": {"code": "not-initialised", "message": "alst_native_init was not called"}}),
            Some(st) => {
                let j = Job { id: job, cancelled: flag(job) };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| st.handler.call(&j, &method, input)));
                cancels().lock().unwrap().remove(&job);
                match r {
                    Ok(Ok(v)) => json!({ "result": v }),
                    Ok(Err(e)) => json!({"error": {"code": e.code, "message": e.message}}),
                    Err(_) => json!({"error": {"code": "panic", "message": format!("{method} panicked")}}),
                }
            }
        };
        AlstBuf::from_vec(out.to_string().into_bytes())
    }

    pub fn shutdown<T: Handler>(slot: &OnceLock<State<T>>) {
        if let Some(st) = slot.get() {
            st.handler.shutdown();
        }
    }

    pub fn free(buf: AlstBuf) {
        drop(unsafe { buf.into_vec() });
    }
}

/// Export the five `alst_native_*` functions for a [`Handler`].
#[macro_export]
macro_rules! export {
    ($t:ty) => {
        static __ALST_STATE: ::std::sync::OnceLock<$crate::rt::State<$t>> = ::std::sync::OnceLock::new();
        #[unsafe(no_mangle)]
        pub extern "C" fn alst_native_abi() -> u32 {
            1
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn alst_native_init(host: *const $crate::AlstHost, cfg: *const u8, len: usize) -> i32 {
            $crate::rt::init::<$t>(&__ALST_STATE, host, cfg, len)
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn alst_native_call(job: u64, method: *const u8, mlen: usize, input: *const u8, ilen: usize) -> $crate::AlstBuf {
            $crate::rt::call::<$t>(&__ALST_STATE, job, method, mlen, input, ilen)
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn alst_native_cancel(job: u64) {
            $crate::rt::cancel(job)
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn alst_native_free(buf: $crate::AlstBuf) {
            $crate::rt::free(buf)
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn alst_native_shutdown() {
            $crate::rt::shutdown::<$t>(&__ALST_STATE)
        }
    };
}
