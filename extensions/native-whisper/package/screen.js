// Whisper's part of Settings → Transcription: models (download, delete, choose), options, and a benchmark.
import { alst } from "./panel.js";

const app = document.getElementById("app");
const state = { s: null, error: "", bench: null, benchBusy: false };
const $ = (tag, props = {}, ...kids) => {
  const { on, ...rest } = props;
  const e = Object.assign(document.createElement(tag), rest);
  for (const [k, v] of Object.entries(on ?? {})) e.addEventListener(k, v);
  e.append(...kids.flat(Infinity).filter((k) => k != null && k !== false && k !== ""));
  return e;
};
const mb = (b) => `${Math.round(b / 1048576)} MB`;
const send = (msg) => alst.send(msg).catch((e) => { state.error = e.message; render(); });

async function refresh() {
  try { state.s = await alst.send({ type: "status" }); state.error = ""; } catch (e) { state.error = e.message; }
  render();
}

async function setSetting(key, value) {
  await send({ type: "setOption", key, value });
  state.s.settings = { ...state.s.settings, [key]: value };
  state.s.chosen = key === "model" && value !== "auto" ? value : state.s.chosen;
  render();
}

async function runBenchmark() {
  state.benchBusy = true; state.bench = null; state.error = ""; render();
  try {
    const works = await alst.call("library.works", { timed: true });
    const w = works?.[0];
    if (!w) throw new Error("Add an episode or a video with subtitles first: the benchmark needs a little speech.");
    const part = await alst.call("library.part", { id: w.firstPartId });
    state.bench = await alst.send({ type: "benchmark", hash: part.mediaHash, from: Math.max(0, (part.timing?.cues?.[0]?.start ?? 0)) });
  } catch (e) { state.error = e.message; }
  state.benchBusy = false; render();
}

function render() {
  const s = state.s;
  app.replaceChildren(...[
    $("h2", {}, "Whisper"),
    $("p", { className: "muted" }, "Speech to text on this device. Models are downloaded once; larger ones are slower and more accurate."),
    state.error && $("p", { className: "error" }, state.error),
    !s ? $("p", {}, "Loading…") : [
      ...s.models.filter((m) => !(s.android && m.desktopOnly)).map((m) => $("div", { className: "model" },
        $("span", { className: "name" }, m.id + (s.chosen === m.id ? " ✓" : "")),
        $("span", { className: "muted grow" }, `${mb(m.size)}${m.downloaded ? " · downloaded" : ""}`),
        m.download && !m.download.error ? [
          $("span", { className: "muted" }, m.download.message),
          $("progress", { max: 1, value: m.download.fraction }),
          $("button", { on: { click: () => send({ type: "cancelDownload", model: m.id }).then(refresh) } }, "Cancel"),
        ] : m.download?.error ? [
          $("span", { className: "error" }, m.download.error),
          $("button", { on: { click: () => send({ type: "download", model: m.id }).then(refresh) } }, "Retry"),
          $("button", { on: { click: () => send({ type: "dismiss", model: m.id }).then(refresh) } }, "Dismiss"),
        ] : m.downloaded ? [
          s.chosen !== m.id && $("button", { on: { click: () => setSetting("model", m.id) } }, "Use"),
          $("button", { on: { click: () => send({ type: "delete", model: m.id }).then(refresh) } }, "Delete"),
        ] : [$("button", { className: "primary", on: { click: () => send({ type: "download", model: m.id }).then(refresh) } }, "Download")],
      )),
      $("p", { className: "muted" }, `Space used: ${mb(s.usage)}.`),
      $("label", { className: "row" }, "Threads (0 = automatic)", $("input", { type: "number", min: 0, max: 16, value: s.settings.threads ?? 0, on: { change: (e) => setSetting("threads", Number(e.target.value)) } })),
      !s.android && $("label", { className: "row" }, $("input", { type: "checkbox", checked: s.settings.gpu !== false, on: { change: (e) => setSetting("gpu", e.target.checked) } }), "Use the GPU (Apple silicon only)"),
      $("label", { className: "row" }, $("input", { type: "checkbox", checked: s.settings.vad !== false, on: { change: (e) => setSetting("vad", e.target.checked) } }), "Skip silence and music (fewer made-up words)"),
      $("div", { className: "model" },
        $("span", { className: "grow" }, state.bench ? `About ${state.bench.minutesPerHour} minutes per hour of audio on this device (${s.chosen}).` : "Benchmark: transcribe 30 seconds of one of your episodes."),
        $("button", { disabled: state.benchBusy, on: { click: runBenchmark } }, state.benchBusy ? "Measuring…" : "Run benchmark"),
      ),
    ],
  ].flat(Infinity).filter((k) => k != null && k !== false && k !== ""));
}

alst.on("refresh", refresh);
refresh();
setInterval(() => { if (state.s?.models.some((m) => m.download && !m.download.error)) refresh(); }, 700);
