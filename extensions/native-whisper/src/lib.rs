//! Whisper (whisper.cpp through `whisper-rs`) as an Alstroemeria native extension (SPEC §18.6).
//!
//! Methods (JSON in, JSON out):
//! * `info` → `{engine, gpu}`
//! * `transcribe {hash, language, model, vadModel?, threads?, gpu?, from?, to?}` → `{cues: [{start, end, text}], engine, language}`.
//!   Audio comes from the host in chunks of about 10 minutes (`host->pcm`), each cut at the quietest second of its last 30 s.
//!   Progress goes to the host; cancel stops between whisper segments.
//! * `benchmark {hash, from?, model, threads?, gpu?}` → `{audioMs, tookMs, minutesPerHour}` on up to 30 s of audio.

use alst_native::{Config, Error, Handler, Host, Job, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const RATE: u32 = 16_000;
const CHUNK_MS: u64 = 10 * 60 * 1000;
const CUT_WINDOW_MS: u64 = 30 * 1000;
const MIN_CHUNK_MS: u64 = 3 * 60 * 1000;

struct Whisper {
    host: Host,
    data_dir: String,
    ext_dir: String,
    /// The loaded model, reused between calls: `(path, gpu, context)`.
    ctx: Mutex<Option<(String, bool, Arc<WhisperContext>)>>,
}

fn err(code: &str, m: impl std::fmt::Display) -> Error {
    Error::new(code, m.to_string())
}

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

impl Whisper {
    /// A model file name from the extension's data folder only: no paths from the caller.
    fn model_path(&self, name: &str) -> Result<String, Error> {
        let ok = !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        if !ok {
            return Err(err("model", format!("invalid model name '{name}'")));
        }
        let p = std::path::Path::new(&self.data_dir).join(name);
        if !p.is_file() {
            return Err(err("model-missing", format!("the model {name} is not downloaded")));
        }
        Ok(p.to_string_lossy().into_owned())
    }

    fn context(&self, path: &str, gpu: bool) -> Result<Arc<WhisperContext>, Error> {
        let mut g = self.ctx.lock().unwrap();
        if let Some((p, g_flag, c)) = g.as_ref() {
            if p == path && *g_flag == gpu {
                return Ok(c.clone());
            }
        }
        let mut params = WhisperContextParameters::default();
        params.use_gpu(gpu);
        let c = Arc::new(WhisperContext::new_with_params(path, params).map_err(|e| err("model", format!("can't load the model: {e}")))?);
        *g = Some((path.to_string(), gpu, c.clone()));
        Ok(c)
    }

    /// Transcribe one buffer; segment times are offset by `offset_ms`.
    #[allow(clippy::too_many_arguments)]
    fn run(&self, ctx: &WhisperContext, samples: &[f32], offset_ms: u64, language: Option<&str>, threads: i32, vad: Option<&str>, cancel: Arc<AtomicBool>) -> Result<Vec<Value>, Error> {
        let mut state = ctx.create_state().map_err(|e| err("whisper", e))?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_n_threads(threads);
        params.set_language(language);
        params.set_translate(false);
        params.set_no_context(true);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_special(false);
        params.set_print_timestamps(false);
        params.set_suppress_nst(true);
        if let Some(model) = vad {
            // whisper-rs insists on the path being set before VAD is enabled.
            params.set_vad_model_path(Some(model));
            params.enable_vad(true);
        }
        // whisper-rs 0.16's `set_abort_callback_safe` hands its trampoline a pointer of the wrong type (every run aborts), so the
        // raw callback is used; `cancel` outlives `state.full` below.
        unsafe extern "C" fn aborted(user: *mut std::ffi::c_void) -> bool {
            unsafe { &*(user as *const AtomicBool) }.load(Ordering::Relaxed)
        }
        unsafe {
            params.set_abort_callback(Some(aborted));
            params.set_abort_callback_user_data(Arc::as_ptr(&cancel) as *mut std::ffi::c_void);
        }
        state.full(params, samples).map_err(|e| err("whisper", e))?;
        let mut cues = Vec::new();
        for seg in state.as_iter() {
            let text = seg.to_str_lossy().map_err(|e| err("whisper", e))?.trim().to_string();
            if text.is_empty() {
                continue;
            }
            // Timestamps are in centiseconds.
            let (a, b) = (seg.start_timestamp().max(0) as u64 * 10, seg.end_timestamp().max(0) as u64 * 10);
            cues.push(json!({ "start": offset_ms + a, "end": offset_ms + b.max(a), "text": text }));
        }
        Ok(cues)
    }

    fn params_of(&self, input: &Value) -> Result<(Arc<WhisperContext>, i32, Option<String>), Error> {
        let model = self.model_path(str_of(input, "model").unwrap_or(""))?;
        // Metal only on Apple silicon: ggml's Metal backend aborts the process on the Intel Macs' GPUs (seen on an Iris Plus).
        let gpu = input.get("gpu").and_then(Value::as_bool).unwrap_or(true) && cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let threads = input.get("threads").and_then(Value::as_i64).filter(|t| *t > 0).unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get().min(8) as i64)) as i32;
        // The voice activity model ships in the package, next to the library.
        let vad = match str_of(input, "vadModel") {
            Some(v) if !v.is_empty() => {
                let p = std::path::Path::new(&self.ext_dir).join("models").join(v);
                if v.contains(['/', '\\']) || !p.is_file() {
                    return Err(err("model-missing", format!("voice activity model {v} is not in the package")));
                }
                Some(p.to_string_lossy().into_owned())
            }
            _ => None,
        };
        Ok((self.context(&model, gpu)?, threads, vad))
    }
}

