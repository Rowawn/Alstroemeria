//! The host side of the extension API (SPEC §6.9.4, §6.9.7): every call from an extension is
//! routed through [`call`], which looks up the extension's manifest and checks its permissions.
//! The UI host tags each call with the worker's extension id; extensions can't set it themselves.

use crate::manifest::{Contributes, Kind, Manifest, RuntimeType, settings_with_defaults};
use crate::net::{FetchRequest, fetch};
use crate::perm::{Need, Permission, allows};
use crate::registry::{Registry, Source};
use crate::resolve::{Candidate, Input, Resolved, UserState, resolve};
use crate::{Error, Result, STORAGE_MAX_KEYS, STORAGE_MAX_VALUE_BYTES};
use alst_core::{Store, TermPatch};
use alst_text::LanguageDef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Name of this platform in manifests' `platforms`.
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        "android" => "android",
        "ios" => "ios",
        _ => "linux",
    }
}

fn core_err(e: alst_core::Error) -> Error {
    Error::Invalid(e.to_string())
}

// ---- views for the UI ------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct PermInfo {
    pub id: String,
    pub text: String,
    pub warning: bool,
}

pub fn perm_infos(m: &Manifest) -> Vec<PermInfo> {
    m.permissions
        .iter()
        .map(|p| PermInfo { id: p.clone(), text: Permission::describe(p), warning: Permission::is_warning(p) })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    pub description: Option<String>,
    pub author: Option<String>,
    pub license: String,
    pub source: Source,
    pub runtime: RuntimeType,
    pub entry: Option<String>,
    pub targets: Vec<String>,
    pub language: Option<String>,
    pub provides: Vec<String>,
    pub requires: Vec<String>,
    pub optional: Vec<String>,
    pub permissions: Vec<PermInfo>,
    pub platforms: Option<Vec<String>>,
    pub contributes: Contributes,
    /// Native runtime (SPEC §18.1): runs unsandboxed code from a library.
    pub native: bool,
    /// Why a native extension may not run here yet (not confirmed on this device, or crashed the app).
    pub blocked: Option<String>,
    /// Declared contribution kinds this version of the host ignores.
    pub unsupported: Vec<&'static str>,
    pub enabled: bool,
    pub languages: Vec<String>,
    /// Stored settings merged over the schema defaults.
    pub settings: Value,
}

pub fn ext_info(m: &Manifest, source: Source, state: Option<&UserState>) -> ExtInfo {
    let default = UserState::default();
    let st = state.unwrap_or(&default);
    ExtInfo {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        kind: m.kind,
        description: m.description.clone(),
        author: m.author.clone(),
        license: m.license.clone(),
        source,
        runtime: m.runtime.ty,
        entry: m.runtime.entry.clone(),
        targets: m.targets.clone(),
        language: m.language.clone(),
        provides: m.provides.clone(),
        requires: m.requires.clone(),
        optional: m.optional.clone(),
        permissions: perm_infos(m),
        platforms: m.platforms.clone(),
        contributes: m.contributes.clone(),
        native: m.is_native(),
        blocked: None,
        unsupported: m.contributes.unsupported(),
        enabled: st.enabled,
        languages: st.languages.clone(),
        settings: settings_with_defaults(m, &st.settings),
    }
}

fn info_with_block(registry: &Registry, m: &Manifest, source: Source, state: Option<&UserState>) -> ExtInfo {
    let mut i = ext_info(m, source, state);
    i.blocked = registry.blocked.get(&m.id).cloned();
    i
}

pub fn user_states(store: &Store) -> Result<HashMap<String, UserState>> {
    Ok(store
        .ext_states()
        .map_err(core_err)?
        .into_iter()
        .map(|r| (r.id, UserState { enabled: r.enabled, languages: r.languages, settings: r.settings }))
        .collect())
}

#[derive(Debug, Serialize)]
pub struct ExtensionList {
    pub extensions: Vec<ExtInfo>,
    pub errors: Vec<crate::LoadError>,
    pub platform: &'static str,
}

pub fn list(registry: &Registry, store: &Store) -> Result<ExtensionList> {
    let states = user_states(store)?;
    Ok(ExtensionList {
        extensions: registry.all().map(|e| info_with_block(registry, &e.manifest, e.source, states.get(&e.manifest.id))).collect(),
        errors: registry.errors.clone(),
        platform: platform(),
    })
}

// ---- resolution ------------------------------------------------------------------------------

fn providers_key(lang: &str) -> String {
    format!("ext.providers.{lang}")
}

