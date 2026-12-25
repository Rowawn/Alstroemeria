// Whisper transcriber (SPEC §18.6): the JS side of the native extension. The library does the heavy work; this worker picks the
// model, downloads models (pinned sha256), and serves the settings screen.

/** ggml models from the whisper.cpp model repository, pinned by size and sha256 (MIT). */
export const MODELS = {
  tiny: { file: "ggml-tiny-q5_1.bin", size: 32152673, sha256: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7", desktopOnly: false },
  base: { file: "ggml-base-q5_1.bin", size: 59707625, sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898", desktopOnly: false },
  small: { file: "ggml-small-q5_1.bin", size: 190085487, sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb", desktopOnly: false },
  medium: { file: "ggml-medium-q5_0.bin", size: 539212467, sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f", desktopOnly: true },
};
const BASE = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";
const VAD_FILE = "ggml-silero-v5.1.2.bin";
const isAndroid = typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);

/** The model a setting resolves to on this device. */
export function chosenModel(setting) {
  if (setting && setting !== "auto" && MODELS[setting] && !(isAndroid && MODELS[setting].desktopOnly)) return setting;
  return isAndroid ? "base" : "small";
}

// Downloads and transcriptions in flight (the settings screen polls `status`).
const downloads = new Map(); // model -> { fraction, message, error?, job }
const running = new Map(); // host job -> native job

const DEFAULTS = { model: "auto", threads: 0, gpu: true, vad: true };

/** Options live in the extension's storage and are changed on its settings screen. */
async function options() {
  return { ...DEFAULTS, ...((await alst.storage.get("options")) ?? {}) };
}

async function files() {
  return new Map((await alst.files.list()).map((f) => [f.name, f.bytes]));
}

async function status() {
  const have = await files();
  const settings = await options();
  const usage = (await alst.files.usage()).bytes;
  return {
    android: isAndroid,
    chosen: chosenModel(settings.model),
    settings,
    usage,
    models: Object.entries(MODELS).map(([id, m]) => ({
      id, size: m.size, desktopOnly: m.desktopOnly,
      downloaded: have.get(m.file) === m.size,
      download: downloads.has(id) ? { ...downloads.get(id) } : null,
    })),
  };
}

function startDownload(id) {
  const m = MODELS[id];
  if (!m || downloads.get(id)?.job !== undefined && !downloads.get(id).error) return;
  const state = { fraction: 0, message: "Starting…", error: null, job: undefined };
  downloads.set(id, state);
  const p = alst.files.download(BASE + m.file, m.file, {
    sha256: m.sha256, size: m.size,
    onProgress: (f, msg) => { state.fraction = f; state.message = msg; },
  });
  state.job = p.job;
  p.then(() => downloads.delete(id), (e) => { state.error = String(e.message ?? e); state.job = undefined; });
}

export default {
  async onPanelMessage(_panel, msg) {
    switch (msg?.type) {
      case "status": return status();
      case "download": startDownload(msg.model); return null;
      case "cancelDownload": { const d = downloads.get(msg.model); if (d?.job !== undefined) await alst.native.cancel(d.job); downloads.delete(msg.model); return null; }
      case "dismiss": downloads.delete(msg.model); return null;
      case "delete": { const m = MODELS[msg.model]; if (m) await alst.files.delete(m.file); return null; }
      case "setOption": {
        if (!(msg.key in DEFAULTS)) throw new Error(`unknown option ${msg.key}`);
        await alst.storage.set("options", { ...(await options()), [msg.key]: msg.value });
        return null;
      }
      case "benchmark": return benchmark(msg);
      default: throw new Error(`unknown message ${msg?.type}`);
    }
  },

  async transcribe({ job, mediaHash, language, from, to }) {
    const s = await options();
    const id = chosenModel(s.model);
    const have = await files();
    if (have.get(MODELS[id].file) !== MODELS[id].size) {
      throw new Error(`The ${id} model is not downloaded. Download it under Settings → Transcription first.`);
    }
    const call = alst.native.call(
      "transcribe",
      { hash: mediaHash, language, model: MODELS[id].file, vadModel: s.vad === false ? "" : VAD_FILE, threads: Number(s.threads) || 0, gpu: s.gpu !== false, from, to },
      { onProgress: (f, msg) => alst.progress(job, f, msg) },
    );
    running.set(job, call.job);
    try {
      return await call;
    } catch (e) {
      throw new Error(String(e.message ?? e).replace(/^cancelled: stopped$/, "cancelled"));
    } finally {
      running.delete(job);
    }
  },

  async cancelTranscribe({ job }) {
    const n = running.get(job);
    if (n !== undefined) await alst.native.cancel(n);
  },
};

async function benchmark({ hash, from }) {
  const s = await options();
  const id = chosenModel(s.model);
  const have = await files();
  if (have.get(MODELS[id].file) !== MODELS[id].size) throw new Error(`Download the ${id} model first.`);
  return alst.native.call("benchmark", { hash, from: from ?? 0, model: MODELS[id].file, vadModel: s.vad === false ? "" : VAD_FILE, threads: Number(s.threads) || 0, gpu: s.gpu !== false });
}
