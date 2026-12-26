// Panel SDK (MIT). Include in a panel page: <script type="module" src="./panel.js"></script>
//
// Panels run in a sandboxed <iframe> with no network. This script talks to the host with postMessage:
//   import { alst } from "./panel.js";
//   const stats = await alst.send({ type: "stats" });          // → extension's onPanelMessage(panelId, msg)
//   const terms = await alst.call("terms.get", { language, texts: ["hola"] });   // any permitted alst.* call
//   alst.on("refresh", () => ...);                             // the reader's data changed
//   alst.on("open", (payload) => ...);                          // a screen was opened with a payload (alst.ui.openScreen)
//   alst.on("language", (id) => ...);                           // screens: the language chosen in the app, now and on change
//   alst.on("visible", (yes) => ...);                           // screens: hidden ones may stay loaded; stop sound and recording
//   alst.on("quiet", (on) => ...);                              // screens: while on, no sound the learner didn't ask for
// The host also sends the app's theme, applied here as CSS variables on <html> (--bg, --fg, --accent, --role-*, ...).

let nextId = 1;
const pending = new Map();
const listeners = new Map();
let mediaBase = "";
const latest = new Map(); // payload of the latest event of each kind that late subscribers still need

window.addEventListener("message", (e) => {
  const m = e.data;
  if (!m || typeof m !== "object") return;
  if (m.type === "alst-result") {
    const p = pending.get(m.id);
    if (!p) return;
    pending.delete(m.id);
    m.error ? p.reject(new Error(m.error.message ?? "error")) : p.resolve(m.result);
  } else if (m.type === "alst-theme") {
    for (const [name, value] of Object.entries(m.cssVariables ?? {})) {
      document.documentElement.style.setProperty(name, String(value));
    }
    if (typeof m.mediaBase === "string") mediaBase = m.mediaBase;
    document.documentElement.dataset.alstTheme = "ready";
  } else if (m.type === "alst-event") {
    if (["open", "language", "visible", "quiet"].includes(m.name)) latest.set(m.name, m.payload);
    for (const cb of listeners.get(m.name) ?? []) cb(m.payload);
  }
});

function request(method, params) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    parent.postMessage({ type: "alst-call", id, method, params }, "*");
  });
}

export const alst = {
  /** Call a host API method by name without the `alst.` prefix, e.g. `call("storage.get", { key })`. */
  call: request,
  /** Send a message to the extension worker's `onPanelMessage` and get its reply. */
  send: (msg) => request("panel.message", msg),
  /** Subscribe to host notifications: `"refresh"`, `"open"`, `"language"`, `"visible"`, `"quiet"`. */
  on(name, cb) {
    if (!listeners.has(name)) listeners.set(name, new Set());
    listeners.get(name).add(cb);
    if (latest.has(name)) cb(latest.get(name));
  },
  /** The extension's own key/value store, synced; `.local` stays on this device. */
  storage: {
    get: (key) => request("storage.get", { key }),
    set: (key, value) => request("storage.set", { key, value }),
    delete: (key) => request("storage.delete", { key }),
    keys: () => request("storage.keys", {}),
    local: {
      get: (key) => request("storage.local.get", { key }),
      set: (key, value) => request("storage.local.set", { key, value }),
      delete: (key) => request("storage.local.delete", { key }),
      keys: () => request("storage.local.keys", {}),
    },
  },
  /** `alst.srs.<method>(params)` → host `srs.<method>` (needs srs:read / srs:write). */
  srs: new Proxy({}, { get: (_t, name) => (params) => request(`srs.${String(name)}`, params ?? {}) }),
  /** Pitch contours, comparison, recordings (SPEC §18.5): `alst.audio.contour(source)`, `.compare({native, user})`, `.recordings.list()`. */
  audio: {
    contour: (source) => request("audio.contour", { source }),
    compare: (p) => request("audio.compare", p),
    duration: (media) => request("audio.duration", { media }),
    recordings: {
      list: () => request("audio.recordings.list", {}),
      delete: (id) => request("audio.recordings.delete", { id }),
      deleteAll: () => request("audio.recordings.deleteAll", {}),
      usage: () => request("audio.recordings.usage", {}),
    },
  },
  core: { tokenize: (language, text) => request("core.tokenize", { language, text }) },
  library: {
    works: (q) => request("library.works", q ?? {}),
    parts: (workId) => request("library.parts", { workId }),
    part: (id) => request("library.part", { id }),
  },
  tts: {
    voices: (language) => request("tts.voices", { language }),
    speak: (text, opts) => request("tts.speak", { text, ...opts }),
    stop: () => request("tts.stop", {}),
  },
  extensions: { contributions: (point, opts) => request("extensions.contributions", { point, ...opts }) },
  /** URL of a media-store file (`alstmedia:`), for images and audio in a screen. */
  mediaUrl: (hash) => `${mediaBase}/${hash}`,
  ui: {
    openTerm: (language, text) => request("ui.openTerm", { language, text }),
    toast: (message, opts) => request("ui.toast", { message, kind: opts?.kind }),
    copyText: (text) => request("ui.copyText", { text }),
    openScreen: (screenId, payload) => request("ui.openScreen", { screenId, payload }),
    pickFile: (accept) => request("ui.pickFile", { accept }),
    openPart: (partId, start) => request("ui.openPart", { partId, start }),
    record: (opts) => request("ui.record", opts ?? {}),
  },
  /** URL of a recording (`alst.audio.recordings.list()` ids) for an `<audio>` element. */
  recordingUrl: (id) => `${mediaBase}/rec/${id}`,
};

parent.postMessage({ type: "alst-ready" }, "*");
