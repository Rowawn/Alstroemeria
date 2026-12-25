//! `alst.files.*` (SPEC §18.2): a native extension's private, unsynced data folder `<app-data>/extdata/<id>/`.
//! Downloads stream to disk with progress, resume from a `.part` file and refuse a sha256 mismatch.

use crate::manifest::Manifest;
use crate::perm::{check_net, https_host};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, Deserialize)]
pub struct DownloadReq {
    pub url: String,
    pub name: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileInfo {
    pub name: String,
    pub bytes: u64,
}

/// A file name inside the data folder: one path segment, no dots at the start, no separators.
pub fn safe_name(name: &str) -> Result<&str> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.ends_with(".part")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok { Ok(name) } else { Err(Error::Invalid(format!("invalid file name '{name}' (letters, digits, '.', '-', '_')"))) }
}

pub fn list(dir: &Path) -> Result<Vec<FileInfo>> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let md = e.metadata()?;
            if md.is_file() && !name.ends_with(".part") {
                out.push(FileInfo { name, bytes: md.len() });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn usage(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()).unwrap_or(0)
}

pub fn delete(dir: &Path, name: &str) -> Result<bool> {
    let name = safe_name(name)?;
    let _ = std::fs::remove_file(dir.join(format!("{name}.part")));
    match std::fs::remove_file(dir.join(name)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub struct Response {
    pub status: u16,
    pub location: Option<String>,
    /// `Content-Length` of this response's body.
    pub length: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

/// The network, so tests can stand in for it.
pub trait Transport {
    fn get(&self, url: &str, range_from: u64) -> Result<Response>;
}

pub struct Ureq;

impl Transport for Ureq {
    fn get(&self, url: &str, range_from: u64) -> Result<Response> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(std::time::Duration::from_secs(20)))
            .timeout_recv_body(Some(std::time::Duration::from_secs(60)))
            .build()
            .into();
        let mut b = ureq::http::Request::builder().method("GET").uri(url);
        if range_from > 0 {
            b = b.header("Range", format!("bytes={range_from}-"));
        }
        let resp = agent.run(b.body(()).map_err(|e| Error::Net(e.to_string()))?).map_err(|e| Error::Net(e.to_string()))?;
        let status = resp.status().as_u16();
        let h = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
        let location = h("location");
        let length = h("content-length").and_then(|v| v.parse().ok());
        let body = resp.into_body().into_reader();
        Ok(Response { status, location, length, body: Box::new(body) })
    }
}

fn resolve_location(current: &str, location: &str) -> Result<String> {
    if location.starts_with("https://") {
        return Ok(location.to_string());
    }
    if location.starts_with('/') && !location.starts_with("//") {
        let rest = &current["https://".len()..];
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        return Ok(format!("https://{}{location}", &rest[..end]));
    }
    Err(Error::Permission(format!("redirect to a disallowed location: {location}")))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Download `req.url` to `<dir>/<name>`. `progress(done, total)` is called as bytes arrive; setting `cancel`
/// stops the download and keeps the `.part` file for a later resume. The first URL needs a `net:` permission;
/// redirects to other HTTPS hosts are followed only when `sha256` pins the content.
pub fn download(
    manifest: &Manifest,
    dir: &Path,
    req: &DownloadReq,
    net: &dyn Transport,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<FileInfo> {
    download_with(&|url| check_net(manifest, url).map(|_| ()), dir, req, net, cancel, progress)
}

/// [`download`] with the host check as a function: `allowed(url)` says whether the first URL (and, without a pinned
/// `sha256`, every redirect) may be fetched. The app uses it for its own pinned downloads (SPEC §18.6).
pub fn download_with(
    allowed: &dyn Fn(&str) -> Result<()>,
    dir: &Path,
    req: &DownloadReq,
    net: &dyn Transport,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<FileInfo> {
    let name = safe_name(&req.name)?;
    let want = req.sha256.as_ref().map(|s| s.to_ascii_lowercase());
    if let Some(s) = &want {
        if s.len() != 64 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::Invalid("sha256 must be 64 hex digits".into()));
        }
    }
    allowed(&req.url)?;
    std::fs::create_dir_all(dir)?;
    let dest = dir.join(name);
    let part = dir.join(format!("{name}.part"));
    // Already complete and matching: nothing to do.
    if dest.is_file() && want.as_ref().is_some_and(|w| sha256_file(&dest).is_ok_and(|h| &h == w)) {
        let bytes = dest.metadata()?.len();
        progress(bytes, Some(bytes));
        return Ok(FileInfo { name: name.into(), bytes });
    }
    let mut url = req.url.clone();
    for _ in 0..=MAX_REDIRECTS {
        let have = part.metadata().map(|m| m.len()).unwrap_or(0);
        let resp = net.get(&url, have)?;
        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp.location.ok_or_else(|| Error::Net("redirect without a Location header".into()))?;
            url = resolve_location(&url, &loc)?;
            https_host(&url)?;
            if want.is_none() && allowed(&url).is_err() {
                return Err(Error::Permission(format!("redirect to {url}: other hosts are followed only when sha256 is given")));
            }
            continue;
        }
        let (mut file, mut done) = match resp.status {
            206 => (std::fs::OpenOptions::new().append(true).open(&part)?, have),
            200 => (std::fs::File::create(&part)?, 0),
            // The partial file is already complete (or stale): start over.
            416 => {
                let _ = std::fs::remove_file(&part);
                continue;
            }
            s => return Err(Error::Net(format!("download failed: HTTP {s}"))),
        };
        let total = resp.length.map(|l| l + done);
        if let (Some(t), Some(max)) = (total, req.size) {
            if t > max {
                return Err(Error::Invalid(format!("download is {t} bytes, more than the declared {max}")));
            }
        }
        let mut body = resp.body;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                file.flush()?;
                return Err(Error::Invalid("cancelled".into()));
            }
            let n = body.read(&mut buf).map_err(|e| Error::Net(e.to_string()))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            done += n as u64;
            if req.size.is_some_and(|s| done > s) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(Error::Invalid(format!("download exceeds the declared size of {} bytes", req.size.unwrap())));
            }
            progress(done, total);
        }
        file.flush()?;
        drop(file);
        if let Some(size) = req.size {
            if done != size {
                // A cut connection: keep the part for a resume.
                return Err(Error::Net(format!("download ended at {done} of {size} bytes; try again to resume")));
            }
        }
        if let Some(w) = &want {
            let got = sha256_file(&part)?;
            if &got != w {
                let _ = std::fs::remove_file(&part);
                return Err(Error::Invalid(format!("sha256 mismatch for {name}: expected {w}, got {got}")));
            }
        }
        std::fs::rename(&part, &dest)?;
        return Ok(FileInfo { name: name.into(), bytes: done });
    }
    Err(Error::Net("too many redirects".into()))
}