fn decorator_key(lang: &str) -> String {
    format!("ext.decoratorOrder.{lang}")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedView {
    pub language: String,
    /// Active extensions in run order.
    pub active: Vec<ExtInfo>,
    pub annotator_order: Vec<String>,
    pub decorator_order: Vec<String>,
    pub disabled: Vec<DisabledView>,
    pub provider_choices: Vec<crate::resolve::ProviderChoice>,
    pub fingerprint: String,
}

#[derive(Debug, Serialize)]
pub struct DisabledView {
    pub id: String,
    pub name: String,
    pub reason: String,
}

pub fn resolve_language(registry: &Registry, store: &Store, language: &str, platform: &str) -> Result<(Resolved, ResolvedView)> {
    let states = user_states(store)?;
    let providers: BTreeMap<String, String> = store
        .get_setting(&providers_key(language))
        .map_err(core_err)?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let order: Vec<String> = store
        .get_setting(&decorator_key(language))
        .map_err(core_err)?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let candidates = registry
        .all()
        .filter(|e| !registry.blocked.contains_key(&e.manifest.id))
        .map(|e| Candidate { manifest: &e.manifest, bundled: e.source == Source::Bundled })
        .collect();
    let r = resolve(&Input { language, platform, candidates, state: &states, providers: &providers, decorator_order: &order });
    let info = |id: &str| registry.get(id).map(|e| info_with_block(registry, &e.manifest, e.source, states.get(id)));
    let view = ResolvedView {
        language: language.to_string(),
        active: r.active.iter().filter_map(|id| info(id)).collect(),
        annotator_order: r.annotator_order.clone(),
        decorator_order: r.decorator_order.clone(),
        disabled: r
            .disabled
            .iter()
            .map(|d| DisabledView {
                id: d.id.clone(),
                name: registry.get(&d.id).map_or_else(|| d.id.clone(), |e| e.manifest.name.clone()),
                reason: d.reason.clone(),
            })
            .chain(registry.blocked.iter().filter_map(|(id, reason)| {
                let e = registry.get(id)?;
                let enabled = states.get(id).is_none_or(|s| s.enabled);
                (enabled && e.manifest.targets_language(language)).then(|| DisabledView { id: id.clone(), name: e.manifest.name.clone(), reason: reason.clone() })
            }))
            .collect(),
        provider_choices: r.provider_choices.clone(),
        fingerprint: r.fingerprint.clone(),
    };
    Ok((r, view))
}

/// Languages from active-or-not language extensions: the registry is the source of truth for what is installed.
pub fn language_defs(registry: &Registry, store: &Store) -> Result<Vec<LanguageDef>> {
    let states = user_states(store)?;
    registry
        .all()
        .filter(|e| e.manifest.kind == Kind::Language && states.get(&e.manifest.id).is_none_or(|s| s.enabled))
        .map(|e| LanguageDef::from_manifest(&e.raw).map_err(|err| Error::Manifest(format!("{}: {err}", e.manifest.id))))
        .collect()
}

/// Deinflection rules (SPEC §16.5) of the enabled language extensions that ship them, by language id.
pub fn deinflectors(registry: &Registry, store: &Store) -> Result<HashMap<String, alst_text::deinflect::Deinflector>> {
    language_files(registry, store, |d| d.deinflection.as_deref(), |json| alst_text::deinflect::Deinflector::from_json(json).map_err(|e| e.to_string()))
}

/// Form description tables (SPEC §7) of the enabled language extensions that ship them, by language id.
pub fn form_tables(registry: &Registry, store: &Store) -> Result<HashMap<String, alst_dict::FormTable>> {
    language_files(registry, store, |d| d.form_descriptions.as_deref(), alst_dict::FormTable::from_json)
}

/// Read the data file each enabled language extension names with `path`.
fn language_files<T>(
    registry: &Registry,
    store: &Store,
    path: impl Fn(&LanguageDef) -> Option<&str>,
    parse: impl Fn(&str) -> std::result::Result<T, String>,
) -> Result<HashMap<String, T>> {
    let states = user_states(store)?;
    let mut out = HashMap::new();
    for e in registry.all().filter(|e| e.manifest.kind == Kind::Language && states.get(&e.manifest.id).is_none_or(|s| s.enabled)) {
        let bad = |err: String| Error::Manifest(format!("{}: {err}", e.manifest.id));
        let def = LanguageDef::from_manifest(&e.raw).map_err(|err| bad(err.to_string()))?;
        let Some(path) = path(&def) else { continue };
        let (bytes, _) = registry.read_file(&e.manifest.id, path)?;
        let json = String::from_utf8(bytes).map_err(|_| bad(format!("{path} is not UTF-8")))?;
        let parsed = parse(&json).map_err(bad)?;
        out.insert(def.id, parsed);
    }
    Ok(out)
}

pub fn set_provider(registry: &Registry, store: &mut Store, language: &str, capability: &str, ext_id: &str) -> Result<()> {
    let ext = registry.get(ext_id).ok_or_else(|| Error::Invalid(format!("no extension '{ext_id}'")))?;
    let lang_provides = |c: &str| {
        ext.manifest.provides.iter().any(|p| p == c) || (ext.manifest.kind == Kind::Language && [format!("{language}.tokenize"), format!("{language}.norm")].contains(&c.to_string()))
    };
    if !lang_provides(capability) {
        return Err(Error::Invalid(format!("'{ext_id}' doesn't provide {capability}")));
    }
    let key = providers_key(language);
    let mut map: BTreeMap<String, String> =
        store.get_setting(&key).map_err(core_err)?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    map.insert(capability.to_string(), ext_id.to_string());
    store.set_setting(&key, &json!(map)).map_err(core_err)
}

pub fn set_decorator_order(store: &mut Store, language: &str, ids: &[String]) -> Result<()> {
    store.set_setting(&decorator_key(language), &json!(ids)).map_err(core_err)
}

// ---- host API calls --------------------------------------------------------------------------

pub struct HostCtx<'a> {
    pub registry: &'a Registry,
    pub store: &'a mut Store,
    pub languages: &'a [LanguageDef],
    /// Media store, scratch and export folders for `srs.importApkg` / `srs.exportApkg` (SPEC §11.8).
    pub srs: Option<crate::srs_api::SrsEnv<'a>>,
    /// `<app-data>/recordings` for `audio.recordings.*` (SPEC §18.4).
    pub recordings: Option<&'a std::path::Path>,
}

fn params<T: for<'de> Deserialize<'de>>(p: &Value) -> Result<T> {
    serde_json::from_value(p.clone()).map_err(|e| Error::Invalid(format!("bad parameters: {e}")))
}

fn need(m: &Manifest, n: Need, what: &str) -> Result<()> {
    if allows(m, &n) {
        Ok(())
    } else {
        Err(Error::Permission(format!("'{}' needs the {what} permission", m.id)))
    }
}

fn manifest_of<'a>(registry: &'a Registry, id: &str) -> Result<&'a Manifest> {
    registry.get(id).map(|e| &e.manifest).ok_or_else(|| Error::Invalid(format!("unknown extension '{id}'")))
}

/// Check that the extension exists and is enabled; returns its manifest.
fn active_manifest<'a>(registry: &'a Registry, store: &Store, id: &str) -> Result<&'a Manifest> {
    let m = manifest_of(registry, id)?;
    if let Some(why) = registry.blocked.get(id) {
        return Err(Error::Permission(format!("extension '{id}' is blocked: {why}")));
    }
    if !user_states(store)?.get(id).is_none_or(|s| s.enabled) {
        return Err(Error::Permission(format!("extension '{id}' is disabled")));
    }
    Ok(m)
}

/// Methods that don't touch the store and may be slow: the shell runs these off the main lock.
pub fn is_net_call(method: &str) -> bool {
    method == "net.fetch"
}

