//! Test extension for `alst-ext::native`: echo, sleep with progress and cancel, errors, host calls, a crash.
use alst_native::{Config, Error, Handler, Host, Job, Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct T {
    host: Host,
    data_dir: String,
    ext_dir: String,
}

impl Handler for T {
    fn new(host: Host, cfg: Config) -> Result<Self, String> {
        if cfg.id == "refuse" {
            return Err("refused".into());
        }
        Ok(T { host, data_dir: cfg.data_dir, ext_dir: cfg.ext_dir })
    }
    fn call(&self, job: &Job, method: &str, input: Value) -> Result<Value, Error> {
        match method {
            "echo" => Ok(input),
            "dataDir" => Ok(json!(self.data_dir)),
            "extDir" => Ok(json!(self.ext_dir)),
            "sleep" => {
                let steps = input["steps"].as_u64().unwrap_or(10);
                for i in 0..steps {
                    if job.is_cancelled() {
                        return Err(Error::new("cancelled", "stopped"));
                    }
                    self.host.progress(job, i as f32 / steps as f32, &format!("step {i}"));
                    std::thread::sleep(Duration::from_millis(input["ms"].as_u64().unwrap_or(10)));
                }
                Ok(json!({"done": steps}))
            }
            "overlap" => {
                let n = LIVE.fetch_add(1, Ordering::SeqCst) + 1;
                PEAK.fetch_max(n, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(60));
                LIVE.fetch_sub(1, Ordering::SeqCst);
                Ok(json!(PEAK.load(Ordering::SeqCst)))
            }
            "fail" => Err(Error::new("boom", "deliberate error")),
            "panic" => panic!("deliberate panic"),
            "host" => self.host.call(input["method"].as_str().unwrap_or(""), &input["params"]),
            "pcm" => {
                let s = self.host.pcm(input["hash"].as_str().unwrap_or(""), 0, 1000, 16000)?;
                Ok(json!({"samples": s.len(), "first": s.first()}))
            }
            "abort" => std::process::abort(),
            _ => Err(Error::new("unknown-method", method)),
        }
    }
}

alst_native::export!(T);
