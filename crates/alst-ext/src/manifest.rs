//! Extension manifest (`extension.json`, SPEC §6.2 and §6.9.2): types and validation.

use crate::perm::Permission;
use crate::{Error, Result};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version of the host API this build implements (SPEC §6.9.7).
pub const API_VERSION: &str = "1.0.0";

pub const PLATFORMS: &[&str] = &["windows", "macos", "linux", "android", "ios"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Language,
    Addon,
    Module,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeType {
    Declarative,
    Js,
    Wasm,
    Native,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Runtime {
    #[serde(rename = "type")]
    pub ty: RuntimeType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// Native runtime only (SPEC §18.1): library path per `<os>-<arch>` key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub libraries: Option<std::collections::BTreeMap<String, String>>,
}

/// Library keys a native extension may use (SPEC §18.1).
pub const LIBRARY_KEYS: &[&str] = &[
    "macos-universal", "macos-aarch64", "macos-x86_64", "windows-x86_64", "windows-aarch64", "linux-x86_64", "linux-aarch64", "android-arm64",
];

/// This device's library keys, most specific first (`macos-universal` matches both Mac architectures).
pub fn library_keys() -> Vec<String> {
    let arch = match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "android") => "arm64".to_string(),
        a => a.to_string(),
    };
    let os = crate::host::platform();
    let mut v = vec![format!("{os}-{arch}")];
    if os == "macos" {
        v.push("macos-universal".into());
    }
    v
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecoratorDecl {
    pub id: String,
    #[serde(default = "default_priority")]
    pub priority: i64,
}

fn default_priority() -> i64 {
    50
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelDecl {
    pub id: String,
    pub title: String,
    pub entry: String,
    #[serde(default = "default_placement")]
    pub placement: String,
}

fn default_placement() -> String {
    "sidebar".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandDecl {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

/// A screen: a full-size sandboxed frame (SPEC §11.1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenDecl {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The fixed place of the app this screen fills (SPEC §11.1); without one it is listed in Settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub entry: String,
}

/// A button in the term editor and the word popup; the host calls the extension's `command` (SPEC §11.1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TermActionDecl {
    pub id: String,
    pub title: String,
    pub command: String,
}

/// A button in a cue row's menu in the cue-synced reader (SPEC §18.2); the host calls the extension's `command` with the cue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CueActionDecl {
    pub id: String,
    pub title: String,
    pub command: String,
}

/// A data file of minimal-pair sets a language extension contributes (SPEC §18.7), read through
/// `alst.extensions.contributions("minimalPairs")`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinimalPairsDecl {
    pub id: String,
    pub title: String,
    pub file: String,
}

/// Speech to text for audio parts (SPEC §18.3): the host calls the worker's `transcribe` hook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriberDecl {
    pub id: String,
    pub title: String,
    /// Language ids this transcriber handles, or `"*"` for any.
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookupProviderDecl {
    pub id: String,
    pub title: String,
}

/// Contribution declarations. The host ignores the kinds listed in [`Contributes::unsupported`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributes {
    #[serde(default)]
    pub decorators: Vec<DecoratorDecl>,
    #[serde(default)]
    pub panels: Vec<PanelDecl>,
    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    #[serde(default)]
    pub lookup_providers: Vec<LookupProviderDecl>,
    #[serde(default)]
    pub screens: Vec<ScreenDecl>,
    #[serde(default)]
    pub term_actions: Vec<TermActionDecl>,
    #[serde(default)]
    pub transcribers: Vec<TranscriberDecl>,
    #[serde(default)]
    pub cue_actions: Vec<CueActionDecl>,
    #[serde(default)]
    pub minimal_pairs: Vec<MinimalPairsDecl>,
    #[serde(default)]
    pub importers: Vec<Value>,
    #[serde(default)]
    pub exporters: Vec<Value>,
    #[serde(default)]
    pub activities: Vec<Value>,
    /// JSON Schema object for the extension's settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
}

