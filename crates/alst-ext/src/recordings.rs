//! Recordings made through `alst.ui.record` (SPEC §18.4): WAV files under `<app-data>/recordings/<extension id>/<id>.wav`,
//! listed in the device-local `local_recordings` table. Never synced and never in the media store.

use crate::manifest::Manifest;
use crate::perm::{Need, allows};
use crate::{Error, Result};
use alst_core::Store;
use serde_json::{Value, json};
use std::path::Path;

/// A recording is at most this long (SPEC §18.4) and is 16 kHz mono 16-bit PCM.
pub const MAX_MS: u64 = 60_000;
const RATE: u32 = 16_000;
const MAX_BYTES: usize = 44 + (MAX_MS as usize + 1000) * RATE as usize * 2 / 1000;

fn core_err(e: alst_core::Error) -> Error {
    Error::Invalid(e.to_string())
}

fn need_mic(m: &Manifest) -> Result<()> {
    if allows(m, &Need::Microphone) { Ok(()) } else { Err(Error::Permission(format!("'{}' needs the microphone permission", m.id))) }
}

/// Check a WAV file as the recorder makes it (RIFF, PCM, mono, 16 kHz, 16-bit) and return its length in ms.
pub fn wav_duration_ms(wav: &[u8]) -> Result<u64> {
    let bad = |m: &str| Err(Error::Invalid(format!("not a recording: {m}")));
    if wav.len() < 44 || wav.len() > MAX_BYTES {
        return bad("size");
    }
    if &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" || &wav[12..16] != b"fmt " || &wav[36..40] != b"data" {
        return bad("header");
    }
    let u16_at = |i: usize| u16::from_le_bytes([wav[i], wav[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([wav[i], wav[i + 1], wav[i + 2], wav[i + 3]]);
    if u16_at(20) != 1 || u16_at(22) != 1 || u32_at(24) != RATE || u16_at(34) != 16 {
        return bad("must be 16 kHz mono 16-bit PCM");
    }
    let data = u32_at(40) as usize;
    if data + 44 != wav.len() {
        return bad("length");
    }
    let ms = data as u64 * 1000 / (RATE as u64 * 2);
    if ms > MAX_MS + 1000 {
        return bad("too long");
    }
    Ok(ms)
}

/// Store a recording for `m` (needs `microphone`). Returns `{recordingId, durationMs}`.
pub fn save(store: &mut Store, dir: &Path, m: &Manifest, wav: &[u8], source: &Value) -> Result<Value> {
    need_mic(m)?;
    let ms = wav_duration_ms(wav)?;
    let id = alst_core::store::new_id();
    let path = crate::audio_api::recording_path(dir, &m.id, &id)?;
    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
    std::fs::write(&path, wav)?;
    if let Err(e) = store.recording_add(&id, &m.id, ms as i64, source, wav.len() as i64) {
        let _ = std::fs::remove_file(&path);
        return Err(core_err(e));
    }
    Ok(json!({ "recordingId": id, "durationMs": ms }))
}

/// `alst.audio.recordings.<name>` (needs `microphone`): list, delete, deleteAll, usage; always the caller's own.
pub fn call(store: &mut Store, dir: &Path, m: &Manifest, name: &str, p: &Value) -> Result<Value> {
    need_mic(m)?;
    match name {
        "list" => Ok(json!(store.recordings_of(&m.id).map_err(core_err)?)),
        "usage" => {
            let rows = store.recordings_of(&m.id).map_err(core_err)?;
            Ok(json!({ "count": rows.len(), "bytes": rows.iter().map(|r| r.bytes).sum::<i64>() }))
        }
        "delete" => {
            let id = p.get("id").and_then(Value::as_str).ok_or_else(|| Error::Invalid("id is required".into()))?;
            let path = crate::audio_api::recording_path(dir, &m.id, id)?;
            let owned = store.recording_delete(&m.id, id).map_err(core_err)?;
            let _ = std::fs::remove_file(path);
            Ok(json!(owned))
        }
        "deleteAll" => {
            let n = store.recordings_delete_all(&m.id).map_err(core_err)?;
            let _ = std::fs::remove_dir_all(dir.join(&m.id));
            Ok(json!(n))
        }
        _ => Err(Error::Invalid(format!("unknown method audio.recordings.{name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str, perms: &[&str]) -> Manifest {
        Manifest::parse(
            &json!({
                "id": id, "name": "R", "version": "1.0.0", "kind": "module", "license": "MIT", "apiVersion": "^1.0",
                "targets": ["*"], "runtime": { "type": "js", "entry": "m.js" }, "permissions": perms
            })
            .to_string(),
        )
        .unwrap()
    }

    pub fn wav(ms: u64) -> Vec<u8> {
        let data = vec![0u8; (ms * RATE as u64 * 2 / 1000) as usize];
        let mut b = b"RIFF".to_vec();
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&RATE.to_le_bytes());
        b.extend_from_slice(&(RATE * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        b
    }

    #[test]
    fn save_list_usage_delete_and_ownership() {
        let dir = std::env::temp_dir().join(format!("alst-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = Store::open_in_memory().unwrap();
        let (a, b, none) = (manifest("mod.a", &["microphone"]), manifest("mod.b", &["microphone"]), manifest("mod.n", &[]));
        assert!(matches!(save(&mut store, &dir, &none, &wav(500), &json!({})), Err(Error::Permission(_))));
        let r1 = save(&mut store, &dir, &a, &wav(1500), &json!({ "partId": "p1" })).unwrap();
        let r2 = save(&mut store, &dir, &a, &wav(500), &json!({})).unwrap();
        save(&mut store, &dir, &b, &wav(500), &json!({})).unwrap();
        assert_eq!(r1["durationMs"], 1500);
        let id1 = r1["recordingId"].as_str().unwrap();
        assert!(dir.join("mod.a").join(format!("{id1}.wav")).is_file());
        let list = call(&mut store, &dir, &a, "list", &json!({})).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert_eq!(list[1]["source"]["partId"], "p1");
        assert_eq!(call(&mut store, &dir, &a, "usage", &json!({})).unwrap(), json!({ "count": 2, "bytes": 48044 + 16044 }));
        // B cannot delete A's recording.
        assert_eq!(call(&mut store, &dir, &b, "delete", &json!({ "id": id1 })).unwrap(), json!(false));
        assert!(dir.join("mod.a").join(format!("{id1}.wav")).is_file(), "B's attempt left the file");
        assert_eq!(call(&mut store, &dir, &a, "delete", &json!({ "id": id1 })).unwrap(), json!(true));
        assert!(!dir.join("mod.a").join(format!("{id1}.wav")).exists());
        assert_eq!(call(&mut store, &dir, &a, "list", &json!({})).unwrap().as_array().unwrap().len(), 1);
        assert!(call(&mut store, &dir, &none, "list", &json!({})).is_err());
        assert_eq!(call(&mut store, &dir, &a, "deleteAll", &json!({})).unwrap(), json!(1));
        assert!(!dir.join("mod.a").exists() && dir.join("mod.b").exists());
        let _ = r2;
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn only_recorder_made_wav_files_are_accepted() {
        assert_eq!(wav_duration_ms(&wav(2000)).unwrap(), 2000);
        assert!(wav_duration_ms(&wav(61_500)).is_err(), "over a minute");
        assert!(wav_duration_ms(b"RIFF....WAVE").is_err());
        let mut stereo = wav(500);
        stereo[22] = 2;
        assert!(wav_duration_ms(&stereo).is_err());
        let mut truncated = wav(500);
        truncated.pop();
        assert!(wav_duration_ms(&truncated).is_err());
        assert!(wav_duration_ms(&vec![0u8; 3_000_000]).is_err());
    }
}