/// `alst.net.fetch` for `ext_id` (blocking; call from a worker thread).
pub fn net_fetch(manifest: &Manifest, p: &Value) -> Result<Value> {
    let req: FetchRequest = params(p)?;
    serde_json::to_value(fetch(manifest, &req)?).map_err(|e| Error::Net(e.to_string()))
}

#[derive(Deserialize)]
struct IdParam {
    id: String,
}

/// Declared data contributions of enabled extensions for `point` (SPEC §18.2): `[{extensionId, item}]`. The UI adds `baseUrl`.
pub fn contributions(registry: &Registry, store: &Store, point: &str, language: Option<&str>) -> Result<Vec<Value>> {
    let states = user_states(store)?;
    let mut out = Vec::new();
    for e in registry.all() {
        let m = &e.manifest;
        if registry.blocked.contains_key(&m.id) || !states.get(&m.id).is_none_or(|s| s.enabled) {
            continue;
        }
        if language.is_some_and(|l| !m.targets_language(l)) {
            continue;
        }
        let items: Vec<Value> = match point {
            "minimalPairs" => m.contributes.minimal_pairs.iter().map(|x| json!(x)).collect(),
            "cueActions" => m.contributes.cue_actions.iter().map(|x| json!(x)).collect(),
            "transcribers" => m.contributes.transcribers.iter().map(|x| json!(x)).collect(),
            _ => return Err(Error::Invalid(format!("unknown contribution point '{point}'"))),
        };
        out.extend(items.into_iter().map(|item| json!({ "extensionId": m.id, "item": item })));
    }
    Ok(out)
}

pub fn manifest_for_call(registry: &Registry, store: &Store, ext_id: &str) -> Result<Manifest> {
    active_manifest(registry, store, ext_id).cloned()
}