pub fn data_dir(app_data: &Path, ext_id: &str) -> PathBuf {
    app_data.join("extdata").join(ext_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Cursor;

    struct Fake {
        /// url → (status, location, body)
        routes: Vec<(String, u16, Option<String>, Vec<u8>)>,
        asked: RefCell<Vec<(String, u64)>>,
    }

    impl Transport for Fake {
        fn get(&self, url: &str, from: u64) -> Result<Response> {
            self.asked.borrow_mut().push((url.into(), from));
            let (_, status, loc, body) = self.routes.iter().find(|r| r.0 == url).ok_or_else(|| Error::Net("no route".into()))?;
            if *status == 200 && from > 0 {
                let rest = body[from as usize..].to_vec();
                return Ok(Response { status: 206, location: None, length: Some(rest.len() as u64), body: Box::new(Cursor::new(rest)) });
            }
            Ok(Response { status: *status, location: loc.clone(), length: Some(body.len() as u64), body: Box::new(Cursor::new(body.clone())) })
        }
    }

    fn manifest() -> Manifest {
        Manifest::parse(
            &serde_json::json!({
                "id": "n.t", "name": "N", "version": "1.0.0", "kind": "addon", "license": "MIT", "apiVersion": "^1.0",
                "targets": ["*"], "platforms": ["macos"],
                "runtime": { "type": "native", "entry": "m.js", "libraries": { "macos-universal": "l.dylib" } },
                "permissions": ["net:models.example.org"]
            })
            .to_string(),
        )
        .unwrap()
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("alst-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    fn req(name: &str, body: &[u8], pin: bool) -> DownloadReq {
        DownloadReq { url: "https://models.example.org/m.bin".into(), name: name.into(), sha256: pin.then(|| sha(body)), size: Some(body.len() as u64) }
    }

    #[test]
    fn names_are_one_plain_segment() {
        for ok in ["ggml-small.bin", "a_b-1.2"] {
            assert!(safe_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", ".hidden", "../x", "a/b", "a\\b", "x.part", "a b", "é"] {
            assert!(safe_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn downloads_verifies_lists_and_deletes() {
        let dir = tmp("ok");
        let body = b"hello model".to_vec();
        let fake = Fake { routes: vec![("https://models.example.org/m.bin".into(), 200, None, body.clone())], asked: Default::default() };
        let mut seen = Vec::new();
        let info = download(&manifest(), &dir, &req("m.bin", &body, true), &fake, &AtomicBool::new(false), &mut |d, t| seen.push((d, t))).unwrap();
        assert_eq!(info, FileInfo { name: "m.bin".into(), bytes: body.len() as u64 });
        assert_eq!(seen.last(), Some(&(body.len() as u64, Some(body.len() as u64))));
        assert_eq!(list(&dir).unwrap(), vec![info]);
        assert_eq!(usage(&dir), body.len() as u64);
        // A second request for a file that already matches makes no network call.
        let before = fake.asked.borrow().len();
        download(&manifest(), &dir, &req("m.bin", &body, true), &fake, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(fake.asked.borrow().len(), before);
        assert!(delete(&dir, "m.bin").unwrap());
        assert!(!delete(&dir, "m.bin").unwrap());
        assert!(list(&dir).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sha256_mismatch_is_refused_and_leaves_nothing() {
        let dir = tmp("sha");
        let body = b"tampered".to_vec();
        let fake = Fake { routes: vec![("https://models.example.org/m.bin".into(), 200, None, body.clone())], asked: Default::default() };
        let mut r = req("m.bin", b"original", true);
        r.size = Some(body.len() as u64);
        let e = download(&manifest(), &dir, &r, &fake, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err().to_string();
        assert!(e.contains("sha256 mismatch"), "{e}");
        assert!(list(&dir).unwrap().is_empty());
        assert!(!dir.join("m.bin.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resumes_from_a_part_file() {
        let dir = tmp("resume");
        std::fs::create_dir_all(&dir).unwrap();
        let body: Vec<u8> = (0..200u8).collect();
        std::fs::write(dir.join("m.bin.part"), &body[..50]).unwrap();
        let fake = Fake { routes: vec![("https://models.example.org/m.bin".into(), 200, None, body.clone())], asked: Default::default() };
        let info = download(&manifest(), &dir, &req("m.bin", &body, true), &fake, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(info.bytes, 200);
        assert_eq!(fake.asked.borrow()[0].1, 50, "asked for the rest only");
        assert_eq!(std::fs::read(dir.join("m.bin")).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancel_keeps_the_part_for_a_resume() {
        let dir = tmp("cancel");
        let body = vec![7u8; 1000];
        let fake = Fake { routes: vec![("https://models.example.org/m.bin".into(), 200, None, body.clone())], asked: Default::default() };
        let stop = AtomicBool::new(true);
        let e = download(&manifest(), &dir, &req("m.bin", &body, true), &fake, &stop, &mut |_, _| {}).unwrap_err().to_string();
        assert!(e.contains("cancelled"));
        assert!(dir.join("m.bin.part").exists() && !dir.join("m.bin").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redirects_to_other_hosts_need_a_pinned_hash() {
        let dir = tmp("redir");
        let body = b"cdn bytes".to_vec();
        let routes = vec![
            ("https://models.example.org/m.bin".into(), 302, Some("https://cdn.other.net/blob".to_string()), vec![]),
            ("https://cdn.other.net/blob".into(), 200, None, body.clone()),
        ];
        let fake = Fake { routes: routes.clone(), asked: Default::default() };
        let e = download(&manifest(), &dir, &req("m.bin", &body, false), &fake, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err().to_string();
        assert!(e.contains("only when sha256 is given"), "{e}");
        let fake = Fake { routes, asked: Default::default() };
        download(&manifest(), &dir, &req("m.bin", &body, true), &fake, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(dir.join("m.bin")).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_limits_and_urls_are_enforced() {
        let dir = tmp("size");
        let body = vec![1u8; 100];
        let fake = Fake { routes: vec![("https://models.example.org/m.bin".into(), 200, None, body.clone())], asked: Default::default() };
        let mut r = req("m.bin", &body, true);
        r.size = Some(50);
        assert!(download(&manifest(), &dir, &r, &fake, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err().to_string().contains("more than the declared"));
        let mut r = req("m.bin", &body, true);
        r.url = "https://evil.example.org/m.bin".into();
        assert!(matches!(download(&manifest(), &dir, &r, &fake, &AtomicBool::new(false), &mut |_, _| {}), Err(Error::Permission(_))));
        let mut r = req("../m.bin", &body, true);
        r.name = "../m.bin".into();
        assert!(matches!(download(&manifest(), &dir, &r, &fake, &AtomicBool::new(false), &mut |_, _| {}), Err(Error::Invalid(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
