//! Native extensions the app knows how to download (SPEC §18.6): pinned like language data (SPEC §17.3), so a
//! file with the wrong hash is never installed. `sha256` and `size` are filled in when the release is published;
//! until then the entry is listed as "not published yet" and installing from a file still works.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Pin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl Pin {
    pub fn published(&self) -> bool {
        self.sha256.len() == 64 && self.size > 0
    }
}

pub fn all() -> Vec<Pin> {
    serde_json::from_str(include_str!("../native-pins.json")).expect("native-pins.json is valid")
}

pub fn find(id: &str) -> Option<Pin> {
    all().into_iter().find(|p| p.id == id)
}

/// Pinned downloads may only start from this project's GitHub releases.
pub fn check_url(url: &str) -> Result<()> {
    let ok = url.starts_with("https://github.com/Rowawn/Alstroemeria/releases/download/") && !url.contains("..") && !url.contains('@');
    if ok { Ok(()) } else { Err(Error::Permission(format!("not an Alstroemeria release URL: {url}"))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_table_parses_and_urls_are_release_urls() {
        let pins = all();
        assert!(pins.iter().any(|p| p.id == "native.whisper"));
        for p in &pins {
            check_url(&p.url).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            assert!(p.sha256.is_empty() || p.sha256.len() == 64, "{}", p.id);
        }
        assert!(find("nope").is_none());
    }

    #[test]
    fn only_project_release_urls_pass() {
        for bad in ["https://evil.org/Rowawn/Alstroemeria/releases/download/x", "http://github.com/Rowawn/Alstroemeria/releases/download/x", "https://github.com/other/repo/releases/download/x", "https://github.com/Rowawn/Alstroemeria/releases/download/../x", "https://github.com@evil.org/Rowawn/Alstroemeria/releases/download/x"] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }
}