pub fn call(ctx: &mut HostCtx, ext_id: &str, method: &str, p: &Value) -> Result<Value> {
    let m = active_manifest(ctx.registry, ctx.store, ext_id)?.clone();
    if let Some(name) = method.strip_prefix("audio.recordings.") {
        let dir = ctx.recordings.ok_or_else(|| Error::Invalid("recordings are not available here".into()))?;
        return crate::recordings::call(ctx.store, dir, &m, name, p);
    }
    if let Some(name) = method.strip_prefix("srs.") {
        return crate::srs_api::call(ctx.store, ctx.languages, ctx.srs.as_ref(), &m, name, p);
    }
    match method {
        "settings.get" => {
            let states = user_states(ctx.store)?;
            let stored = states.get(ext_id).map(|s| s.settings.clone()).unwrap_or_else(|| json!({}));
            Ok(settings_with_defaults(&m, &stored))
        }
        "storage.local.get" => {
            let k: KeyParam = params(p)?;
            Ok(ctx.store.ext_local_get(ext_id, &k.key).map_err(core_err)?.unwrap_or(Value::Null))
        }
        "storage.local.keys" => Ok(json!(ctx.store.ext_local_keys(ext_id).map_err(core_err)?)),
        "storage.local.set" => {
            let KeyValueParam { key, value } = params(p)?;
            check_storage(&key, &value, ctx.store.ext_local_keys(ext_id).map_err(core_err)?)?;
            ctx.store.ext_local_set(ext_id, &key, &value).map_err(core_err)?;
            Ok(Value::Null)
        }
        "storage.local.delete" => {
            let k: KeyParam = params(p)?;
            Ok(json!(ctx.store.ext_local_delete(ext_id, &k.key).map_err(core_err)?))
        }
        "storage.get" => {
            let k: KeyParam = params(p)?;
            Ok(ctx.store.ext_data_get(ext_id, &k.key).map_err(core_err)?.unwrap_or(Value::Null))
        }
        "storage.keys" => Ok(json!(ctx.store.ext_data_keys(ext_id).map_err(core_err)?)),
        "storage.set" => {
            let KeyValueParam { key, value } = params(p)?;
            check_storage(&key, &value, ctx.store.ext_data_keys(ext_id).map_err(core_err)?)?;
            ctx.store.ext_data_set(ext_id, &key, &value).map_err(core_err)?;
            Ok(Value::Null)
        }
        "storage.delete" => {
            let k: KeyParam = params(p)?;
            Ok(json!(ctx.store.ext_data_delete(ext_id, &k.key).map_err(core_err)?))
        }
        "terms.get" => {
            need(&m, Need::TermsRead, "terms:read")?;
            #[derive(Deserialize)]
            struct P {
                language: String,
                ids: Option<Vec<String>>,
                texts: Option<Vec<String>>,
            }
            let P { language, ids, texts } = params(p)?;
            let mut out = Vec::new();
            for id in ids.unwrap_or_default().iter().take(500) {
                if let Ok(t) = ctx.store.get_term(id) {
                    out.push(t);
                }
            }
            if let Some(texts) = texts {
                let lang = lang_of(ctx.languages, &language)?;
                for text in texts.iter().take(500) {
                    if let Some((key, _)) = lang.term_key(text) {
                        if let Some(t) = ctx.store.find_term(&language, &key).map_err(core_err)? {
                            out.push(t);
                        }
                    }
                }
            }
            Ok(json!(out))
        }
        "terms.search" => {
            need(&m, Need::TermsRead, "terms:read")?;
            #[derive(Deserialize)]
            struct P {
                language: String,
                #[serde(default)]
                query: String,
                status: Option<i64>,
            }
            let P { language, query, status } = params(p)?;
            Ok(json!(ctx.store.search_terms(&language, &query, status, 100).map_err(core_err)?))
        }
        "terms.update" => {
            need(&m, Need::TermsWrite, "terms:write")?;
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Patch {
                status: Option<i64>,
                translation: Option<String>,
                notes: Option<String>,
                reading: Option<String>,
            }
            #[derive(Deserialize)]
            struct P {
                id: String,
                patch: Patch,
            }
            let P { id, patch } = params(p)?;
            let t = ctx.store.get_term(&id).map_err(core_err)?;
            let patch = TermPatch { status: patch.status, translation: patch.translation, notes: patch.notes, reading: patch.reading, lemma: None };
            Ok(json!(ctx.store.save_term(&t.language, &t.text, &t.text_lc, t.word_count, &patch).map_err(core_err)?))
        }
        "events.emit" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(rename = "type")]
                ty: String,
                #[serde(default)]
                payload: Value,
                language: Option<String>,
            }
            let P { ty, payload, language } = params(p)?;
            if ty.is_empty() || ty.len() > 64 || !ty.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
                return Err(Error::Invalid(format!("invalid event type '{ty}'")));
            }
            if payload.to_string().len() > STORAGE_MAX_VALUE_BYTES {
                return Err(Error::Invalid("event payload is too large".into()));
            }
            ctx.store.emit_event(&format!("{ext_id}/{ty}"), language.as_deref(), None, &payload).map_err(core_err)?;
            Ok(Value::Null)
        }
        "events.query" => {
            #[derive(Deserialize)]
            struct P {
                #[serde(rename = "type")]
                ty: Option<String>,
                since: Option<i64>,
                limit: Option<usize>,
            }
            let P { ty, since, limit } = params(p)?;
            let own = format!("{ext_id}/");
            let ty = match ty {
                Some(t) if t.starts_with(&own) => Some(t),
                Some(t) => {
                    need(&m, Need::EventsRead, "events:read")?;
                    Some(t)
                }
                None if allows(&m, &Need::EventsRead) => None,
                None => Some(format!("{own}*")),
            };
            Ok(json!(ctx.store.events_query(ty.as_deref(), since, limit.unwrap_or(100).min(1000)).map_err(core_err)?))
        }
        "core.tokenize" => {
            #[derive(Deserialize)]
            struct P {
                language: String,
                text: String,
            }
            let P { language, text } = params(p)?;
            if text.len() > 10_000 {
                return Err(Error::Invalid("text is limited to 10,000 bytes".into()));
            }
            let lang = ctx.languages.iter().find(|l| l.id == language).ok_or_else(|| Error::Invalid(format!("language '{language}' is not installed")))?;
            if let Some(id) = lang.langdata_missing() {
                return Err(Error::Invalid(format!("langdata:{id}")));
            }
            Ok(json!(lang
                .tokenize_flat(&text)
                .into_iter()
                .map(|t| json!({
                    "text": t.text, "norm": t.norm, "isWord": t.is_word, "start": t.start, "end": t.end,
                    "reading": t.ann.get("ja.reading").cloned().unwrap_or(Value::Null),
                }))
                .collect::<Vec<_>>()))
        }
        "library.works" => {
            need(&m, Need::LibraryRead, "library:read")?;
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct P {
                language: Option<String>,
                timed: bool,
            }
            let P { language, timed } = params(p)?;
            Ok(json!(ctx.store.library_works(language.as_deref(), timed).map_err(core_err)?))
        }
        "library.parts" => {
            need(&m, Need::LibraryRead, "library:read")?;
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct P {
                work_id: String,
            }
            let P { work_id } = params(p)?;
            Ok(json!(ctx.store.library_parts(&work_id).map_err(core_err)?))
        }
        "library.part" => {
            need(&m, Need::LibraryRead, "library:read")?;
            let k: IdParam = params(p)?;
            Ok(json!(ctx.store.library_part(&k.id).map_err(core_err)?))
        }
        "extensions.contributions" => {
            #[derive(Deserialize)]
            struct P {
                point: String,
                language: Option<String>,
            }
            let P { point, language } = params(p)?;
            Ok(json!(contributions(ctx.registry, ctx.store, &point, language.as_deref())?))
        }
        "dict.lookup" => {
            need(&m, Need::DictRead, "dict:read")?;
            #[derive(Deserialize)]
            struct P {
                language: String,
                query: String,
            }
            let P { language, query } = params(p)?;
            let key = lang_of(ctx.languages, &language).ok().and_then(|l| l.term_key(&query)).map_or(query, |(k, _)| k);
            Ok(json!(alst_dict::lookup(ctx.store.local_conn(), &language, &key, 30).map_err(|e| Error::Invalid(e.to_string()))?))
        }
        "dict.meta" => {
            need(&m, Need::DictRead, "dict:read")?;
            #[derive(Deserialize)]
            struct P {
                language: String,
                term: Option<String>,
                /// Batch form: rows for up to 500 terms in one call.
                terms: Option<Vec<String>>,
                reading: Option<String>,
                mode: String,
            }
            let P { language, term, terms, reading, mode } = params(p)?;
            if mode != "freq" && mode != "pitch" {
                return Err(Error::Invalid(format!("unknown meta mode '{mode}' (freq or pitch)")));
            }
            let mut all: Vec<String> = terms.unwrap_or_default();
            all.truncate(500);
            all.extend(term);
            let mut out = Vec::new();
            for t in &all {
                out.extend(alst_dict::meta(ctx.store.local_conn(), &language, t, reading.as_deref(), &mode).map_err(|e| Error::Invalid(e.to_string()))?);
            }
            Ok(json!(out))
        }
        other => Err(Error::Invalid(format!("unknown host method '{other}'"))),
    }
}

#[derive(Deserialize)]
struct KeyParam {
    key: String,
}

#[derive(Deserialize)]
struct KeyValueParam {
    key: String,
    value: Value,
}

/// Limits of `alst.storage` and `alst.storage.local` (SPEC §6.9.4), each counted on its own.
fn check_storage(key: &str, value: &Value, keys: Vec<String>) -> Result<()> {
    if key.is_empty() || key.len() > 256 {
        return Err(Error::Invalid("storage keys are 1-256 characters".into()));
    }
    if value.to_string().len() > STORAGE_MAX_VALUE_BYTES {
        return Err(Error::Invalid(format!("storage value for '{key}' exceeds {} KB", STORAGE_MAX_VALUE_BYTES / 1024)));
    }
    if keys.len() >= STORAGE_MAX_KEYS && !keys.iter().any(|k| k == key) {
        return Err(Error::Invalid(format!("storage is limited to {STORAGE_MAX_KEYS} keys")));
    }
    Ok(())
}

