//! `alst-ext::native` against a real library built from `tests/fixtures/native-test` (SPEC §18.1).

use alst_ext::native::{Bridge, MAX_CONCURRENT, NativeInit, Natives};
use alst_ext::{Error, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

fn library() -> &'static PathBuf {
    static LIB: OnceLock<PathBuf> = OnceLock::new();
    LIB.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = root.join("../../target/native-fixture");
        let status = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["build", "--quiet", "--manifest-path"])
            .arg(root.join("tests/fixtures/native-test/Cargo.toml"))
            .env("CARGO_TARGET_DIR", &target)
            .status()
            .expect("run cargo");
        assert!(status.success(), "building the fixture failed");
        let name = if cfg!(target_os = "macos") {
            "libnative_test.dylib"
        } else if cfg!(windows) {
            "native_test.dll"
        } else {
            "libnative_test.so"
        };
        target.join("debug").join(name)
    })
}

#[derive(Default)]
struct TestBridge {
    progress: Mutex<Vec<(u64, f32, String)>>,
    logs: Mutex<Vec<String>>,
}

impl Bridge for TestBridge {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        match method {
            "terms.get" => Ok(json!({"got": params})),
            "ui.record" => Err(Error::Permission("no UI from native code".into())),
            _ => Err(Error::Invalid(format!("unknown method {method}"))),
        }
    }
    fn pcm(&self, hash: &str, _from: u64, _to: u64, rate: u32) -> Result<Vec<f32>> {
        if hash == "good" { Ok(vec![0.5; rate as usize / 100]) } else { Err(Error::Invalid("no such media".into())) }
    }
    fn progress(&self, job: u64, fraction: f32, message: &str) {
        self.progress.lock().unwrap().push((job, fraction, message.into()));
    }
    fn log(&self, _level: u32, message: &str) {
        self.logs.lock().unwrap().push(message.into());
    }
}

struct Fx {
    dir: tempfile_dir::Dir,
    natives: Arc<Natives>,
    bridge: Arc<TestBridge>,
    id: String,
    lib: PathBuf,
}

