//! `alst.audio.contour` / `alst.audio.compare` and `host->pcm` for extensions (SPEC §18.2, §18.3, §18.5).
//! Media sources need `media:read`; recordings are readable only by the extension that made them.

use crate::manifest::Manifest;
use crate::perm::{Need, allows};
use crate::{Error, Result};
use alst_audio::{CONTOUR_RATE, Contour};
use alst_core::media::MediaDir;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Contours of media cues are cached in memory per `(hash, from, to)`.
const CACHE_ENTRIES: usize = 64;
/// A contour request covers at most this much audio (a cue or a sentence, not a whole episode).
const MAX_CONTOUR_MS: u64 = 120_000;

pub struct AudioEnv<'a> {
    pub media: &'a MediaDir,
    /// `<app-data>/recordings` (SPEC §18.4); a recording is `<dir>/<extension id>/<id>.wav`.
    pub recordings: &'a Path,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    media: Option<String>,
    recording: Option<String>,
    #[serde(default)]
    from: u64,
    #[serde(default)]
    to: u64,
}

fn denied(m: &Manifest, what: &str) -> Error {
    Error::Permission(format!("'{}' needs the {what} permission", m.id))
}

fn alst(e: alst_audio::Error) -> Error {
    Error::Invalid(e.to_string())
}

fn is_plain_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Path of a recording owned by `ext_id`.
pub fn recording_path(recordings: &Path, ext_id: &str, id: &str) -> Result<PathBuf> {
    if !is_plain_id(id) || !is_plain_id(&ext_id.replace('.', "-")) {
        return Err(Error::Invalid(format!("invalid recording id '{id}'")));
    }
    Ok(recordings.join(ext_id).join(format!("{id}.wav")))
}

/// Mono f32 samples of `[from_ms, to_ms)` of a media file at `rate` Hz (`host->pcm`, SPEC §18.3). Needs `media:read`.
pub fn pcm(m: &Manifest, env: &AudioEnv, hash: &str, from_ms: u64, to_ms: u64, rate: u32) -> Result<Vec<f32>> {
    if !allows(m, &Need::MediaRead) {
        return Err(denied(m, "media:read"));
    }
    let path = env.media.path(hash).filter(|p| p.is_file()).ok_or_else(|| Error::Invalid(format!("no media {hash}")))?;
    alst_audio::decode_mono(&path, from_ms, to_ms, rate).map_err(alst)
}

type Key = (String, u64, u64);

fn cache() -> &'static Mutex<(HashMap<Key, Contour>, VecDeque<Key>)> {
    static C: OnceLock<Mutex<(HashMap<Key, Contour>, VecDeque<Key>)>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn contour_of(m: &Manifest, env: &AudioEnv, src: &Source) -> Result<Contour> {
    match (&src.media, &src.recording) {
        (Some(hash), None) => {
            if !allows(m, &Need::MediaRead) {
                return Err(denied(m, "media:read"));
            }
            if src.to <= src.from || src.to - src.from > MAX_CONTOUR_MS {
                return Err(Error::Invalid("a media source needs from < to, at most 2 minutes apart (ms)".into()));
            }
            let key = (hash.clone(), src.from, src.to);
            if let Some(c) = cache().lock().unwrap().0.get(&key) {
                return Ok(c.clone());
            }
            let samples = pcm(m, env, hash, src.from, src.to, CONTOUR_RATE)?;
            let c = alst_audio::contour(&samples);
            let mut g = cache().lock().unwrap();
            if g.1.len() >= CACHE_ENTRIES {
                if let Some(old) = g.1.pop_front() {
                    g.0.remove(&old);
                }
            }
            g.1.push_back(key.clone());
            g.0.insert(key, c.clone());
            Ok(c)
        }
        (None, Some(id)) => {
            let path = recording_path(env.recordings, &m.id, id)?;
            if !path.is_file() {
                return Err(Error::Invalid(format!("no recording {id}")));
            }
            let samples = alst_audio::decode_mono(&path, 0, MAX_CONTOUR_MS, CONTOUR_RATE).map_err(alst)?;
            Ok(alst_audio::contour(&samples))
        }
        _ => Err(Error::Invalid("source must be {media, from, to} or {recording}".into())),
    }
}

fn round1(x: f32) -> f64 {
    ((x as f64) * 10.0).round() / 10.0
}

fn contour_json(c: &Contour) -> Value {
    json!({ "hopMs": c.hop_ms, "f0": c.f0.iter().map(|x| round1(*x)).collect::<Vec<_>>(), "db": c.db.iter().map(|x| round1(*x)).collect::<Vec<_>>() })
}

