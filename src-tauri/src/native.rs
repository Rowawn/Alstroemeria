//! `alst.native.*` and `alst.files.*` (SPEC §18.1, §18.2). Logic lives in `alst-ext`; this wires it to Tauri:
//! job bookkeeping, progress events for the UI, and the bridge a library calls back into.

use crate::{AppState, Res, err};
use alst_ext::files::{self, DownloadReq, Ureq};
use alst_ext::native::{Bridge, NativeInit};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager};

/// Calls in flight, by the extension's own job number (what its worker knows) and by the core's (what a library knows).
#[derive(Default)]
pub struct Jobs {
    by_local: HashMap<(String, u64), u64>,
    by_global: HashMap<u64, (String, u64)>,
    downloads: HashMap<(String, u64), Arc<AtomicBool>>,
}

pub fn is_native_method(method: &str) -> bool {
    method.starts_with("native.") || method.starts_with("files.")
}

struct AppBridge {
    app: AppHandle,
    ext_id: String,
}

impl Bridge for AppBridge {
    fn call(&self, method: &str, params: Value) -> alst_ext::Result<Value> {
        // Libraries have no UI: nothing that shows something, opens something or starts more native work.
        if ["ui.", "native.", "reader."].iter().any(|p| method.starts_with(p)) {
            return Err(alst_ext::Error::Permission(format!("native code cannot call {method}")));
        }
        let state = self.app.state::<AppState>();
        if crate::audio::is_audio_method(method) {
            return crate::audio::call_sync(&state, &self.ext_id, method, &params).map_err(|e| {
                if e.starts_with("permission denied") { alst_ext::Error::Permission(e) } else { alst_ext::Error::Invalid(e) }
            });
        }
        crate::ext::host_call(&self.app, &state, &self.ext_id, method, &params).map_err(|e| {
            if e.starts_with("permission denied") { alst_ext::Error::Permission(e) } else { alst_ext::Error::Invalid(e) }
        })
    }

    fn pcm(&self, hash: &str, from_ms: u64, to_ms: u64, rate: u32) -> alst_ext::Result<Vec<f32>> {
        let state = self.app.state::<AppState>();
        crate::audio::pcm_for_extension(&state, &self.ext_id, hash, from_ms, to_ms, rate)
    }

    fn progress(&self, job: u64, fraction: f32, message: &str) {
        let state = self.app.state::<AppState>();
        let local = state.native_jobs.lock().ok().and_then(|j| j.by_global.get(&job).cloned());
        if let Some((ext, local)) = local {
            emit_progress(&self.app, &ext, local, fraction, message);
        }
    }

    fn log(&self, level: u32, message: &str) {
        eprintln!("[native {}] {}{message}", self.ext_id, ["", "", "warn: ", "error: "].get(level as usize).unwrap_or(&""));
    }
}

fn emit_progress(app: &AppHandle, ext: &str, job: u64, fraction: f32, message: &str) {
    let _ = app.emit("ext:progress", json!({ "extId": ext, "job": job, "fraction": fraction, "message": message }));
}

/// Everything about the calling extension this module needs, cloned out so no lock is held while native code runs.
struct Who {
    manifest: alst_ext::Manifest,
    library: Option<std::path::PathBuf>,
    ext_dir: Option<std::path::PathBuf>,
}

fn who(state: &AppState, ext_id: &str) -> Res<Who> {
    let reg = state.registry()?;
    let store = state.store()?;
    let manifest = alst_ext::host::manifest_for_call(&reg, &store, ext_id).map_err(err)?;
    if !manifest.is_native() {
        return Err(format!("permission denied: '{ext_id}' is not a native extension"));
    }
    Ok(Who { library: reg.library_path(ext_id), ext_dir: reg.ext_dir(ext_id), manifest })
}

fn job_param(p: &Value) -> Res<u64> {
    p.get("job").and_then(Value::as_u64).ok_or_else(|| "bad parameters: job (a number) is required".to_string())
}

