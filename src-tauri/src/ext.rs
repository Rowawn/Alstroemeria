//! Extension commands and the `alstext://` protocol. Logic lives in `alst-ext`; this only wires it to Tauri.

use crate::{AppState, Res, err};
use alst_ext::host::{self, ExtInfo, ExtensionList, ResolvedView};
use alst_ext::{Registry, Source, install};
use serde::Serialize;
use serde_json::Value;
use tauri::http::{Request as HttpRequest, Response, StatusCode};
use tauri::ipc::Request;
use tauri::{Manager, State, UriSchemeContext, Wry};

/// Reload the registry and language definitions after the set of extensions or their state changed.
pub(crate) fn reload(state: &AppState) -> Res<()> {
    let mut reg = state.registry.write().map_err(err)?;
    *reg = Registry::load(&alst_ext::registry::BUNDLED, Some(&state.ext_root));
    let store = state.store()?;
    reg.compute_blocked(&store.native_approved().map_err(err)?, &state.data_dir);
    *state.languages.write().map_err(err)? = host::language_defs(&reg, &store).map_err(err)?;
    *state.deinflectors.write().map_err(err)? = host::deinflectors(&reg, &store).map_err(err)?;
    *state.form_tables.write().map_err(err)? = host::form_tables(&reg, &store).map_err(err)?;
    Ok(())
}

#[tauri::command(async)]
pub fn list_extensions(state: State<AppState>) -> Res<ExtensionList> {
    let reg = state.registry()?;
    let store = state.store()?;
    host::list(&reg, &store).map_err(err)
}

#[tauri::command(async)]
pub fn resolve_extensions(state: State<AppState>, language: String) -> Res<ResolvedView> {
    let reg = state.registry()?;
    let store = state.store()?;
    Ok(host::resolve_language(&reg, &store, &language, host::platform()).map_err(err)?.1)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    #[serde(flatten)]
    info: ExtInfo,
    /// Version already installed or bundled under this id, if any.
    existing_version: Option<String>,
    file_count: usize,
}

/// Validate a `.alext` without installing it; the UI shows its permissions before `install_extension`.
#[tauri::command]
pub fn inspect_extension(state: State<AppState>, request: Request<'_>) -> Res<PackageInfo> {
    let pkg = install::read_package(&crate::file_body(&state, &request)?).map_err(err)?;
    let reg = state.registry()?;
    Ok(PackageInfo {
        existing_version: reg.get(&pkg.manifest.id).map(|e| e.manifest.version.clone()),
        file_count: pkg.files.len(),
        info: host::ext_info(&pkg.manifest, Source::Installed, None),
    })
}

#[tauri::command]
pub fn install_extension(state: State<AppState>, request: Request<'_>) -> Res<ExtInfo> {
    install_bytes(&state, &crate::file_body(&state, &request)?)
}