impl Contributes {
    /// Declared contribution kinds that M3 doesn't implement (SPEC §6.9.1).
    pub fn unsupported(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        for (name, n) in [
            ("importers", self.importers.len()),
            ("exporters", self.exporters.len()),
            ("activities", self.activities.len()),
        ] {
            if n > 0 {
                v.push(name);
            }
        }
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub api_version: String,
    /// `kind: language` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Language ids or `*`; add-ons and modules only.
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub provides: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub optional: Vec<String>,
    pub runtime: Runtime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platforms: Option<Vec<String>>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub contributes: Contributes,
    /// Language extensions: read by `alst-text` from the raw manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declarative: Option<Value>,
}

fn is_ident(s: &str, extra: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(f) if f.is_ascii_lowercase() || f.is_ascii_digit())
        && s.len() <= 64
        && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || extra.contains(ch))
}

/// Relative path inside an extension folder: no absolute paths, no `..`, no backslashes.
pub fn is_safe_path(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.contains('\0')
        && !p.as_bytes().get(1).is_some_and(|c| *c == b':')
        && p.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn is_capability(s: &str, allow_wildcard: bool) -> bool {
    match s.split_once('.') {
        Some((scope, name)) => {
            (is_ident(scope, "-_") || (allow_wildcard && scope == "*")) && !name.is_empty() && is_ident(name, "-_.")
        }
        None => false,
    }
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self> {
        let m: Manifest = serde_json::from_str(json).map_err(|e| Error::Manifest(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    pub fn semver(&self) -> Version {
        Version::parse(&self.version).expect("validated")
    }

    pub fn permissions(&self) -> Vec<Permission> {
        self.permissions.iter().filter_map(|p| Permission::parse(p).ok()).collect()
    }

    /// Languages this extension can serve: its own for a language extension, else `targets`.
    pub fn targets_language(&self, lang: &str) -> bool {
        match self.kind {
            Kind::Language => self.language.as_deref() == Some(lang),
            _ => self.targets.iter().any(|t| t == "*" || t == lang),
        }
    }

    pub fn available_on(&self, platform: &str) -> bool {
        self.platforms.as_ref().is_none_or(|p| p.iter().any(|x| x == platform))
    }

    pub fn is_native(&self) -> bool {
        self.runtime.ty == RuntimeType::Native
    }

    /// The library file (relative path) this device would load, if the manifest has one.
    pub fn library_for_device(&self) -> Option<&str> {
        let libs = self.runtime.libraries.as_ref()?;
        library_keys().iter().find_map(|k| libs.get(k).map(String::as_str))
    }

    pub fn validate(&self) -> Result<()> {
        let bad = |m: String| Err(Error::Manifest(m));
        if !is_ident(&self.id, "-_.") {
            return bad(format!("invalid id '{}' (lowercase letters, digits, '.', '-', '_'; at most 64)", self.id));
        }
        if self.name.trim().is_empty() {
            return bad("name is required".into());
        }
        if Version::parse(&self.version).is_err() {
            return bad(format!("version '{}' is not a semantic version", self.version));
        }
        if self.license.trim().is_empty() {
            return bad("license (an SPDX id) is required".into());
        }
        if VersionReq::parse(&self.api_version).is_err() {
            return bad(format!("apiVersion '{}' is not a valid version range", self.api_version));
        }
        match self.kind {
            Kind::Language => {
                if !self.language.as_deref().is_some_and(|l| is_ident(l, "-_")) {
                    return bad("a language extension needs a \"language\" id".into());
                }
                if !self.targets.is_empty() {
                    return bad("a language extension uses \"language\", not \"targets\"".into());
                }
            }
            _ => {
                if self.targets.is_empty() {
                    return bad("targets is required: language ids, or \"*\" for every language".into());
                }
                for t in &self.targets {
                    if t != "*" && !is_ident(t, "-_") {
                        return bad(format!("invalid target '{t}'"));
                    }
                }
            }
        }
        match (self.runtime.ty, &self.runtime.entry) {
            (RuntimeType::Declarative, _) => {
                if self.kind == Kind::Language && self.declarative.is_none() {
                    return bad("a declarative language extension needs a \"declarative\" section".into());
                }
            }
            (_, None) => return bad("runtime.entry is required for js, wasm and native runtimes".into()),
            (RuntimeType::Native, Some(e)) => {
                if self.platforms.is_none() {
                    return bad("native extensions must list their platforms".into());
                }
                if !is_safe_path(e) {
                    return bad(format!("runtime.entry '{e}' is not a safe relative path"));
                }
                match &self.runtime.libraries {
                    Some(l) if !l.is_empty() => {
                        for (k, path) in l {
                            if !LIBRARY_KEYS.contains(&k.as_str()) {
                                return bad(format!("unknown library key '{k}'"));
                            }
                            if !is_safe_path(path) {
                                return bad(format!("library '{k}' path '{path}' is not a safe relative path"));
                            }
                        }
                    }
                    _ => return bad("native extensions need runtime.libraries".into()),
                }
            }
            (_, Some(e)) => {
                if !is_safe_path(e) {
                    return bad(format!("runtime.entry '{e}' is not a safe relative path"));
                }
            }
        }
        if let Some(ps) = &self.platforms {
            for p in ps {
                if !PLATFORMS.contains(&p.as_str()) {
                    return bad(format!("unknown platform '{p}'"));
                }
            }
        }
        for c in &self.provides {
            if !is_capability(c, false) {
                return bad(format!("invalid capability '{c}' in provides"));
            }
        }
        for c in self.requires.iter().chain(&self.optional) {
            if !is_capability(c, true) {
                return bad(format!("invalid capability '{c}'"));
            }
        }
        for p in &self.permissions {
            Permission::parse(p).map_err(|e| Error::Manifest(e.to_string()))?;
        }
        self.validate_contributes()
    }

    fn validate_contributes(&self) -> Result<()> {
        let bad = |m: String| Err(Error::Manifest(m));
        let c = &self.contributes;
        let mut seen = std::collections::HashSet::new();
        for d in &c.decorators {
            if !is_ident(&d.id, "-_") || !seen.insert(("decorator", d.id.as_str())) {
                return bad(format!("invalid or duplicate decorator id '{}'", d.id));
            }
        }
        for p in &c.panels {
            if !is_ident(&p.id, "-_") || !seen.insert(("panel", p.id.as_str())) {
                return bad(format!("invalid or duplicate panel id '{}'", p.id));
            }
            if !is_safe_path(&p.entry) {
                return bad(format!("panel '{}' entry '{}' is not a safe relative path", p.id, p.entry));
            }
            if p.placement != "sidebar" {
                return bad(format!("panel '{}': placement '{}' is not supported (only \"sidebar\")", p.id, p.placement));
            }
        }
        for l in &c.lookup_providers {
            if !is_ident(&l.id, "-_.") || !seen.insert(("lookupProvider", l.id.as_str())) {
                return bad(format!("invalid or duplicate lookup provider id '{}'", l.id));
            }
        }
        for cmd in &c.commands {
            if !is_ident(&cmd.id, "-_.") || !seen.insert(("command", cmd.id.as_str())) {
                return bad(format!("invalid or duplicate command id '{}'", cmd.id));
            }
            if let Some(ctx) = &cmd.context {
                if !["reader", "term", "global"].contains(&ctx.as_str()) {
                    return bad(format!("command '{}': unknown context '{ctx}'", cmd.id));
                }
            }
        }
        for sc in &c.screens {
            if !is_ident(&sc.id, "-_") || !seen.insert(("screen", sc.id.as_str())) {
                return bad(format!("invalid or duplicate screen id '{}'", sc.id));
            }
            if !is_safe_path(&sc.entry) {
                return bad(format!("screen '{}' entry '{}' is not a safe relative path", sc.id, sc.entry));
            }
            if sc.title.trim().is_empty() || sc.title.len() > 40 {
                return bad(format!("screen '{}' needs a title of 1-40 characters", sc.id));
            }
            if let Some(place) = &sc.place {
                if !["review", "practice"].contains(&place.as_str()) {
                    return bad(format!("screen '{}': unknown place '{place}'", sc.id));
                }
            }
        }
        for a in &c.cue_actions {
            if !is_ident(&a.id, "-_.") || !seen.insert(("cueAction", a.id.as_str())) {
                return bad(format!("invalid or duplicate cue action id '{}'", a.id));
            }
            if a.title.trim().is_empty() || a.title.len() > 40 {
                return bad(format!("cue action '{}' needs a title of 1-40 characters", a.id));
            }
            if !c.commands.iter().any(|cmd| cmd.id == a.command) {
                return bad(format!("cue action '{}' calls command '{}', which is not declared in contributes.commands", a.id, a.command));
            }
        }
        for m in &c.minimal_pairs {
            if !is_ident(&m.id, "-_.") || !seen.insert(("minimalPairs", m.id.as_str())) {
                return bad(format!("invalid or duplicate minimalPairs id '{}'", m.id));
            }
            if !is_safe_path(&m.file) {
                return bad(format!("minimalPairs '{}' file '{}' is not a safe relative path", m.id, m.file));
            }
            if m.title.trim().is_empty() {
                return bad(format!("minimalPairs '{}' needs a title", m.id));
            }
        }
        for t in &c.transcribers {
            if !is_ident(&t.id, "-_.") || !seen.insert(("transcriber", t.id.as_str())) {
                return bad(format!("invalid or duplicate transcriber id '{}'", t.id));
            }
            if t.title.trim().is_empty() || t.title.len() > 60 {
                return bad(format!("transcriber '{}' needs a title of 1-60 characters", t.id));
            }
            if t.languages.is_empty() || t.languages.iter().any(|l| l != "*" && !is_ident(l, "-_")) {
                return bad(format!("transcriber '{}' needs languages: language ids or \"*\"", t.id));
            }
            if !self.permissions.iter().any(|p| p == "media:read") {
                return bad(format!("transcriber '{}' needs the media:read permission", t.id));
            }
        }
        for a in &c.term_actions {
            if !is_ident(&a.id, "-_.") || !seen.insert(("termAction", a.id.as_str())) {
                return bad(format!("invalid or duplicate term action id '{}'", a.id));
            }
            if !c.commands.iter().any(|cmd| cmd.id == a.command) {
                return bad(format!("term action '{}' calls command '{}', which is not declared in contributes.commands", a.id, a.command));
            }
        }
        if let Some(s) = &c.settings {
            validate_settings_schema(s)?;
        }
        let runs_code = matches!(self.runtime.ty, RuntimeType::Js | RuntimeType::Wasm | RuntimeType::Native);
        if !runs_code && (!c.decorators.is_empty() || !c.panels.is_empty() || !c.commands.is_empty() || !c.lookup_providers.is_empty() || !c.screens.is_empty() || !c.term_actions.is_empty() || !c.transcribers.is_empty() || !c.cue_actions.is_empty()) {
            return bad("decorators, panels, screens, commands, term and cue actions, transcribers and lookup providers need a js, wasm or native runtime".into());
        }
        Ok(())
    }
}

/// The settings schema subset the Extensions screen can render (SPEC §6.9.7).
fn validate_settings_schema(s: &Value) -> Result<()> {
    let bad = |m: String| Err(Error::Manifest(m));
    let Some(obj) = s.as_object() else { return bad("contributes.settings must be an object".into()) };
    if obj.get("type").and_then(Value::as_str).is_some_and(|t| t != "object") {
        return bad("contributes.settings must have type \"object\"".into());
    }
    let props = obj.get("properties").and_then(Value::as_object);
    for (name, p) in props.into_iter().flatten() {
        match p.get("type").and_then(Value::as_str) {
            Some("boolean" | "number" | "string") => {}
            other => return bad(format!("setting '{name}': type {other:?} is not supported (boolean, number, string)")),
        }
        if p.get("enum").is_some() && p.get("type").and_then(Value::as_str) != Some("string") {
            return bad(format!("setting '{name}': enum is only supported on strings"));
        }
    }
    Ok(())
}

/// Defaults from the settings schema overlaid with stored values (unknown stored keys are dropped).
pub fn settings_with_defaults(manifest: &Manifest, stored: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let props = manifest
        .contributes
        .settings
        .as_ref()
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object);
    for (name, p) in props.into_iter().flatten() {
        if let Some(v) = stored.get(name).filter(|v| value_fits(p, v)) {
            out.insert(name.clone(), v.clone());
        } else if let Some(d) = p.get("default") {
            out.insert(name.clone(), d.clone());
        }
    }
    Value::Object(out)
}

fn value_fits(schema: &Value, v: &Value) -> bool {
    let ok = match schema.get("type").and_then(Value::as_str) {
        Some("boolean") => v.is_boolean(),
        Some("number") => v.is_number(),
        Some("string") => v.is_string(),
        _ => false,
    };
    if !ok {
        return false;
    }
    match schema.get("enum").and_then(Value::as_array) {
        Some(allowed) => allowed.contains(v),
        None => true,
    }
}

/// Check a settings object against the manifest's schema; rejects unknown keys and wrong types.
pub fn validate_settings(manifest: &Manifest, settings: &Value) -> Result<()> {
    let Some(obj) = settings.as_object() else { return Err(Error::Invalid("settings must be an object".into())) };
    let props = manifest
        .contributes
        .settings
        .as_ref()
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object);
    for (k, v) in obj {
        match props.and_then(|p| p.get(k)) {
            None => return Err(Error::Invalid(format!("unknown setting '{k}'"))),
            Some(schema) if !value_fits(schema, v) => {
                return Err(Error::Invalid(format!("setting '{k}' has an invalid value")));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn base() -> Value {
        serde_json::json!({
            "id": "addon.test", "name": "Test", "version": "1.0.0", "kind": "addon", "license": "MIT",
            "apiVersion": "^1.0", "targets": ["*"],
            "runtime": { "type": "js", "entry": "main.js" }
        })
    }

    fn with(f: impl FnOnce(&mut Value)) -> Result<Manifest> {
        let mut v = base();
        f(&mut v);
        Manifest::parse(&v.to_string())
    }

    #[test]
    fn minimal_manifest_parses() {
        let m = with(|_| {}).unwrap();
        assert_eq!(m.id, "addon.test");
        assert!(m.available_on("android"));
        assert!(m.targets_language("fr"));
    }

    #[test]
    fn license_is_required() {
        assert!(with(|v| _ = v.as_object_mut().unwrap().remove("license")).is_err());
        assert!(with(|v| v["license"] = "  ".into()).is_err());
    }

    #[test]
    fn rejects_bad_fields() {
        assert!(with(|v| v["id"] = "Bad Id".into()).is_err());
        assert!(with(|v| v["version"] = "one".into()).is_err());
        assert!(with(|v| v["apiVersion"] = "wat".into()).is_err());
        assert!(with(|v| v["targets"] = serde_json::json!([])).is_err());
        assert!(with(|v| v["runtime"]["entry"] = "../x.js".into()).is_err());
        assert!(with(|v| v["runtime"]["entry"] = "/abs.js".into()).is_err());
        assert!(with(|v| v["runtime"] = serde_json::json!({ "type": "js" })).is_err());
        assert!(with(|v| v["platforms"] = serde_json::json!(["beos"])).is_err());
        assert!(with(|v| v["permissions"] = serde_json::json!(["root"])).is_err());
        assert!(with(|v| v["provides"] = serde_json::json!(["nodot"])).is_err());
        assert!(with(|v| v["provides"] = serde_json::json!(["*.x"])).is_err(), "wildcard only in requires");
        assert!(with(|v| v["requires"] = serde_json::json!(["*.x"])).is_ok());
        assert!(with(|v| v["unknownField"] = 1.into()).is_ok(), "forward compatible");
    }

    #[test]
    fn language_kind_rules() {
        let lang = |f: fn(&mut Value)| {
            let mut v = serde_json::json!({
                "id": "lang.xx", "name": "X", "version": "1.0.0", "kind": "language", "license": "MIT",
                "language": "xx", "apiVersion": "^1.0", "runtime": { "type": "declarative" },
                "declarative": { "tokenizer": { "engine": "regex" } }
            });
            f(&mut v);
            Manifest::parse(&v.to_string())
        };
        assert!(lang(|_| {}).is_ok());
        assert!(lang(|v| _ = v.as_object_mut().unwrap().remove("language")).is_err());
        assert!(lang(|v| _ = v.as_object_mut().unwrap().remove("declarative")).is_err());
        assert!(lang(|v| v["targets"] = serde_json::json!(["xx"])).is_err());
    }

    #[test]
    fn contributes_validation() {
        let m = with(|v| {
            v["contributes"] = serde_json::json!({
                "decorators": [{ "id": "d" }],
                "panels": [{ "id": "p", "title": "P", "entry": "panel.html" }],
                "commands": [{ "id": "c", "title": "C", "context": "reader" }],
                "lookupProviders": [{ "id": "l", "title": "L" }],
                "importers": [{ "id": "x" }]
            })
        })
        .unwrap();
        assert_eq!(m.contributes.decorators[0].priority, 50);
        assert_eq!(m.contributes.unsupported(), vec!["importers"]);
        assert_eq!(m.contributes.lookup_providers[0].title, "L");
        assert!(with(|v| v["contributes"] = serde_json::json!({ "lookupProviders": [{ "id": "l", "title": "A" }, { "id": "l", "title": "B" }] })).is_err());
        assert!(with(|v| v["contributes"] = serde_json::json!({ "panels": [{ "id": "p", "title": "P", "entry": "../p.html" }] })).is_err());
        assert!(with(|v| v["contributes"] = serde_json::json!({ "commands": [{ "id": "c", "title": "C", "context": "nowhere" }] })).is_err());
        assert!(with(|v| v["contributes"] = serde_json::json!({ "decorators": [{ "id": "d" }, { "id": "d" }] })).is_err());
        assert!(with(|v| {
            v["runtime"] = serde_json::json!({ "type": "declarative" });
            v["contributes"] = serde_json::json!({ "commands": [{ "id": "c", "title": "C" }] });
        })
        .is_err());
    }

    #[test]
    fn settings_schema_and_defaults() {
        let m = with(|v| {
            v["contributes"] = serde_json::json!({ "settings": { "type": "object", "properties": {
                "flag": { "type": "boolean", "default": true },
                "mode": { "type": "string", "enum": ["a", "b"], "default": "a" },
                "n": { "type": "number" }
            }}})
        })
        .unwrap();
        let s = settings_with_defaults(&m, &serde_json::json!({ "mode": "b", "gone": 1, "n": "text" }));
        assert_eq!(s, serde_json::json!({ "flag": true, "mode": "b" }));
        assert!(validate_settings(&m, &serde_json::json!({ "mode": "b", "n": 3 })).is_ok());
        assert!(validate_settings(&m, &serde_json::json!({ "mode": "c" })).is_err());
        assert!(validate_settings(&m, &serde_json::json!({ "other": 1 })).is_err());
        assert!(with(|v| v["contributes"] = serde_json::json!({ "settings": { "properties": { "x": { "type": "array" } } } })).is_err());
    }

    #[test]
    fn safe_paths() {
        for ok in ["main.js", "a/b/c.wasm"] {
            assert!(is_safe_path(ok), "{ok}");
        }
        for bad in ["", "/x", "../x", "a/../b", "a//b", "a\\b", "C:/x", "./a"] {
            assert!(!is_safe_path(bad), "{bad}");
        }
    }

    #[test]
    fn screens_and_term_actions_are_validated() {
        let ok = |c: Value| with(|v| v["contributes"] = c);
        let good = serde_json::json!({
            "commands": [{ "id": "mine", "title": "Mine sentence", "context": "term" }],
            "screens": [{ "id": "review", "title": "Review", "icon": "cards", "entry": "screen.html" }],
            "termActions": [{ "id": "add", "title": "Add to review", "command": "mine" }]
        });
        let m = ok(good.clone()).unwrap();
        assert_eq!(m.contributes.screens[0].title, "Review");
        assert_eq!(m.contributes.term_actions[0].command, "mine");
        let mut v = good.clone();
        v["termActions"][0]["command"] = "unknown".into();
        assert!(ok(v).is_err(), "a term action must name a declared command");
        let mut v = good.clone();
        v["screens"][0]["entry"] = "../screen.html".into();
        assert!(ok(v).is_err());
        let mut v = good.clone();
        v["screens"] = serde_json::json!([{ "id": "a", "title": "A", "entry": "a.html" }, { "id": "a", "title": "B", "entry": "b.html" }]);
        assert!(ok(v).is_err(), "duplicate screen id");
        let mut v = good.clone();
        v["screens"][0]["title"] = "".into();
        assert!(ok(v).is_err());
        // A screen can ask for one of the app's fixed places, and only those.
        let mut v = good.clone();
        v["screens"][0]["place"] = "review".into();
        assert_eq!(ok(v.clone()).unwrap().contributes.screens[0].place.as_deref(), Some("review"));
        v["screens"][0]["place"] = "home".into();
        assert!(ok(v).is_err());
        // Declarative extensions can't contribute screens (they have no code to serve them).
        assert!(with(|v| { v["runtime"] = serde_json::json!({ "type": "declarative" }); v["contributes"] = serde_json::json!({ "screens": [{ "id": "s", "title": "S", "entry": "s.html" }] }); }).is_err());
    }

    fn native(libs: Value) -> Result<Manifest> {
        with(|v| {
            v["platforms"] = serde_json::json!(["macos", "android"]);
            v["runtime"] = serde_json::json!({ "type": "native", "entry": "main.js", "libraries": libs });
        })
    }

    #[test]
    fn native_runtime_needs_platforms_entry_and_safe_libraries() {
        let ok = native(serde_json::json!({ "macos-universal": "lib/macos/libx.dylib", "android-arm64": "lib/a/libx.so" })).unwrap();
        assert!(ok.is_native());
        assert_eq!(ok.runtime.libraries.as_ref().unwrap().len(), 2);
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "macos-universal": "../libx.dylib" }),
            serde_json::json!({ "macos-universal": "/abs/libx.dylib" }),
            serde_json::json!({ "beos-ppc": "lib/x" }),
        ] {
            assert!(native(bad.clone()).is_err(), "{bad}");
        }
        assert!(with(|v| v["runtime"] = serde_json::json!({ "type": "native", "entry": "main.js" })).is_err(), "libraries are required");
        assert!(with(|v| { v["platforms"] = serde_json::Value::Null; v["runtime"] = serde_json::json!({ "type": "native", "entry": "m.js", "libraries": { "macos-universal": "l" } }); }).is_err(), "platforms are required");
        // Native extensions are JS extensions too: they can contribute extension points.
        let m = with(|v| {
            v["platforms"] = serde_json::json!(["macos"]);
            v["runtime"] = serde_json::json!({ "type": "native", "entry": "main.js", "libraries": { "macos-universal": "l.dylib" } });
            v["contributes"] = serde_json::json!({ "commands": [{ "id": "go", "title": "Go" }] });
        });
        assert!(m.is_ok());
    }

    #[test]
    fn library_keys_pick_this_device_with_macos_universal_for_both_arches() {
        let keys = library_keys();
        assert!(!keys.is_empty());
        if cfg!(target_os = "macos") {
            assert_eq!(keys.last().map(String::as_str), Some("macos-universal"));
            let m = native(serde_json::json!({ "macos-universal": "lib/u.dylib" })).unwrap();
            assert_eq!(m.library_for_device(), Some("lib/u.dylib"));
            let m = native(serde_json::json!({ "macos-universal": "lib/u.dylib", format!("macos-{}", std::env::consts::ARCH): "lib/own.dylib" })).unwrap();
            assert_eq!(m.library_for_device(), Some("lib/own.dylib"), "an exact key wins over universal");
        }
        let none = native(serde_json::json!({ "windows-aarch64": "lib/w.dll" })).unwrap();
        if !cfg!(all(windows, target_arch = "aarch64")) {
            assert_eq!(none.library_for_device(), None);
        }
    }

    #[test]
    fn transcribers_are_validated() {
        let with_t = |t: Value, perms: Value| with(|v| {
            v["permissions"] = perms;
            v["contributes"] = serde_json::json!({ "transcribers": [t] });
        });
        let good = serde_json::json!({ "id": "whisper", "title": "Whisper", "languages": ["es", "ja"] });
        let m = with_t(good.clone(), serde_json::json!(["media:read"])).unwrap();
        assert_eq!(m.contributes.transcribers[0].languages, vec!["es", "ja"]);
        assert!(with_t(serde_json::json!({ "id": "w", "title": "W", "languages": ["*"] }), serde_json::json!(["media:read"])).is_ok());
        assert!(with_t(good.clone(), serde_json::json!([])).is_err(), "needs media:read");
        let mut bad = good.clone();
        bad["languages"] = serde_json::json!([]);
        assert!(with_t(bad, serde_json::json!(["media:read"])).is_err());
        let mut bad = good.clone();
        bad["title"] = "".into();
        assert!(with_t(bad, serde_json::json!(["media:read"])).is_err());
        assert!(with(|v| { v["runtime"] = serde_json::json!({ "type": "declarative" }); v["permissions"] = serde_json::json!(["media:read"]); v["contributes"] = serde_json::json!({ "transcribers": [good.clone()] }); }).is_err());
    }

    #[test]
    fn cue_actions_and_minimal_pairs_are_validated() {
        let c = |v: Value| with(|m| m["contributes"] = v);
        let good = serde_json::json!({
            "commands": [{ "id": "shadow", "title": "Shadow" }],
            "cueActions": [{ "id": "shadow", "title": "Shadow", "command": "shadow" }]
        });
        assert_eq!(c(good.clone()).unwrap().contributes.cue_actions[0].command, "shadow");
        let mut bad = good.clone();
        bad["cueActions"][0]["command"] = "nope".into();
        assert!(c(bad).is_err(), "must name a declared command");
        let mut bad = good.clone();
        bad["cueActions"][0]["title"] = "".into();
        assert!(c(bad).is_err());
        // A language extension is data only and may still contribute minimal pairs.
        let lang = |pairs: Value| Manifest::parse(&serde_json::json!({
            "id": "lang.es", "name": "es", "version": "1.0.0", "kind": "language", "license": "MIT", "language": "es", "apiVersion": "^1.0",
            "runtime": { "type": "declarative" }, "declarative": {}, "contributes": { "minimalPairs": pairs }
        }).to_string());
        assert_eq!(lang(serde_json::json!([{ "id": "rr", "title": "r / rr", "file": "pairs/es.json" }])).unwrap().contributes.minimal_pairs.len(), 1);
        for bad in [
            serde_json::json!([{ "id": "rr", "title": "x", "file": "../es.json" }]),
            serde_json::json!([{ "id": "rr", "title": "x", "file": "/abs.json" }]),
            serde_json::json!([{ "id": "rr", "title": "", "file": "a.json" }]),
            serde_json::json!([{ "id": "rr", "title": "x", "file": "a.json" }, { "id": "rr", "title": "y", "file": "b.json" }]),
        ] {
            assert!(lang(bad.clone()).is_err(), "{bad}");
        }
        // Cue actions need code.
        assert!(with(|m| { m["runtime"] = serde_json::json!({ "type": "declarative" }); m["contributes"] = serde_json::json!({ "commands": [], "cueActions": [{ "id": "a", "title": "A", "command": "x" }] }); }).is_err());
    }

    #[test]
    fn the_whisper_package_manifest_is_valid() {
        let m = Manifest::parse(include_str!("../../../extensions/native-whisper/package/extension.json")).unwrap();
        assert!(m.is_native() && m.id == "native.whisper");
        assert_eq!(m.contributes.transcribers[0].languages, vec!["*"]);
        for key in ["macos-universal", "windows-x86_64", "linux-x86_64", "android-arm64"] {
            assert!(m.runtime.libraries.as_ref().unwrap().contains_key(key), "{key}");
        }
        for p in ["media:read", "net:huggingface.co"] {
            assert!(m.permissions.iter().any(|x| x == p), "{p}");
        }
        assert!(m.available_on("macos") && m.available_on("android") && !m.available_on("ios"));
        assert_eq!(m.contributes.screens[0].entry, "screen.html");
    }
}