/// Offset (in samples) of the quietest second within the last `CUT_WINDOW_MS` of `samples`.
fn quietest_cut(samples: &[f32]) -> usize {
    let win = RATE as usize;
    let span = (CUT_WINDOW_MS as usize * RATE as usize / 1000).min(samples.len().saturating_sub(win));
    if span == 0 {
        return samples.len();
    }
    let start = samples.len() - span - win;
    let step = RATE as usize / 10;
    let mut best = (f32::MAX, samples.len());
    let mut at = start;
    while at + win <= samples.len() {
        let e: f32 = samples[at..at + win].iter().map(|x| x * x).sum();
        if e < best.0 {
            best = (e, at + win / 2);
        }
        at += step;
    }
    best.1
}

fn lang_for(code: &str) -> Option<&'static str> {
    let two = code.split(['-', '_']).next().unwrap_or("");
    if two.len() != 2 {
        return None;
    }
    whisper_rs::get_lang_id(two).and_then(whisper_rs::get_lang_str)
}

impl Handler for Whisper {
    fn new(host: Host, cfg: Config) -> Result<Self, String> {
        Ok(Whisper { host, data_dir: cfg.data_dir, ext_dir: cfg.ext_dir, ctx: Mutex::new(None) })
    }

    fn call(&self, job: &Job, method: &str, input: Value) -> Result<Value, Error> {
        match method {
            "info" => Ok(json!({ "engine": "whisper.cpp", "gpu": cfg!(all(target_os = "macos", target_arch = "aarch64")) })),
            "transcribe" => {
                let hash = str_of(&input, "hash").ok_or_else(|| err("input", "hash is required"))?.to_string();
                let language = str_of(&input, "language").and_then(lang_for);
                let (ctx, threads, vad) = self.params_of(&input)?;
                let from = input.get("from").and_then(Value::as_u64).unwrap_or(0);
                let total = self.host.call("audio.duration", &json!({ "media": hash })).ok().and_then(|v| v.get("ms").and_then(Value::as_u64));
                let to = input.get("to").and_then(Value::as_u64).or(total);
                let mut cues: Vec<Value> = Vec::new();
                let mut t = from;
                self.host.progress(job, 0.0, "Reading audio");
                loop {
                    if job.is_cancelled() {
                        return Err(err("cancelled", "stopped"));
                    }
                    let end = to.map_or(t + CHUNK_MS, |to| (t + CHUNK_MS).min(to));
                    if end <= t {
                        break;
                    }
                    let samples = self.host.pcm(&hash, t, end, RATE)?;
                    if samples.is_empty() {
                        break;
                    }
                    let full = samples.len() as u64 * 1000 / RATE as u64 + 500 >= end - t;
                    let last = !full || to.is_some_and(|to| end >= to);
                    let used = if last || (samples.len() as u64 * 1000 / RATE as u64) < MIN_CHUNK_MS { samples.len() } else { quietest_cut(&samples) };
                    let chunk_ms = used as u64 * 1000 / RATE as u64;
                    let done = (t - from) as f32;
                    let span = to.map_or(0.0, |to| (to - from) as f32);
                    let progress = |frac_in_chunk: f32| if span > 0.0 { ((done + frac_in_chunk * chunk_ms as f32) / span).min(0.99) } else { 0.0 };
                    self.host.progress(job, progress(0.0), &format!("Transcribing from {}:{:02}", t / 60_000, t / 1000 % 60));
                    let mut got = self.run(&ctx, &samples[..used], t, language, threads, vad.as_deref(), job.cancel_flag())?;
                    if job.is_cancelled() {
                        return Err(err("cancelled", "stopped"));
                    }
                    cues.append(&mut got);
                    t += chunk_ms.max(1);
                    self.host.progress(job, progress(1.0), "Transcribing");
                    if last {
                        break;
                    }
                }
                self.host.progress(job, 1.0, "Done");
                Ok(json!({ "cues": cues, "engine": "whisper.cpp", "language": language }))
            }
            "benchmark" => {
                let hash = str_of(&input, "hash").ok_or_else(|| err("input", "hash is required"))?;
                let from = input.get("from").and_then(Value::as_u64).unwrap_or(0);
                let (ctx, threads, vad) = self.params_of(&input)?;
                let samples = self.host.pcm(hash, from, from + 30_000, RATE)?;
                if samples.len() < RATE as usize * 5 {
                    return Err(err("benchmark", "the audio is too short to measure"));
                }
                let started = std::time::Instant::now();
                self.run(&ctx, &samples, 0, str_of(&input, "language").and_then(lang_for), threads, vad.as_deref(), job.cancel_flag())?;
                let took = started.elapsed().as_millis() as u64;
                let audio_ms = samples.len() as u64 * 1000 / RATE as u64;
                let per_hour = took as f64 / audio_ms as f64 * 60.0;
                Ok(json!({ "audioMs": audio_ms, "tookMs": took, "minutesPerHour": (per_hour * 10.0).round() / 10.0 }))
            }
            _ => Err(Error::new("unknown-method", method)),
        }
    }

    fn shutdown(&self) {
        *self.ctx.lock().unwrap() = None;
    }
}

alst_native::export!(Whisper);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_lands_in_the_quietest_second_of_the_last_30_seconds() {
        // 10 minutes of a loud tone with one silent second 12 s before the end.
        let n = 10 * 60 * RATE as usize;
        let mut s: Vec<f32> = (0..n).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
        let quiet = n - 12 * RATE as usize;
        s[quiet..quiet + RATE as usize].iter_mut().for_each(|x| *x = 0.0);
        let cut = quietest_cut(&s);
        assert!(cut >= quiet && cut <= quiet + RATE as usize, "cut at {} (silence {quiet}..{})", cut, quiet + RATE as usize);
        // Short input: no earlier cut than the end.
        assert_eq!(quietest_cut(&[0.1; 100]), 100);
    }

    #[test]
    fn languages_map_to_whisper_codes_or_auto() {
        assert_eq!(lang_for("es"), Some("es"));
        assert_eq!(lang_for("ja"), Some("ja"));
        assert_eq!(lang_for("pt-BR"), Some("pt"));
        assert_eq!(lang_for("tlh"), None);
        assert_eq!(lang_for("xx"), None);
    }
}