/// Validate, install and enable a `.alext` the user chose to install (SPEC §6.9.2).
pub(crate) fn install_bytes(state: &AppState, body: &[u8]) -> Res<ExtInfo> {
    let pkg = install::read_package(body).map_err(err)?;
    {
        let reg = state.registry()?;
        if let Some(b) = reg.get(&pkg.manifest.id).filter(|e| e.source == Source::Bundled) {
            if b.manifest.semver() >= pkg.manifest.semver() {
                return Err(format!(
                    "'{}' is bundled with the app at version {}; install a newer version to replace it",
                    pkg.manifest.id, b.manifest.version
                ));
            }
        }
    }
    if pkg.manifest.is_native() {
        state.natives.stop(&pkg.manifest.id);
    }
    install::install(&state.ext_root, &pkg).map_err(err)?;
    // Installing is the user's explicit approval: enable it, keeping any settings from an earlier install.
    // The package is kept and recorded so paired devices install it too (SPEC §9.6).
    let (hash, size) = state.media.put_bytes(body, install::MAX_TOTAL_BYTES).map_err(err)?;
    {
        let mut store = state.store()?;
        store.register_media(&hash, "application/zip", size as i64, Some(&format!("{}.alext", pkg.manifest.id))).map_err(err)?;
        store.put_extension_package(&pkg.manifest.id, &pkg.manifest.version, &hash).map_err(err)?;
        store.set_ext_state(&pkg.manifest.id, Some(true), None, None).map_err(err)?;
        // The UI showed the native-code warning and asked twice before calling this (SPEC §18.1).
        if pkg.manifest.is_native() {
            store.approve_native(&pkg.manifest.id, &pkg.manifest.version).map_err(err)?;
        }
    }
    reload(state)?;
    let store = state.store()?;
    let states = host::user_states(&store).map_err(err)?;
    Ok(host::ext_info(&pkg.manifest, Source::Installed, states.get(&pkg.manifest.id)))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinView {
    id: String,
    name: String,
    version: String,
    author: String,
    size: u64,
    published: bool,
    installed_version: Option<String>,
    /// This device has a library for it.
    available_here: bool,
}

/// Native extensions the app can download, and whether they are installed (SPEC §18.6).
#[tauri::command]
pub fn native_pins(state: State<AppState>) -> Res<Vec<PinView>> {
    let reg = state.registry()?;
    let platform = host::platform();
    Ok(alst_ext::pins::all()
        .into_iter()
        .map(|p| PinView {
            installed_version: reg.get(&p.id).map(|e| e.manifest.version.clone()),
            published: p.published(),
            // The pin knows no manifest; Whisper has libraries for these (the manifest is checked again on install).
            available_here: platform != "ios",
            id: p.id,
            name: p.name,
            version: p.version,
            author: p.author,
            size: p.size,
        })
        .collect())
}

/// Download the pinned package `id` (hash and size checked) and install it. The UI showed the native-code warning first.
/// Progress arrives as `ext:pin-progress`.
#[tauri::command]
pub async fn install_pinned(app: tauri::AppHandle, state: State<'_, AppState>, id: String) -> Res<ExtInfo> {
    use tauri::Emitter;
    let pin = alst_ext::pins::find(&id).ok_or("unknown extension")?;
    if !pin.published() {
        return Err(format!("{} has not been published yet; install it from a .alext file instead", pin.name));
    }
    let dir = state.data_dir.join("tmp").join("pins");
    let (app2, pin2) = (app.clone(), pin.clone());
    let bytes = tauri::async_runtime::spawn_blocking(move || -> Res<Vec<u8>> {
        let req = alst_ext::files::DownloadReq { url: pin2.url.clone(), name: format!("{}.alext", pin2.id), sha256: Some(pin2.sha256.clone()), size: Some(pin2.size) };
        let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
        let info = alst_ext::files::download_with(
            &|u| alst_ext::pins::check_url(u),
            &dir,
            &req,
            &alst_ext::files::Ureq,
            &std::sync::atomic::AtomicBool::new(false),
            &mut |done, total| {
                if last.elapsed() >= std::time::Duration::from_millis(150) || Some(done) == total {
                    last = std::time::Instant::now();
                    let _ = app2.emit("ext:pin-progress", serde_json::json!({ "id": pin2.id, "done": done, "total": total }));
                }
            },
        )
        .map_err(err)?;
        let bytes = std::fs::read(dir.join(&info.name)).map_err(err)?;
        let _ = std::fs::remove_file(dir.join(&info.name));
        Ok(bytes)
    })
    .await
    .map_err(err)??;
    // The hash matched, but still never install a package that is not the one asked for.
    let got = install::read_package(&bytes).map_err(err)?.manifest.id;
    if got != pin.id {
        return Err(format!("the downloaded package is '{got}', not '{}'", pin.id));
    }
    install_bytes(&state, &bytes)
}

#[tauri::command]
pub fn uninstall_extension(state: State<AppState>, id: String) -> Res<()> {
    {
        let reg = state.registry()?;
        match reg.get(&id) {
            None => return Err(format!("no extension '{id}'")),
            Some(e) if e.source == Source::Bundled => return Err("bundled extensions can be disabled, not uninstalled".into()),
            Some(_) => {}
        }
    }
    state.natives.stop(&id);
    install::uninstall(&state.ext_root, &id).map_err(err)?;
    // Keep the row (disabled) so settings survive a reinstall (SPEC §6.9.2).
    {
        let mut store = state.store()?;
        store.set_ext_state(&id, Some(false), None, None).map_err(err)?;
        store.delete_extension_package(&id).map_err(err)?;
        store.revoke_native(&id).map_err(err)?;
    }
    reload(&state)
}

fn known(state: &AppState, id: &str) -> Res<()> {
    state.registry()?.get(id).map(|_| ()).ok_or_else(|| format!("no extension '{id}'"))
}

#[tauri::command]
pub fn set_extension_enabled(state: State<AppState>, id: String, enabled: bool) -> Res<()> {
    known(&state, &id)?;
    if !enabled {
        state.natives.stop(&id);
    }
    state.store()?.set_ext_state(&id, Some(enabled), None, None).map_err(err)?;
    reload(&state)
}

/// The user confirmed a native extension's warning on this device (a package that arrived by sync), or chose to
/// try again after it crashed the app (SPEC §18.1).
#[tauri::command]
pub fn allow_native_extension(state: State<AppState>, id: String) -> Res<()> {
    let version = state.registry()?.get(&id).map(|e| e.manifest.version.clone()).ok_or_else(|| format!("no extension '{id}'"))?;
    alst_ext::native::Natives::clear_crash(&state.data_dir, &id);
    {
        let mut store = state.store()?;
        store.approve_native(&id, &version).map_err(err)?;
        store.set_ext_state(&id, Some(true), None, None).map_err(err)?;
    }
    reload(&state)
}

#[tauri::command]
pub fn set_extension_languages(state: State<AppState>, id: String, languages: Vec<String>) -> Res<()> {
    known(&state, &id)?;
    state.store()?.set_ext_state(&id, None, None, Some(&languages)).map_err(err)
}

#[tauri::command]
pub fn set_extension_settings(state: State<AppState>, id: String, settings: Value) -> Res<()> {
    let reg = state.registry()?;
    let ext = reg.get(&id).ok_or_else(|| format!("no extension '{id}'"))?;
    alst_ext::validate_settings(&ext.manifest, &settings).map_err(err)?;
    state.store()?.set_ext_state(&id, None, Some(&settings), None).map_err(err)
}

#[tauri::command]
pub fn set_provider(state: State<AppState>, language: String, capability: String, ext_id: String) -> Res<()> {
    let reg = state.registry()?;
    let mut store = state.store()?;
    host::set_provider(&reg, &mut store, &language, &capability, &ext_id).map_err(err)
}

#[tauri::command]
pub fn set_decorator_order(state: State<AppState>, language: String, ids: Vec<String>) -> Res<()> {
    let mut store = state.store()?;
    host::set_decorator_order(&mut store, &language, &ids).map_err(err)
}

/// Host-API entry point for extensions. The UI host passes the id of the worker (or panel) the call
/// came from; permissions are checked here (SPEC §6.9.4).
#[tauri::command]
pub async fn ext_call(app: tauri::AppHandle, state: State<'_, AppState>, ext_id: String, method: String, params: Value) -> Res<Value> {
    if crate::native::is_native_method(&method) {
        return crate::native::handle(app, ext_id, method, params).await;
    }
    if crate::audio::is_audio_method(&method) {
        return crate::audio::handle(app, ext_id, method, params).await;
    }
    if host::is_net_call(&method) {
        let manifest = {
            let reg = state.registry()?;
            let store = state.store()?;
            host::manifest_for_call(&reg, &store, &ext_id).map_err(err)?
        };
        return tauri::async_runtime::spawn_blocking(move || host::net_fetch(&manifest, &params))
            .await
            .map_err(err)?
            .map_err(err);
    }
    host_call(&app, &state, &ext_id, &method, &params)
}

/// The synchronous part of a host-API call, shared by workers (`ext_call`) and native libraries (`alst_ext::native::Bridge`).
pub(crate) fn host_call(app: &tauri::AppHandle, state: &AppState, ext_id: &str, method: &str, params: &Value) -> Res<Value> {
    let reg = state.registry()?;
    let languages = state.languages.read().map_err(err)?;
    let mut store = state.store()?;
    let scratch = state.data_dir.join("tmp");
    let export_dir = app.path().download_dir().unwrap_or_else(|_| state.data_dir.join("exports"));
    let srs = alst_ext::srs_api::SrsEnv { media: &state.media, scratch: &scratch, export_dir: &export_dir };
    let recordings = state.data_dir.join("recordings");
    let before = store.last_stamp();
    let result = host::call(&mut host::HostCtx { registry: &reg, store: &mut store, languages: &languages, srs: Some(srs), recordings: Some(&recordings) }, ext_id, method, params)
        .map_err(err);
    if store.terms_changed_since(before).unwrap_or(false) {
        let _ = tauri::Emitter::emit(app, "alst:terms-changed", ()); // an open word shows it, such as a translation filled in by "Add to review"
    }
    state.forward_events(app, &store);
    result
}

// ---- alstext:// ------------------------------------------------------------------------------

/// The app's colours, light and dark, for extension documents.
const THEME: &str = include_str!("../../ui/src/theme.css");

/// CSP for extension documents (panels). They can't reach the network, the app, or each other.
const PANEL_CSP: &str = "default-src 'none'; script-src 'unsafe-inline' alstext: http://alstext.localhost; \
style-src 'unsafe-inline' alstext: http://alstext.localhost; img-src data: alstext: http://alstext.localhost alstmedia: http://alstmedia.localhost; \
media-src alstmedia: http://alstmedia.localhost alstext: http://alstext.localhost; connect-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'";

fn respond(status: StatusCode, mime: &str, body: Vec<u8>, html: bool) -> Response<Vec<u8>> {
    let mut b = Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Access-Control-Allow-Origin", "*")
        .header("Cross-Origin-Resource-Policy", "cross-origin")
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff");
    if html {
        b = b.header("Content-Security-Policy", PANEL_CSP);
    }
    b.body(body).expect("static response")
}

/// `alstext://<id>/<path>` on macOS/Linux/iOS, `http://alstext.localhost/<id>/<path>` on Windows/Android.
fn split(uri: &tauri::http::Uri) -> Option<(String, String)> {
    let decode = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned();
    // Android rewrites `http://alstext.localhost/<id>/<path>` to `alstext://localhost/<id>/<path>`.
    if uri.scheme_str() == Some("alstext") && uri.host() != Some("localhost") {
        Some((uri.host()?.to_string(), decode(uri.path().trim_start_matches('/'))))
    } else {
        let path = uri.path().trim_start_matches('/');
        let (id, rest) = path.split_once('/')?;
        Some((decode(id), decode(rest)))
    }
}

pub fn serve(ctx: UriSchemeContext<'_, Wry>, request: HttpRequest<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() == tauri::http::Method::OPTIONS {
        return respond(StatusCode::NO_CONTENT, "text/plain", vec![], false);
    }
    let Some(state) = ctx.app_handle().try_state::<AppState>() else {
        return respond(StatusCode::SERVICE_UNAVAILABLE, "text/plain", b"starting".to_vec(), false);
    };
    let Some((id, path)) = split(request.uri()) else {
        return respond(StatusCode::BAD_REQUEST, "text/plain", b"bad extension URL".to_vec(), false);
    };
    let Ok(reg) = state.registry.read() else {
        return respond(StatusCode::INTERNAL_SERVER_ERROR, "text/plain", vec![], false);
    };
    match reg.read_file(&id, &path) {
        Ok((bytes, mime)) if mime.starts_with("text/html") => respond(StatusCode::OK, mime, alst_ext::page::with_theme(&bytes, THEME), true),
        Ok((bytes, mime)) => respond(StatusCode::OK, mime, bytes, false),
        Err(e) => respond(StatusCode::NOT_FOUND, "text/plain", e.to_string().into_bytes(), false),
    }
}