pub async fn handle(app: AppHandle, ext_id: String, method: String, params: Value) -> Res<Value> {
    let state = app.state::<AppState>();
    let who = who(&state, &ext_id)?;
    let data_dir = files::data_dir(&state.data_dir, &ext_id);
    match method.as_str() {
        "native.call" => {
            let local = job_param(&params)?;
            let name = params.get("method").and_then(Value::as_str).ok_or("bad parameters: method is required")?.to_string();
            let input = params.get("input").cloned().unwrap_or(Value::Null);
            let library = who.library.ok_or("not available on this device")?;
            let ext_dir = who.ext_dir.ok_or("not available on this device")?;
            let global = state.natives.new_job();
            {
                let mut j = state.native_jobs.lock().map_err(err)?;
                j.by_local.insert((ext_id.clone(), local), global);
                j.by_global.insert(global, (ext_id.clone(), local));
            }
            let app2 = app.clone();
            let id = ext_id.clone();
            let version = who.manifest.version.clone();
            let r = tauri::async_runtime::spawn_blocking(move || {
                let state = app2.state::<AppState>();
                let bridge: Arc<dyn Bridge> = Arc::new(AppBridge { app: app2.clone(), ext_id: id.clone() });
                let init = NativeInit { id: &id, version: &version, data_dir: &data_dir, ext_dir: &ext_dir, platform: alst_ext::host::platform(), library: &library };
                state.natives.call(&init, bridge, global, &name, &input)
            })
            .await
            .map_err(err)?;
            if let Ok(mut j) = state.native_jobs.lock() {
                j.by_local.remove(&(ext_id.clone(), local));
                j.by_global.remove(&global);
            }
            r.map_err(err)
        }
        "native.cancel" => {
            let local = job_param(&params)?;
            let (global, dl) = {
                let j = state.native_jobs.lock().map_err(err)?;
                (j.by_local.get(&(ext_id.clone(), local)).copied(), j.downloads.get(&(ext_id.clone(), local)).cloned())
            };
            if let Some(g) = global {
                state.natives.cancel(&ext_id, g);
            }
            if let Some(flag) = dl {
                flag.store(true, Ordering::Relaxed);
            }
            Ok(Value::Null)
        }
        "files.download" => {
            let local = job_param(&params)?;
            let req: DownloadReq = serde_json::from_value(params).map_err(|e| format!("bad parameters: {e}"))?;
            let flag = Arc::new(AtomicBool::new(false));
            state.native_jobs.lock().map_err(err)?.downloads.insert((ext_id.clone(), local), flag.clone());
            let app2 = app.clone();
            let id = ext_id.clone();
            let r = tauri::async_runtime::spawn_blocking(move || {
                let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
                files::download(&who.manifest, &data_dir, &req, &Ureq, &flag, &mut |done, total| {
                    if last.elapsed() >= std::time::Duration::from_millis(150) || Some(done) == total {
                        last = std::time::Instant::now();
                        let f = total.filter(|t| *t > 0).map_or(0.0, |t| done as f32 / t as f32);
                        emit_progress(&app2, &id, local, f, &format!("{done} of {} bytes", total.unwrap_or(0)));
                    }
                })
            })
            .await
            .map_err(err)?;
            if let Ok(mut j) = state.native_jobs.lock() {
                j.downloads.remove(&(ext_id.clone(), local));
            }
            r.map(|i| json!({ "name": i.name, "bytes": i.bytes })).map_err(err)
        }
        "files.list" => Ok(json!(files::list(&data_dir).map_err(err)?)),
        "files.usage" => Ok(json!({ "bytes": files::usage(&data_dir) })),
        "files.delete" => {
            let name = params.get("name").and_then(Value::as_str).ok_or("bad parameters: name is required")?;
            Ok(json!(files::delete(&data_dir, name).map_err(err)?))
        }
        m => Err(format!("unknown method {m}")),
    }
}
