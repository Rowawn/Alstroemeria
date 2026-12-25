//! Audio for extensions (SPEC §18.3, §18.5). Logic lives in `alst-ext::audio_api`; this wires state and threads.

use crate::{AppState, Res, err};
use alst_ext::audio_api::{self, AudioEnv};
use serde_json::Value;
use tauri::{AppHandle, Manager};

fn manifest(state: &AppState, ext_id: &str) -> Res<alst_ext::Manifest> {
    let reg = state.registry()?;
    let store = state.store()?;
    alst_ext::host::manifest_for_call(&reg, &store, ext_id).map_err(err)
}

/// `host->pcm` for a native library: checks `media:read` against the extension's manifest.
pub fn pcm_for_extension(state: &AppState, ext_id: &str, hash: &str, from_ms: u64, to_ms: u64, rate: u32) -> alst_ext::Result<Vec<f32>> {
    let m = manifest(state, ext_id).map_err(alst_ext::Error::Invalid)?;
    let recordings = state.data_dir.join("recordings");
    audio_api::pcm(&m, &AudioEnv { media: &state.media, recordings: &recordings }, hash, from_ms, to_ms, rate)
}

pub fn is_audio_method(method: &str) -> bool {
    method.starts_with("audio.") && !method.starts_with("audio.recordings.")
}

/// The same call on the current thread (a native library calling back from its own call thread).
pub fn call_sync(state: &AppState, ext_id: &str, method: &str, params: &Value) -> Res<Value> {
    let m = manifest(state, ext_id)?;
    let recordings = state.data_dir.join("recordings");
    audio_api::call(&m, &AudioEnv { media: &state.media, recordings: &recordings }, method.strip_prefix("audio.").unwrap_or(method), params).map_err(err)
}

/// `alst.audio.contour` / `compare` on a blocking thread (decoding and pitch tracking take a while).
pub async fn handle(app: AppHandle, ext_id: String, method: String, params: Value) -> Res<Value> {
    let m = manifest(&app.state::<AppState>(), &ext_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let recordings = state.data_dir.join("recordings");
        let name = method.strip_prefix("audio.").unwrap_or(&method);
        audio_api::call(&m, &AudioEnv { media: &state.media, recordings: &recordings }, name, &params).map_err(err)
    })
    .await
    .map_err(err)?
}