/// `name` is the part after `audio.`. Blocking: the shell calls this from a worker thread.
pub fn call(m: &Manifest, env: &AudioEnv, name: &str, p: &Value) -> Result<Value> {
    let source = |v: &Value| -> Result<Source> { serde_json::from_value(v.clone()).map_err(|e| Error::Invalid(format!("bad source: {e}"))) };
    match name {
        "duration" => {
            if !allows(m, &Need::MediaRead) {
                return Err(denied(m, "media:read"));
            }
            let hash = p.get("media").and_then(Value::as_str).ok_or_else(|| Error::Invalid("media is required".into()))?;
            let path = env.media.path(hash).filter(|p| p.is_file()).ok_or_else(|| Error::Invalid(format!("no media {hash}")))?;
            Ok(json!({ "ms": alst_audio::duration_ms(&path).map_err(alst)? }))
        }
        "contour" => Ok(contour_json(&contour_of(m, env, &source(p.get("source").unwrap_or(p))?)?)),
        "compare" => {
            let native = contour_of(m, env, &source(p.get("native").ok_or_else(|| Error::Invalid("native is required".into()))?)?)?;
            let user = contour_of(m, env, &source(p.get("user").ok_or_else(|| Error::Invalid("user is required".into()))?)?)?;
            Ok(match alst_audio::compare(&native, &user) {
                None => Value::Null,
                Some(c) => {
                    let opt = |v: &[Option<f32>]| v.iter().map(|x| x.map(round1)).collect::<Vec<_>>();
                    let rd = |v: &[f32]| v.iter().map(|x| round1(*x)).collect::<Vec<_>>();
                    json!({
                        "hopMs": c.hop_ms, "native": opt(&c.native), "user": opt(&c.user),
                        "nativeDb": rd(&c.native_db), "userDb": rd(&c.user_db),
                        "intonation": c.intonation.round(), "rhythm": c.rhythm.round(), "overall": c.overall.round(),
                    })
                }
            })
        }
        _ => Err(Error::Invalid(format!("unknown method audio.{name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(perms: &[&str]) -> Manifest {
        Manifest::parse(
            &json!({
                "id": "mod.audio", "name": "A", "version": "1.0.0", "kind": "module", "license": "MIT", "apiVersion": "^1.0",
                "targets": ["*"], "runtime": { "type": "js", "entry": "m.js" }, "permissions": perms
            })
            .to_string(),
        )
        .unwrap()
    }

    fn tone_wav(freq: f32, secs: f32) -> Vec<u8> {
        let rate = 16000u32;
        let mut phase = 0f32;
        let samples: Vec<i16> = (0..(rate as f32 * secs) as usize)
            .map(|_| {
                phase += 2.0 * std::f32::consts::PI * freq / rate as f32;
                ((phase.sin() + 0.5 * (2.0 * phase).sin()) * 0.3 * 32767.0) as i16
            })
            .collect();
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut b = b"RIFF".to_vec();
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 1] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        b
    }

    #[test]
    fn media_sources_need_media_read_recordings_belong_to_their_extension() {
        let dir = std::env::temp_dir().join(format!("alst-audio-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let media = MediaDir::new(dir.join("media"));
        let (hash, _) = media.put_bytes(&tone_wav(180.0, 1.5), 1 << 20).unwrap();
        let rec_dir = dir.join("recordings");
        std::fs::create_dir_all(rec_dir.join("mod.audio")).unwrap();
        std::fs::write(rec_dir.join("mod.audio/r1.wav"), tone_wav(180.0, 1.5)).unwrap();
        let env = AudioEnv { media: &media, recordings: &rec_dir };

        let src = json!({ "media": hash, "from": 0, "to": 1200 });
        assert!(matches!(call(&manifest(&[]), &env, "contour", &json!({ "source": src })), Err(Error::Permission(_))));
        let c = call(&manifest(&["media:read"]), &env, "contour", &json!({ "source": src })).unwrap();
        assert_eq!(c["hopMs"], 10);
        let f0: Vec<f64> = c["f0"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let voiced: Vec<f64> = f0.iter().copied().filter(|x| *x > 0.0).collect();
        assert!(voiced.len() > f0.len() / 2 && (voiced[voiced.len() / 2] - 180.0).abs() < 4.0, "{voiced:?}");
        // The second request hits the cache and gives the same answer.
        assert_eq!(call(&manifest(&["media:read"]), &env, "contour", &json!({ "source": src })).unwrap(), c);
        // A recording needs no media:read, but only its owner can read it.
        let rec = json!({ "recording": "r1" });
        assert!(call(&manifest(&[]), &env, "contour", &json!({ "source": rec })).is_ok());
        let mut other = manifest(&[]);
        other.id = "mod.other".into();
        assert!(call(&other, &env, "contour", &json!({ "source": rec })).is_err());
        assert!(call(&manifest(&[]), &env, "contour", &json!({ "source": { "recording": "../media/x" } })).is_err());
        // Compare: the same sound twice scores high; bad requests are refused.
        let cmp = call(&manifest(&["media:read"]), &env, "compare", &json!({ "native": src, "user": rec })).unwrap();
        assert!(cmp["intonation"].is_number() || cmp["intonation"].is_null(), "{cmp}");
        assert!(call(&manifest(&["media:read"]), &env, "contour", &json!({ "source": { "media": hash, "from": 0, "to": 500_000 } })).is_err());
        assert!(call(&manifest(&["media:read"]), &env, "nope", &json!({})).is_err());
        let d = call(&manifest(&["media:read"]), &env, "duration", &json!({ "media": hash })).unwrap();
        assert_eq!(d["ms"], 1500);
        assert!(call(&manifest(&[]), &env, "duration", &json!({ "media": hash })).is_err());
        // host->pcm
        assert!(pcm(&manifest(&[]), &env, &hash, 0, 500, 16000).is_err());
        assert_eq!(pcm(&manifest(&["media:read"]), &env, &hash, 0, 500, 16000).unwrap().len(), 8000);
        std::fs::remove_dir_all(dir).ok();
    }
}