mod tempfile_dir {
    pub struct Dir(pub std::path::PathBuf);
    impl Dir {
        pub fn new(tag: &str) -> Dir {
            let p = std::env::temp_dir().join(format!("alst-native-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn fx(id: &str) -> Fx {
    let dir = tempfile_dir::Dir::new(id);
    let natives = Arc::new(Natives::new(&dir.0));
    // A library's statics are shared per file, so every test loads its own copy (as every extension has its own file).
    let lib = dir.0.join(format!("copy-{id}.{}", library().extension().unwrap().to_string_lossy()));
    std::fs::copy(library(), &lib).unwrap();
    Fx { dir, natives, bridge: Arc::new(TestBridge::default()), id: id.into(), lib }
}

impl Fx {
    fn call(&self, method: &str, input: Value) -> Result<Value> {
        self.call_job(self.natives.new_job(), method, input)
    }
    fn call_job(&self, job: u64, method: &str, input: Value) -> Result<Value> {
        let data = self.dir.0.join("extdata").join(&self.id);
        let init = NativeInit { id: &self.id, version: "1.0.0", data_dir: &data, ext_dir: &self.dir.0, platform: "test", library: &self.lib };
        self.natives.call(&init, self.bridge.clone(), job, method, &input)
    }
}

#[test]
fn echo_data_dir_and_errors() {
    let f = fx("t-echo");
    assert_eq!(f.call("echo", json!({"a": [1, "é"]})).unwrap(), json!({"a": [1, "é"]}));
    assert_eq!(f.call("extDir", Value::Null).unwrap().as_str().unwrap(), f.dir.0.to_str().unwrap());
    let dd = f.call("dataDir", Value::Null).unwrap();
    assert!(dd.as_str().unwrap().ends_with("extdata/t-echo"));
    assert!(Path::new(dd.as_str().unwrap()).is_dir(), "dataDir is created");
    let e = f.call("fail", Value::Null).unwrap_err().to_string();
    assert!(e.contains("boom") && e.contains("deliberate error"), "{e}");
    assert!(f.call("nope", Value::Null).unwrap_err().to_string().contains("unknown-method"));
    let p = f.call("panic", Value::Null).unwrap_err().to_string();
    assert!(p.contains("panic"), "a panic in the library is an error, not a crash: {p}");
    assert_eq!(f.call("echo", json!(1)).unwrap(), json!(1), "still usable after a panic");
}

#[test]
fn host_calls_and_pcm_go_through_the_bridge() {
    let f = fx("t-host");
    let r = f.call("host", json!({"method": "terms.get", "params": {"x": 1}})).unwrap();
    assert_eq!(r, json!({"got": {"x": 1}}));
    let e = f.call("host", json!({"method": "ui.record", "params": {}})).unwrap_err().to_string();
    assert!(e.contains("permission"), "{e}");
    let ok = f.call("pcm", json!({"hash": "good"})).unwrap();
    assert_eq!(ok["samples"], 160);
    assert_eq!(ok["first"], 0.5);
    assert!(f.call("pcm", json!({"hash": "bad"})).is_err());
    assert!(f.bridge.logs.lock().unwrap().iter().any(|l| l.contains("no such media")));
}

#[test]
fn progress_and_cancel() {
    let f = Arc::new(fx("t-sleep"));
    let r = f.call("sleep", json!({"steps": 3, "ms": 1})).unwrap();
    assert_eq!(r, json!({"done": 3}));
    assert_eq!(f.bridge.progress.lock().unwrap().len(), 3);
    f.bridge.progress.lock().unwrap().clear();

    let job = f.natives.new_job();
    let f2 = f.clone();
    let t = std::thread::spawn(move || f2.call_job(job, "sleep", json!({"steps": 10_000, "ms": 5})));
    while f.bridge.progress.lock().unwrap().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    f.natives.cancel(&f.id, job);
    let e = t.join().unwrap().unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
    assert!(f.bridge.progress.lock().unwrap().iter().all(|(j, ..)| *j == job));
}

#[test]
fn at_most_two_calls_run_at_once_and_the_rest_queue() {
    let f = Arc::new(fx("t-queue"));
    let handles: Vec<_> = (0..6)
        .map(|_| {
            let f = f.clone();
            std::thread::spawn(move || f.call("overlap", Value::Null).unwrap().as_u64().unwrap() as usize)
        })
        .collect();
    let peak = handles.into_iter().map(|h| h.join().unwrap()).max().unwrap();
    assert_eq!(peak, MAX_CONCURRENT, "six callers, never more than {MAX_CONCURRENT} inside the library at once");
}

#[test]
fn crash_marker_exists_during_a_call_and_leftovers_become_crash_records() {
    let f = Arc::new(fx("t-marker"));
    let marker = f.dir.0.join("native-running").join("t-marker");
    let f2 = f.clone();
    let job = f.natives.new_job();
    let t = std::thread::spawn(move || f2.call_job(job, "sleep", json!({"steps": 20, "ms": 10})));
    while f.bridge.progress.lock().unwrap().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "sleep");
    t.join().unwrap().unwrap();
    assert!(!marker.exists(), "removed after the call");
    f.call("fail", Value::Null).unwrap_err();
    assert!(!marker.exists(), "removed after a failed call too");

    // A marker left by a run that died.
    std::fs::create_dir_all(f.dir.0.join("native-running")).unwrap();
    std::fs::write(&marker, "transcribe").unwrap();
    let next = Natives::new(&f.dir.0);
    assert_eq!(next.crashed, vec![("t-marker".to_string(), "transcribe".to_string())]);
    assert!(!marker.exists());
    assert_eq!(Natives::crash_reason(&f.dir.0, "t-marker").as_deref(), Some("transcribe"));
    Natives::clear_crash(&f.dir.0, "t-marker");
    assert_eq!(Natives::crash_reason(&f.dir.0, "t-marker"), None);
}

#[test]
fn stopping_ends_calls_and_a_missing_library_is_an_error() {
    let f = fx("t-stop");
    f.call("echo", json!(1)).unwrap();
    assert!(f.natives.is_loaded("t-stop"));
    f.natives.stop("t-stop");
    let e = f.call("echo", json!(1)).unwrap_err().to_string();
    assert!(e.contains("stopped"), "{e}");

    let g = fx("t-missing");
    let init = NativeInit { id: "t-missing", version: "1", data_dir: &g.dir.0, ext_dir: &g.dir.0, platform: "test", library: Path::new("/nonexistent/lib.so") };
    let e = g.natives.call(&init, g.bridge.clone(), 1, "echo", &Value::Null).unwrap_err().to_string();
    assert!(e.contains("can't load"), "{e}");
}

#[test]
fn init_failure_is_reported() {
    let f = fx("refuse");
    let e = f.call("echo", json!(1)).unwrap_err().to_string();
    assert!(e.contains("alst_native_init returned"), "{e}");
}
