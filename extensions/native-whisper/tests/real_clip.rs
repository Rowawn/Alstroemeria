//! Real transcription through the real library and the real host loader (SPEC §18.6). Needs a model, so it only runs when
//! `ALST_WHISPER_FIXTURES` points at a folder with `ggml-base-q5_1.bin`, `ggml-silero-v5.1.2.bin`, `es.wav` and `ja.wav`
//! (speech made with macOS `say`; see docs/ROADMAP.md, M11 status). Build the library first: `cargo build --release`.

use alst_ext::native::{Bridge, NativeInit, Natives};
use alst_ext::{Error, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Host {
    files: Vec<(String, PathBuf)>,
    progress: Mutex<Vec<f32>>,
}

impl Bridge for Host {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        match method {
            "audio.duration" => {
                let hash = params["media"].as_str().unwrap();
                let path = &self.files.iter().find(|f| f.0 == hash).ok_or_else(|| Error::Invalid("no media".into()))?.1;
                Ok(json!({ "ms": alst_audio::duration_ms(path).map_err(|e| Error::Invalid(e.to_string()))? }))
            }
            _ => Err(Error::Invalid(format!("unexpected {method}"))),
        }
    }
    fn pcm(&self, hash: &str, from: u64, to: u64, rate: u32) -> Result<Vec<f32>> {
        let path = &self.files.iter().find(|f| f.0 == hash).ok_or_else(|| Error::Invalid("no media".into()))?.1;
        alst_audio::decode_mono(path, from, to, rate).map_err(|e| Error::Invalid(e.to_string()))
    }
    fn progress(&self, _job: u64, fraction: f32, _m: &str) {
        self.progress.lock().unwrap().push(fraction);
    }
    fn log(&self, _l: u32, m: &str) {
        eprintln!("[whisper] {m}");
    }
}

fn library() -> PathBuf {
    let name = if cfg!(target_os = "macos") { "libwhisper_ext.dylib" } else if cfg!(windows) { "whisper_ext.dll" } else { "libwhisper_ext.so" };
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-whisper/release").join(name)
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

#[test]
fn transcribes_spanish_and_japanese_clips() {
    let Some(fx) = std::env::var_os("ALST_WHISPER_FIXTURES").map(PathBuf::from) else {
        eprintln!("ALST_WHISPER_FIXTURES not set: skipping");
        return;
    };
    let lib = library();
    assert!(lib.is_file(), "build the library first: {}", lib.display());
    let root = std::env::temp_dir().join(format!("alst-whisper-test-{}", std::process::id()));
    let (data, ext) = (root.join("data"), root.join("ext"));
    std::fs::create_dir_all(data.join("x")).unwrap();
    std::fs::create_dir_all(ext.join("models")).unwrap();
    let data = data.join("x");
    std::fs::copy(fx.join("ggml-base-q5_1.bin"), data.join("ggml-base-q5_1.bin")).unwrap();
    std::fs::copy(fx.join("ggml-silero-v5.1.2.bin"), ext.join("models/ggml-silero-v5.1.2.bin")).unwrap();
    let copy = root.join("lib").join(lib.file_name().unwrap());
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::copy(&lib, &copy).unwrap();

    let host = Arc::new(Host { files: vec![("es".into(), fx.join("es.wav")), ("ja".into(), fx.join("ja.wav"))], progress: Mutex::default() });
    let natives = Natives::new(&root);
    let init = NativeInit { id: "native.whisper", version: "1.0.0", data_dir: &data, ext_dir: &ext, platform: "test", library: &copy };
    let call = |m: &str, input: Value| natives.call(&init, host.clone(), natives.new_job(), m, &input);

    let info = call("info", Value::Null).unwrap();
    assert_eq!(info["engine"], "whisper.cpp");

    for (hash, lang, needles) in [("es", "es", vec!["hola", "tiempo", "sol"]), ("ja", "ja", vec!["こんにちは", "天気", "公園"])] {
        let started = std::time::Instant::now();
        let out = call("transcribe", json!({ "hash": hash, "language": lang, "model": "ggml-base-q5_1.bin", "vadModel": "ggml-silero-v5.1.2.bin", "gpu": false })).unwrap();
        let cues = out["cues"].as_array().unwrap();
        let text: String = cues.iter().map(|c| c["text"].as_str().unwrap()).collect::<Vec<_>>().join(" ");
        eprintln!("{lang}: {:?} in {:?}", text, started.elapsed());
        assert!(!cues.is_empty(), "{lang}: no cues");
        let n = norm(&text);
        let hits = needles.iter().filter(|w| n.contains(&norm(w))).count();
        assert!(hits >= 2, "{lang}: only {hits} of {needles:?} found in {text:?}");
        let mut last = 0;
        for c in cues {
            let (a, b) = (c["start"].as_u64().unwrap(), c["end"].as_u64().unwrap());
            assert!(a >= last && b >= a, "{lang}: cue times go forward: {c}");
            last = a;
        }
    }
    assert!(host.progress.lock().unwrap().iter().any(|f| *f >= 1.0), "progress reaches 1");

    // A missing model and a model path trick are refused; cancel stops a run.
    assert!(call("transcribe", json!({ "hash": "es", "language": "es", "model": "nope.bin" })).unwrap_err().to_string().contains("model-missing"));
    assert!(call("transcribe", json!({ "hash": "es", "language": "es", "model": "../x.bin" })).is_err());
    let job = natives.new_job();
    natives.cancel("native.whisper", job);
    let e = natives.call(&init, host.clone(), job, "transcribe", &json!({ "hash": "es", "language": "es", "model": "ggml-base-q5_1.bin", "gpu": false })).unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
    std::fs::remove_dir_all(root).ok();
}