fn lang_of<'a>(languages: &'a [LanguageDef], id: &str) -> Result<&'a LanguageDef> {
    languages.iter().find(|l| l.id == id).ok_or_else(|| Error::Invalid(format!("language '{id}' is not installed")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{install, read_package, tests::zip_of};
    use crate::manifest::validate_settings;
    use crate::registry::BUNDLED;
    use std::path::PathBuf;

    struct Fixture {
        root: PathBuf,
        registry: Registry,
        store: Store,
        languages: Vec<LanguageDef>,
    }

    impl Fixture {
        fn new(tag: &str, exts: &[(&str, Value)]) -> Self {
            let root = std::env::temp_dir().join(format!("alst-host-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for (id, extra) in exts {
                let mut m = json!({
                    "id": id, "name": id, "version": "1.0.0", "kind": "addon", "license": "MIT",
                    "apiVersion": "^1.0", "targets": ["*"], "runtime": { "type": "js", "entry": "main.js" }
                });
                for (k, v) in extra.as_object().unwrap() {
                    m[k] = v.clone();
                }
                let bytes = zip_of(&[("extension.json", m.to_string().as_bytes()), ("main.js", b"")]);
                install(&root, &read_package(&bytes).unwrap()).unwrap();
            }
            let registry = Registry::load(&BUNDLED, Some(&root));
            let store = Store::open_in_memory().unwrap();
            let languages = language_defs(&registry, &store).unwrap();
            Self { root, registry, store, languages }
        }

        fn call(&mut self, ext: &str, method: &str, p: Value) -> Result<Value> {
            call(&mut HostCtx { registry: &self.registry, store: &mut self.store, languages: &self.languages, srs: None, recordings: None }, ext, method, &p)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn denied(r: Result<Value>) -> bool {
        matches!(r, Err(Error::Permission(_)))
    }

    #[test]
    fn permissions_are_enforced_per_method() {
        let mut f = Fixture::new(
            "perms",
            &[
                ("a.none", json!({})),
                ("a.read", json!({ "permissions": ["terms:read", "events:read", "dict:read"] })),
                ("a.write", json!({ "permissions": ["terms:write"] })),
            ],
        );
        f.store.save_term("es", "gato", "gato", 1, &TermPatch { status: Some(2), ..Default::default() }).unwrap();
        let id = f.store.find_term("es", "gato").unwrap().unwrap().id;

        for (m, p) in [
            ("terms.get", json!({ "language": "es", "texts": ["gato"] })),
            ("terms.search", json!({ "language": "es" })),
            ("terms.update", json!({ "id": id, "patch": { "status": 3 } })),
            ("dict.lookup", json!({ "language": "es", "query": "gato" })),
            ("dict.meta", json!({ "language": "ja", "term": "橋", "mode": "freq" })),
            ("events.query", json!({ "type": "term.status" })),
        ] {
            assert!(denied(f.call("a.none", m, p.clone())), "a.none {m}");
        }
        assert_eq!(f.call("a.read", "terms.get", json!({ "language": "es", "texts": ["GATO"] })).unwrap()[0]["status"], 2);
        assert_eq!(f.call("a.read", "terms.search", json!({ "language": "es", "query": "ga" })).unwrap().as_array().unwrap().len(), 1);
        assert!(f.call("a.read", "dict.lookup", json!({ "language": "es", "query": "gato" })).unwrap().as_array().unwrap().is_empty());
        assert!(f.call("a.read", "dict.meta", json!({ "language": "ja", "term": "橋", "mode": "freq" })).unwrap().as_array().unwrap().is_empty());
        assert!(f.call("a.read", "dict.meta", json!({ "language": "ja", "term": "橋", "mode": "ipa" })).is_err(), "only freq and pitch");
        assert_eq!(f.call("a.read", "events.query", json!({ "type": "term.status" })).unwrap().as_array().unwrap().len(), 1);
        assert!(denied(f.call("a.read", "terms.update", json!({ "id": id, "patch": { "status": 3 } }))));
        let updated = f.call("a.write", "terms.update", json!({ "id": id, "patch": { "status": 3, "translation": "cat" } })).unwrap();
        assert_eq!((updated["status"].clone(), updated["translation"].clone()), (json!(3), json!("cat")));
        assert!(f.call("a.write", "terms.update", json!({ "id": id, "patch": { "lemma": "x" } })).is_err(), "unknown patch fields rejected");
        assert!(f.call("a.write", "terms.update", json!({ "id": id, "patch": { "status": 7 } })).is_err());
        assert!(f.call("a.write", "terms.get", json!({ "language": "es", "ids": [id] })).is_ok(), "write implies read");
    }

    #[test]
    fn local_storage_is_namespaced_and_never_synced() {
        let mut f = Fixture::new("storage-local", &[("a.one", json!({})), ("a.two", json!({}))]);
        f.call("a.one", "storage.set", json!({ "key": "k", "value": "synced" })).unwrap();
        let before = f.store.vector().unwrap();
        f.call("a.one", "storage.local.set", json!({ "key": "k", "value": true })).unwrap();
        assert_eq!(f.call("a.one", "storage.local.get", json!({ "key": "k" })).unwrap(), json!(true));
        assert_eq!(f.call("a.one", "storage.get", json!({ "key": "k" })).unwrap(), json!("synced"), "two separate stores");
        assert_eq!(f.call("a.two", "storage.local.get", json!({ "key": "k" })).unwrap(), Value::Null);
        assert_eq!(f.call("a.two", "storage.local.keys", json!({})).unwrap(), json!([]));
        assert_eq!(f.call("a.one", "storage.local.keys", json!({})).unwrap(), json!(["k"]));
        assert_eq!(f.call("a.one", "storage.local.delete", json!({ "key": "k" })).unwrap(), json!(true));
        assert_eq!(f.call("a.one", "storage.local.get", json!({ "key": "k" })).unwrap(), Value::Null);
        assert!(f.call("a.one", "storage.local.set", json!({ "key": "", "value": 1 })).is_err());
        assert_eq!(f.store.vector().unwrap(), before, "nothing for sync to send");
    }

    #[test]
    fn storage_is_namespaced_and_limited() {
        let mut f = Fixture::new("storage", &[("a.one", json!({})), ("a.two", json!({}))]);
        f.call("a.one", "storage.set", json!({ "key": "k", "value": { "n": 1 } })).unwrap();
        assert_eq!(f.call("a.one", "storage.get", json!({ "key": "k" })).unwrap(), json!({ "n": 1 }));
        assert_eq!(f.call("a.two", "storage.get", json!({ "key": "k" })).unwrap(), Value::Null);
        assert_eq!(f.call("a.one", "storage.keys", json!({})).unwrap(), json!(["k"]));
        assert_eq!(f.call("a.one", "storage.delete", json!({ "key": "k" })).unwrap(), json!(true));
        assert_eq!(f.call("a.one", "storage.get", json!({ "key": "k" })).unwrap(), Value::Null);
        let big = "x".repeat(STORAGE_MAX_VALUE_BYTES);
        assert!(f.call("a.one", "storage.set", json!({ "key": "big", "value": big })).is_err());
        for i in 0..STORAGE_MAX_KEYS {
            f.store.ext_data_set("a.one", &format!("k{i}"), &json!(i)).unwrap();
        }
        assert!(f.call("a.one", "storage.set", json!({ "key": "one-too-many", "value": 1 })).is_err());
        assert!(f.call("a.one", "storage.set", json!({ "key": "k5", "value": 1 })).is_ok(), "overwriting is fine at the cap");
        assert!(f.call("a.one", "storage.set", json!({ "key": "", "value": 1 })).is_err());
    }

    #[test]
    fn events_are_prefixed_and_own_events_always_readable() {
        let mut f = Fixture::new("events", &[("a.none", json!({})), ("a.read", json!({ "permissions": ["events:read"] }))]);
        f.call("a.none", "events.emit", json!({ "type": "seen", "payload": { "x": 1 } })).unwrap();
        assert!(f.call("a.none", "events.emit", json!({ "type": "bad type" })).is_err());
        let own = f.call("a.none", "events.query", json!({ "type": "a.none/seen" })).unwrap();
        assert_eq!(own.as_array().unwrap().len(), 1);
        assert_eq!(own[0]["type"], "a.none/seen");
        f.store.emit_event("part.read", Some("es"), None, &json!({})).unwrap();
        assert!(denied(f.call("a.none", "events.query", json!({ "type": "part.read" }))));
        assert!(denied(f.call("a.none", "events.query", json!({ "type": "a.read/seen" }))), "not another extension's");
        let unfiltered = f.call("a.none", "events.query", json!({})).unwrap();
        assert_eq!(unfiltered.as_array().unwrap().len(), 1, "without the permission, no type means own events only");
        assert_eq!(f.call("a.read", "events.query", json!({})).unwrap().as_array().unwrap().len(), 2);
    }

    #[test]
    fn unknown_disabled_and_unknown_methods_are_refused() {
        let mut f = Fixture::new("refuse", &[("a.one", json!({}))]);
        assert!(f.call("nobody", "storage.keys", json!({})).is_err());
        assert!(f.call("a.one", "storage.explode", json!({})).is_err());
        assert!(f.call("a.one", "storage.get", json!({ "wrong": 1 })).is_err());
        f.store.set_ext_state("a.one", Some(false), None, None).unwrap();
        assert!(denied(f.call("a.one", "storage.keys", json!({}))), "disabled extensions can't call the host");
    }

    #[test]
    fn settings_get_merges_defaults() {
        let schema = json!({ "contributes": { "settings": { "type": "object", "properties": { "n": { "type": "number", "default": 3 } } } } });
        let mut f = Fixture::new("settings", &[("a.s", schema)]);
        assert_eq!(f.call("a.s", "settings.get", json!({})).unwrap(), json!({ "n": 3 }));
        f.store.set_ext_state("a.s", None, Some(&json!({ "n": 9 })), None).unwrap();
        assert_eq!(f.call("a.s", "settings.get", json!({})).unwrap(), json!({ "n": 9 }));
        assert!(validate_settings(&f.registry.get("a.s").unwrap().manifest, &json!({ "n": "x" })).is_err());
    }

    #[test]
    fn resolve_uses_stored_state_providers_and_order() {
        let provides = |c: &str| json!({ "provides": [c] });
        let mut f = Fixture::new("resolve", &[("a.p1", provides("es.pos")), ("a.p2", provides("es.pos"))]);
        // Bundled first-party extensions are active too; look only at the fixtures.
        let mine = |r: &Resolved| r.active.iter().filter(|id| id.as_str() == "lang.es" || id.starts_with("a.")).cloned().collect::<Vec<_>>();
        let (r, view) = resolve_language(&f.registry, &f.store, "es", "macos").unwrap();
        assert_eq!(mine(&r), vec!["lang.es", "a.p1"]);
        assert_eq!(view.provider_choices[0].chosen, "a.p1");
        set_provider(&f.registry, &mut f.store, "es", "es.pos", "a.p2").unwrap();
        assert!(set_provider(&f.registry, &mut f.store, "es", "es.other", "a.p2").is_err());
        assert!(set_provider(&f.registry, &mut f.store, "es", "es.pos", "nope").is_err());
        let (r, _) = resolve_language(&f.registry, &f.store, "es", "macos").unwrap();
        assert_eq!(mine(&r), vec!["lang.es", "a.p2"]);
        f.store.set_ext_state("a.p2", Some(false), None, None).unwrap();
        let (r, _) = resolve_language(&f.registry, &f.store, "es", "macos").unwrap();
        assert_eq!(mine(&r), vec!["lang.es", "a.p1"], "disabling a chosen provider falls back");
        let list = list(&f.registry, &f.store).unwrap();
        assert!(list.extensions.iter().any(|e| e.id == "a.p2" && !e.enabled && e.source == Source::Installed));
    }

    #[test]
    fn bundled_cjk_addons_resolve_per_language() {
        let f = Fixture::new("cjk", &[]);
        let active = |lang: &str| -> (Vec<String>, Vec<(String, String)>) {
            let (r, _) = resolve_language(&f.registry, &f.store, lang, "macos").unwrap();
            (r.active.clone(), r.disabled.iter().map(|d| (d.id.clone(), d.reason.clone())).collect())
        };
        let (ja, _) = active("ja");
        for id in ["lang.ja", "ja.furigana", "ja.pitch", "addon.grammar-colors"] {
            assert!(ja.contains(&id.to_string()), "{id} active for ja: {ja:?}");
        }
        assert!(!ja.contains(&"ko.hanja".to_string()));
        let (ko, _) = active("ko");
        assert!(ko.contains(&"ko.hanja".to_string()) && ko.contains(&"addon.grammar-colors".to_string()) && !ko.contains(&"ja.pitch".to_string()));
        // the capability system at work: no es.pos, so grammar colours switch themselves off with a reason
        let (es, disabled) = active("es");
        assert!(!es.contains(&"addon.grammar-colors".to_string()));
        assert!(disabled.iter().any(|(id, why)| id == "addon.grammar-colors" && why.contains("es.pos")), "{disabled:?}");
    }

    #[test]
    fn language_defs_come_from_the_registry() {
        let mut f = Fixture::new("langs", &[]);
        let mut ids = f.languages.iter().map(|l| l.id.as_str()).collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids, vec!["es", "ja", "ko"]);
        f.store.set_ext_state("lang.es", Some(false), None, None).unwrap();
        let ids: Vec<String> = language_defs(&f.registry, &f.store).unwrap().into_iter().map(|l| l.id).collect();
        assert!(!ids.contains(&"es".to_string()));
        let rules = deinflectors(&f.registry, &f.store).unwrap();
        assert!(rules.contains_key("ja") && !rules.contains_key("ko") && !rules.contains_key("es"));
        let tables = form_tables(&f.registry, &f.store).unwrap();
        assert!(!tables.contains_key("es"), "disabled above");
        f.store.set_ext_state("lang.es", Some(true), None, None).unwrap();
        assert_eq!(form_tables(&f.registry, &f.store).unwrap()["es"].wordings().len(), 2);
        assert!(!rules["ja"].deinflect("食べさせられた").iter().all(|c| c.text != "食べる"));
    }

    #[test]
    fn srs_methods_check_srs_permissions() {
        let mut f = Fixture::new(
            "srs",
            &[
                ("a.none", json!({})),
                ("a.read", json!({ "permissions": ["srs:read"] })),
                ("a.write", json!({ "permissions": ["srs:write"] })),
            ],
        );
        f.store.set_setting("srs.defaultDeckKind", &json!("concept")).unwrap();
        let term = f.store.save_term("es", "gato", "gato", 1, &TermPatch { status: Some(1), translation: Some("cat".into()), ..Default::default() }).unwrap().id;
        for (m, p) in [
            ("srs.settings", json!({})),
            ("srs.decks", json!({})),
            ("srs.queue", json!({})),
            ("srs.stats", json!({})),
            ("srs.browse", json!({})),
            ("srs.answer", json!({ "cardId": "x", "rating": 3 })),
            ("srs.addTerm", json!({ "termId": term })),
            ("srs.setSetting", json!({ "key": "srs.statusLink", "value": "reviews-only" })),
            ("srs.exportApkg", json!({ "deckIds": [] })),
        ] {
            assert!(denied(f.call("a.none", m, p.clone())), "a.none {m}");
        }
        // Reading does not allow changing.
        assert!(f.call("a.read", "srs.settings", json!({})).is_ok());
        assert!(f.call("a.read", "srs.decks", json!({})).is_ok());
        for (m, p) in [
            ("srs.addTerm", json!({ "termId": term })),
            ("srs.answer", json!({ "cardId": "x", "rating": 3 })),
            ("srs.setSetting", json!({ "key": "srs.statusLink", "value": "reviews-only" })),
            ("srs.deleteCards", json!({ "cardIds": ["x"] })),
            ("srs.importApkg", json!({ "uploadId": "x" })),
        ] {
            assert!(denied(f.call("a.read", m, p.clone())), "a.read {m}");
        }
        // Writing allows changing and reading what it changes.
        let created = f.call("a.write", "srs.addTerm", json!({ "termId": term })).unwrap();
        let card = created["created"][0].as_str().unwrap().to_string();
        assert_eq!(f.call("a.write", "srs.queue", json!({})).unwrap().as_array().unwrap().len(), 1);
        let r = f.call("a.write", "srs.answer", json!({ "cardId": card, "rating": 3, "durationMs": 1200 })).unwrap();
        assert_eq!(r["state"]["queue"], "learning");
        assert!(f.call("a.write", "srs.undo", json!({ "cardId": card })).unwrap()["undone"].as_bool().unwrap());
        // Settings are validated; unknown methods and bad parameters are errors, not panics.
        assert!(f.call("a.write", "srs.setSetting", json!({ "key": "srs.statusLink", "value": "nonsense" })).is_err());
        assert!(f.call("a.write", "srs.setSetting", json!({ "key": "terms.status", "value": 1 })).is_err());
        assert!(f.call("a.write", "srs.nope", json!({})).is_err());
        assert!(f.call("a.write", "srs.answer", json!({ "cardId": card, "rating": 9 })).is_err());
        let card_view = f.call("a.read", "srs.card", json!({ "cardId": card })).unwrap();
        assert_eq!(card_view["next"].as_array().unwrap().len(), 4);
        assert!(card_view["rendered"]["front"].as_str().unwrap().contains("gato"));
    }

    #[test]
    fn mine_accepts_what_the_module_sends() {
        let mut f = Fixture::new("mine", &[("a.write", json!({ "permissions": ["srs:write"] }))]);
        let r = f.call(
            "a.write",
            "srs.mine",
            json!({
                "language": "es", "text": "gato", "sentence": "El <b>gato</b> duerme.", "target": "gato", "meaning": "cat", "sentenceMeaning": "",
                "audio": "[sound:alstclip:ab:1:2]", "source": { "workId": "w", "partId": "p", "start": 0, "end": 15, "cue": { "start": 1, "end": 2, "mediaHash": "ab" } },
                "tags": ["mined"],
            }),
        );
        assert!(r.is_ok(), "{r:?}");
        let b = f.call("a.write", "srs.browse", json!({})).unwrap();
        assert!(b.to_string().contains("gato"), "{b}");
        // Deck-level suspend and delete, then the word can be added again.
        let deck = f.call("a.write", "srs.decks", json!({})).unwrap()[0]["id"].as_str().unwrap().to_string();
        f.call("a.write", "srs.suspendDeck", json!({ "deckId": deck })).unwrap();
        let d = f.call("a.write", "srs.decks", json!({})).unwrap();
        assert_eq!(d[0]["suspended"], d[0]["total"]);
        f.call("a.write", "srs.suspendDeck", json!({ "deckId": deck, "suspended": false })).unwrap();
        assert_eq!(f.call("a.write", "srs.decks", json!({})).unwrap()[0]["suspended"], 0);
        f.call("a.write", "srs.deleteDeck", json!({ "deckId": deck })).unwrap();
        assert!(f.call("a.write", "srs.decks", json!({})).unwrap().as_array().unwrap().is_empty());
        let again = f.call("a.write", "srs.addTerm", json!({ "language": "es", "text": "gato" })).unwrap();
        assert_eq!(again["created"].as_array().unwrap().len(), 1, "a deleted deck's word can be added again");
    }

    #[test]
    fn library_reads_need_library_read_and_contributions_list_enabled_extensions() {
        let mut f = Fixture::new(
            "library",
            &[
                ("a.none", json!({})),
                ("a.lib", json!({ "permissions": ["library:read"] })),
                (
                    "a.cues",
                    json!({
                        "contributes": { "commands": [{ "id": "go", "title": "Go" }], "cueActions": [{ "id": "go", "title": "Go", "command": "go" }] }
                    }),
                ),
            ],
        );
        let timing = r#"{"v":1,"cues":[{"start":0,"end":900,"a":0,"b":4}]}"#;
        let mut w = alst_core::NewWork::text("es", "Con audio", "hola");
        w.parts[0].media_hash = Some("ab".repeat(32));
        w.parts[0].timing = Some(timing.into());
        let timed = f.store.create_work(w).unwrap();
        let plain = f.store.create_work(alst_core::NewWork::text("es", "Solo texto", "uno dos")).unwrap();
        f.store.create_work(alst_core::NewWork::text("ja", "日本語", "こんにちは")).unwrap();

        // Tokenising is open to every extension: it only works on the text it is given.
        let toks = f.call("a.none", "core.tokenize", json!({ "language": "es", "text": "¡Hola, Mundo!" })).unwrap();
        let words: Vec<(String, String)> = toks.as_array().unwrap().iter().filter(|t| t["isWord"] == true).map(|t| (t["text"].as_str().unwrap().into(), t["norm"].as_str().unwrap().into())).collect();
        assert_eq!(words, vec![("Hola".into(), "hola".into()), ("Mundo".into(), "mundo".into())]);
        assert!(f.call("a.none", "core.tokenize", json!({ "language": "xx", "text": "a" })).is_err());
        assert!(f.call("a.none", "core.tokenize", json!({ "language": "es", "text": "x".repeat(10_001) })).is_err());
        assert!(denied(f.call("a.none", "library.works", json!({}))));
        assert!(denied(f.call("a.none", "library.part", json!({ "id": "x" }))));
        let all = f.call("a.lib", "library.works", json!({})).unwrap();
        assert_eq!(all.as_array().unwrap().len(), 3);
        let es = f.call("a.lib", "library.works", json!({ "language": "es" })).unwrap();
        assert_eq!(es.as_array().unwrap().len(), 2);
        let t = f.call("a.lib", "library.works", json!({ "language": "es", "timed": true })).unwrap();
        let t = t.as_array().unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!((t[0]["id"].clone(), t[0]["timedParts"].clone()), (json!(timed.id), json!(1)));
        let part_id = t[0]["firstPartId"].as_str().unwrap().to_string();
        let part = f.call("a.lib", "library.part", json!({ "id": part_id })).unwrap();
        assert_eq!((part["text"].clone(), part["language"].clone(), part["title"].clone()), (json!("hola"), json!("es"), json!("Con audio")));
        assert_eq!(part["mediaHash"], json!("ab".repeat(32)));
        assert_eq!(part["timing"]["cues"][0]["end"], 900);
        let plain_part = f.store.list_parts(&plain.id).unwrap()[0].id.clone();
        assert_eq!(f.call("a.lib", "library.part", json!({ "id": plain_part })).unwrap()["timing"], Value::Null);
        assert!(f.call("a.lib", "library.part", json!({ "id": "nope" })).is_err());
        let parts = f.call("a.lib", "library.parts", json!({ "workId": timed.id })).unwrap();
        assert_eq!((parts[0]["timed"].clone(), parts[0]["idx"].clone()), (json!(true), json!(0)));
        assert_eq!(f.call("a.lib", "library.parts", json!({ "workId": plain.id })).unwrap()[0]["timed"], json!(false));
        assert!(denied(f.call("a.none", "library.parts", json!({ "workId": plain.id }))));

        // Contributions are open to every extension and cover enabled extensions only.
        let of = |f: &mut Fixture, id: &str| -> Vec<Value> {
            f.call("a.none", "extensions.contributions", json!({ "point": "cueActions" })).unwrap().as_array().unwrap().iter().filter(|c| c["extensionId"] == id).cloned().collect()
        };
        assert_eq!(of(&mut f, "a.cues"), vec![json!({ "extensionId": "a.cues", "item": { "id": "go", "title": "Go", "command": "go" } })]);
        assert_eq!(of(&mut f, "module.practice").len(), 2, "the bundled practice module contributes Shadow and Dictation");
        f.store.set_ext_state("a.cues", Some(false), None, None).unwrap();
        assert!(of(&mut f, "a.cues").is_empty());
        let pairs = f.call("a.none", "extensions.contributions", json!({ "point": "minimalPairs", "language": "es" })).unwrap();
        assert!(pairs.as_array().unwrap().iter().any(|c| c["extensionId"] == "lang.es" && c["item"]["file"] == "minimal-pairs.json"));
        let ja = f.call("a.none", "extensions.contributions", json!({ "point": "minimalPairs", "language": "ja" })).unwrap();
        assert!(ja.as_array().unwrap().iter().all(|c| c["extensionId"] != "lang.es"), "only the language's own sets");
        assert!(f.call("a.none", "extensions.contributions", json!({ "point": "nope" })).is_err());
    }
}
