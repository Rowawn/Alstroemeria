// The SPA behind the module's "Practice" tab (SPEC §18.7): shadowing, dictation, minimal pairs, stats, settings.
// It talks to the host only through panel.js.
import { alst } from "./panel.js";
import { buildRound, charDiff, checkDictation, pairHistory, pairKey, recordingsToDelete, summarize } from "./lib.js";
import { createPlayer } from "./player.js";

const app = document.getElementById("app");
const SPACELESS = ["ja", "zh", "th", "lo", "km", "my"];
const DEFAULTS = { mode: "listen", speed: 1, autoAdvance: false, keep: 3 };

const $ = (tag, props = {}, ...kids) => {
  const { on, ...rest } = props;
  const e = Object.assign(document.createElement(tag), rest);
  for (const [k, v] of Object.entries(on ?? {})) e.addEventListener(k, v);
  e.append(...kids.flat(Infinity).filter((k) => k != null && k !== false && k !== ""));
  return e;
};
const clock = (ms) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;
const mb = (b) => `${(b / 1048576).toFixed(1)} MB`;

const state = {
  view: "practice", activity: "shadow", error: "", notice: "",
  options: { ...DEFAULTS },
  works: null, appLanguage: "", language: "", work: null, parts: [], part: null, cueIx: 0,
  quiet: true, // until told otherwise
  shadow: { phase: "idle", rec: null, result: null, msg: "" },
  dictation: { typed: "", replays: 0, result: null, startedAt: 0 },
  pairs: { sets: null, set: null, round: null, ix: 0, answered: null, heard: false, results: [], voiceMissing: false },
  stats: null, recordings: null,
};

const fail = (e) => { state.error = e?.message ?? String(e); render(); };
const guard = (fn) => async (...a) => { try { state.error = ""; await fn(...a); } catch (e) { fail(e); } };

// ---- data ------------------------------------------------------------------------------------------

async function loadOptions() {
  state.options = { ...DEFAULTS, ...((await alst.call("storage.get", { key: "options" })) ?? {}) };
}
const saveOptions = () => alst.call("storage.set", { key: "options", value: state.options });

async function loadWorks() {
  state.works = await alst.library.works({ timed: true });
  const langs = [...new Set(state.works.map((w) => w.language))];
  if (!langs.includes(state.language)) state.language = state.appLanguage || (langs[0] ?? "");
}

/** Material and drills follow the language chosen in the app. */
function setLanguage(id) {
  if (id === state.language) return;
  forgetRecording();
  silence();
  state.shadow = { phase: "idle", rec: null, result: null, msg: "" };
  Object.assign(state, { language: id, work: null, parts: [], part: null, cueIx: 0, error: "" });
  Object.assign(state.pairs, { sets: null, set: null, round: null, ix: 0, answered: null, results: [], voiceMissing: false });
}

async function openWork(workId, partId) {
  state.work = state.works.find((w) => w.id === workId) ?? null;
  state.language = state.work?.language ?? state.language;
  state.parts = state.work ? (await alst.library.parts(workId)).filter((p) => p.timed) : [];
  if (state.work) await openPart(partId ?? state.parts[0]?.id);
}

async function openPart(partId) {
  forgetRecording();
  silence();
  state.part = partId ? await alst.library.part(partId) : null;
  state.cueIx = 0;
  state.shadow = { phase: "idle", rec: null, result: null, msg: "" };
  state.dictation = { typed: "", replays: 0, result: null, startedAt: Date.now() };
}

const cues = () => state.part?.timing?.cues ?? [];
const cue = () => cues()[state.cueIx];
const cueText = (c = cue()) => (c ? state.part.text.slice(c.a, c.b) : "");
const cueKey = (c = cue()) => `${state.part.id}:${c.start}`;

/** With "keep none", the recording of the cue being left is deleted. */
function forgetRecording() {
  const rec = state.shadow.rec;
  if (rec && state.options.keep === 0) alst.audio.recordings.delete(rec.recordingId).catch(() => {});
}

function gotoCue(ix) {
  forgetRecording();
  const n = cues().length;
  state.cueIx = Math.max(0, Math.min(n - 1, ix));
  state.shadow = { phase: "idle", rec: null, result: null, msg: "" };
  state.dictation = { typed: "", replays: 0, result: null, startedAt: Date.now() };
  silence();
  render();
}

// ---- audio -----------------------------------------------------------------------------------------

let visible = false; // the app says when this screen is in front
let visit = 0; // changes when the learner goes elsewhere, in this screen or in the app
const sound = createPlayer({
  media: document.getElementById("player"),
  speak: ({ text, language, rate }) => alst.tts.speak(text, { language, rate }),
  hush: () => void alst.tts.stop().catch(() => {}),
  mayPlay: () => visible && !document.hidden,
});

/** What was asked for no longer counts: nothing plays, and nothing that is still loading will. */
function silence() {
  visit++;
  sound.stop();
}
document.addEventListener("visibilitychange", () => { if (document.hidden) silence(); });
window.addEventListener("pagehide", silence);

const native = (rate = state.options.speed) => ({ url: alst.mediaUrl(state.part.mediaHash), from: Math.max(0, cue().start - 80), to: cue().end + 120, rate });
const own = (id) => ({ url: alst.recordingUrl(id) });

// ---- shadowing -------------------------------------------------------------------------------------

async function shadowRecord(alongside) {
  const c = cue();
  const key = cueKey(c);
  const dur = c.end - c.start;
  if (dur <= 0) { // the reader's "Starts now" can leave a line without a time of its own
    state.shadow = { phase: "idle", rec: null, result: null, msg: "This line has no time of its own in the audio. Take another one." };
    return render();
  }
  const { work, part } = state;
  const language = state.language;
  // Another cue, part or language, or leaving while it records, puts something else in `state.shadow`: this try is then dropped.
  let mine = (state.shadow = { phase: "recording", rec: null, result: null, msg: "" });
  const next = (shadow) => { if (state.shadow === mine) mine = state.shadow = shadow; };
  render();
  const started = Date.now();
  const recording = alst.ui.record({ maxMs: Math.min(60000, dur * 2 + 3000), source: { workId: work.id, partId: part.id, cueKey: key, cue: { start: c.start, end: c.end, a: c.a } } });
  if (alongside) void sound.run([{ wait: 350 }, native()]);
  let rec;
  try {
    rec = await recording;
  } catch (e) {
    if (state.shadow !== mine) return;
    sound.stop();
    next({ phase: "idle", rec: null, result: null, msg: "" });
    throw e;
  }
  if (state.shadow !== mine) return void alst.audio.recordings.delete(rec.recordingId).catch(() => {});
  sound.stop();
  const used = Date.now() - started;
  next({ phase: "analysing", rec, result: null, msg: "" });
  render();
  const result = await alst.audio.compare({ native: { media: part.mediaHash, from: c.start, to: c.end }, user: { recording: rec.recordingId } });
  next({ phase: "done", rec, result, msg: result ? "" : "No speech was heard in one of the recordings. Try again a little closer to the microphone." });
  if (result) {
    await alst.call("events.emit", { type: "shadow", payload: { workId: work.id, partId: part.id, cue: { start: c.start, end: c.end }, scores: { intonation: result.intonation, rhythm: result.rhythm, overall: result.overall }, ms: used }, language });
  }
  // Keep the newest few recordings of this cue.
  const list = await alst.audio.recordings.list();
  // "None" still keeps the one just made, until the user leaves the cue (see `forgetRecording`).
  for (const id of recordingsToDelete(list, key, Math.max(1, state.options.keep), { partId: part.id, a: c.a })) await alst.audio.recordings.delete(id);
  render();
  if (result && state.options.autoAdvance) setTimeout(() => { if (state.shadow === mine && state.cueIx < cues().length - 1) gotoCue(state.cueIx + 1); }, 1500);
}

function drawChart(canvas, r) {
  const ctx = canvas.getContext("2d");
  const W = (canvas.width = canvas.clientWidth * devicePixelRatio);
  const H = (canvas.height = canvas.clientHeight * devicePixelRatio);
  ctx.clearRect(0, 0, W, H);
  const css = getComputedStyle(document.documentElement);
  const fg = css.getPropertyValue("--fg").trim() || "#222";
  const accent = css.getPropertyValue("--accent").trim() || "#3b6fd4";
  const n = r.native.length;
  const vals = [...r.native, ...r.user].filter((v) => v != null);
  const lo = Math.min(-2, ...vals) - 1;
  const hi = Math.max(2, ...vals) + 1;
  const x = (i) => (i / Math.max(1, n - 1)) * (W - 8) + 4;
  const y = (v) => H - 4 - ((v - lo) / (hi - lo)) * (H - 8);
  // Level as a faint band behind the lines.
  const peak = Math.max(...r.nativeDb);
  ctx.fillStyle = accent + "22";
  ctx.beginPath();
  ctx.moveTo(x(0), H);
  r.nativeDb.forEach((d, i) => ctx.lineTo(x(i), H - Math.max(0, 1 + (d - peak) / 50) * H * 0.35));
  ctx.lineTo(x(n - 1), H);
  ctx.fill();
  const line = (arr, color, dash) => {
    ctx.strokeStyle = color;
    ctx.lineWidth = 2 * devicePixelRatio;
    ctx.setLineDash(dash.map((d) => d * devicePixelRatio));
    ctx.beginPath();
    let pen = false;
    arr.forEach((v, i) => {
      if (v == null) { pen = false; return; }
      pen ? ctx.lineTo(x(i), y(v)) : ctx.moveTo(x(i), y(v));
      pen = true;
    });
    ctx.stroke();
  };
  line(r.native, accent, []);
  line(r.user, fg, [6, 4]);
}

function shadowView() {
  const c = cue();
  const s = state.shadow;
  const o = state.options;
  const r = s.result;
  const canvas = r && $("canvas", { className: "chart", "aria-label": "Pitch contours: original solid, yours dashed" });
  if (canvas) queueMicrotask(() => drawChart(canvas, r));
  return [
    $("p", { className: "cue" }, cueText(c)),
    $("p", { className: "muted" }, o.mode === "along" ? "Speak along: recording starts with the audio. Headphones help." : "Listen, then repeat: play the cue, then record yourself."),
    $("div", { className: "row" },
      $("button", { on: { click: guard(() => sound.run([native()])) } }, "▶ Play"),
      $("button", { className: "primary", disabled: s.phase === "recording" || s.phase === "analysing", on: { click: guard(() => shadowRecord(o.mode === "along")) } }, o.mode === "along" ? "● Play and record" : "● Record"),
      s.rec && $("button", { on: { click: guard(() => sound.run([own(s.rec.recordingId)])) } }, "▶ Yours"),
      s.rec && $("button", { on: { click: guard(() => sound.run([native(), own(s.rec.recordingId)])) } }, "▶ Both"),
    ),
    s.phase === "analysing" && $("p", { className: "muted" }, "Comparing…"),
    s.msg && $("p", { className: "muted" }, s.msg),
    r && [
      $("div", { className: "scores" },
        ...[["Intonation", r.intonation], ["Rhythm", r.rhythm], ["Overall", r.overall]].map(([name, v]) => $("div", {}, $("b", {}, String(v)), $("small", {}, name))),
      ),
      canvas,
      $("p", { className: "muted small" }, "Solid line: the original. Dashed: you. The shaded band is loudness. Scores are a practice guide, not a pronunciation grade."),
    ],
  ];
}

// ---- dictation -------------------------------------------------------------------------------------

async function dictationCheck() {
  const c = cue();
  const [exp, got] = await Promise.all([alst.core.tokenize(state.language, cueText(c)), alst.core.tokenize(state.language, state.dictation.typed)]);
  const result = checkDictation(exp, got);
  if (SPACELESS.includes(state.language)) result.chars = charDiff(cueText(c), state.dictation.typed);
  state.dictation.result = result;
  render();
  await alst.call("events.emit", {
    type: "dictation",
    payload: { workId: state.work.id, partId: state.part.id, cue: { start: c.start, end: c.end }, accuracy: Math.round(result.accuracy * 1000) / 1000, replays: state.dictation.replays, ms: Date.now() - state.dictation.startedAt },
    language: state.language,
  });
}

function dictationView() {
  const d = state.dictation;
  const r = d.result;
  return [
    $("p", { className: "muted" }, "Listen, type what you hear, then check. Punctuation, case and width are ignored."),
    $("div", { className: "row" },
      $("button", { className: "primary", on: { click: guard(async () => { d.replays++; render(); await sound.run([native()]); }) } }, `▶ Play${d.replays ? ` (played ${d.replays}×)` : ""}`),
      $("button", { on: { click: guard(() => sound.run([native(0.75)])) } }, "▶ Slower"),
    ),
    $("textarea", { rows: 3, value: d.typed, disabled: !!r, placeholder: "Type what you heard", lang: state.language, autofocus: true, on: { input: (e) => { d.typed = e.target.value; }, keydown: (e) => { if (e.key === "Enter" && !e.shiftKey && !r) { e.preventDefault(); guard(dictationCheck)(); } } } }),
    !r ? $("button", { className: "primary", disabled: !d.typed.trim(), on: { click: guard(dictationCheck) } }, "Check") : [
      $("p", { className: "score" }, `${r.right} of ${r.total} words right (${Math.round(r.accuracy * 100)}%)`),
      $("p", { className: "cue" }, ...r.words.map((w) => $("span", { className: w.ok ? "ok" : "bad" }, w.text, " "))),
      r.extra.length ? $("p", { className: "muted" }, "Not in the cue: ", ...r.extra.map((w) => $("s", {}, w, " "))) : null,
      r.chars && $("p", { className: "cue small" }, ...r.chars.map((c) => $("span", { className: c.type === "same" ? "ok" : c.type === "missing" ? "bad" : "extra" }, c.ch))),
      $("button", { on: { click: () => { d.typed = ""; d.result = null; d.replays = 0; d.startedAt = Date.now(); render(); } } }, "Try again"),
    ],
  ];
}

// ---- minimal pairs ---------------------------------------------------------------------------------

async function loadPairs() {
  const p = state.pairs;
  const res = await alst.send({ type: "pairs", language: state.language });
  p.sets = (res.sets ?? []).filter((s) => !s.needsAudio || s.items.some((i) => i.audioA || i.audioB));
  p.set = null;
  p.round = null;
}

async function startRound(set) {
  const p = state.pairs;
  const mine = visit;
  const events = await alst.call("events.query", { type: "module.practice/pairs", limit: 1000 });
  p.set = set;
  p.round = buildRound(set.id, set.items, pairHistory(events));
  p.ix = 0;
  p.answered = null;
  p.results = [];
  p.voiceMissing = false;
  await showWord(mine);
}

/** A new word speaks by itself, but not during Quiet, nor when the learner has gone elsewhere since. */
async function showWord(mine = visit) {
  state.pairs.heard = !state.quiet && mine === visit;
  render();
  if (state.pairs.heard) await speakPair();
}

async function speakWords(...which) {
  const p = state.pairs;
  const item = p.round[p.ix];
  const steps = which.map((w) => {
    const audio = w === "a" ? item.audioA : item.audioB;
    return audio ? { url: p.set.baseUrl + audio } : { text: item[w], language: state.language, rate: 0.9 };
  });
  try {
    await sound.run(steps);
  } catch (e) {
    p.voiceMissing = true;
    render();
    throw e;
  }
}

const speakPair = guard(async () => {
  const p = state.pairs;
  if (!p.heard) {
    p.heard = true;
    render();
  }
  await speakWords(p.round[p.ix].play);
});

const answer = guard(async (choice) => {
  const p = state.pairs;
  const item = p.round[p.ix];
  if (p.answered || !p.heard) return;
  const correct = choice === item.play;
  p.answered = { choice, correct };
  p.results.push(correct);
  render();
  await alst.call("events.emit", { type: "pairs", payload: { language: state.language, set: p.set.id, item: { a: item.a, b: item.b }, played: item.play, chosen: choice, correct, ms: 4000 }, language: state.language });
});

function pairsView() {
  const p = state.pairs;
  if (!p.sets) return [$("p", { className: "muted" }, "Loading…")];
  if (!p.sets.length) return [$("p", { className: "muted" }, `No minimal-pair sets for this language yet. Language extensions contribute them (contributes.minimalPairs).`)];
  if (!p.round) {
    return [
      $("p", { className: "muted" }, "A round is up to 20 words. One of each pair is played; pick which one you heard."),
      ...p.sets.map((s) => $("div", { className: "set" }, $("div", { className: "grow" }, $("b", {}, s.title), $("div", { className: "muted small" }, `${s.description ?? ""} (${s.items.length} pairs)`)), $("button", { className: "primary", on: { click: guard(() => startRound(s)) } }, "Start"))),
    ];
  }
  if (p.ix >= p.round.length) {
    const right = p.results.filter(Boolean).length;
    return [
      $("p", { className: "score" }, `${right} of ${p.round.length} right`),
      $("div", { className: "row" }, $("button", { className: "primary", on: { click: guard(() => startRound(p.set)) } }, "Another round"), $("button", { on: { click: () => { p.round = null; render(); } } }, "Back to sets")),
    ];
  }
  const item = p.round[p.ix];
  const a = p.answered;
  const choiceBtn = (which) => {
    const word = item[which];
    const gloss = item[which === "a" ? "glossA" : "glossB"];
    const cls = !a ? "" : which === item.play ? "right" : a.choice === which ? "wrong" : "";
    return $("button", { className: `choice ${cls}`, disabled: !!a || !p.heard, on: { click: () => answer(which) } }, $("span", { className: "word", lang: state.language }, word), a && gloss && $("small", {}, gloss));
  };
  return [
    $("p", { className: "muted" }, `${p.ix + 1} of ${p.round.length} · ${p.set.title}`),
    p.voiceMissing && $("p", { className: "error" }, "This device has no voice for this language. Add one: macOS Spoken Content, Windows speech language packs, Android Settings → Speech services → language data."),
    !p.heard && $("p", { className: "muted" }, state.quiet ? "Quiet is on: words don't play by themselves. Press Play to hear this one." : "Press Play to hear the word."),
    $("div", { className: "row" }, $("button", { className: p.heard ? "" : "primary", on: { click: speakPair } }, p.heard ? "▶ Play again" : "▶ Play")),
    $("div", { className: "choices" }, choiceBtn("a"), choiceBtn("b")),
    a && [
      $("p", { className: a.correct ? "ok" : "bad" }, a.correct ? "Correct" : `It was ${item[item.play]}`),
      $("div", { className: "row" },
        $("button", { on: { click: guard(() => speakWords("a", "b")) } }, "▶ Hear both"),
        $("button", { className: "primary", on: { click: () => { p.ix++; p.answered = null; p.ix < p.round.length ? showWord() : render(); } } }, p.ix + 1 < p.round.length ? "Next" : "Finish"),
      ),
    ],
  ];
}

// ---- stats, settings -------------------------------------------------------------------------------

async function loadStats() {
  const types = ["shadow", "dictation", "pairs"];
  const all = (await Promise.all(types.map((t) => alst.call("events.query", { type: `module.practice/${t}`, limit: 1000 })))).flat();
  state.stats = summarize(all);
}

function bars(values, label) {
  const max = Math.max(1, ...values.map((v) => v.value));
  return $("div", { className: "bars", role: "img", "aria-label": label }, ...values.slice(-30).map((v) => $("div", { title: v.title, style: `height: ${Math.max(2, (v.value / max) * 100)}%` })));
}

function statsView() {
  const s = state.stats;
  if (!s) return [$("p", { className: "muted" }, "Loading…")];
  if (!s.minutesByDay.length) return [$("p", { className: "muted" }, "Nothing practised yet. Your results show up here.")];
  const avg = (a, k) => (a.length ? Math.round(a.reduce((t, x) => t + x[k], 0) / a.length) : null);
  return [
    $("h3", {}, "Minutes practised"),
    bars(s.minutesByDay.map((d) => ({ value: d.minutes, title: `${d.day}: ${d.minutes} min` })), "Minutes practised per day"),
    $("h3", {}, "Shadowing"),
    s.shadow.length ? [bars(s.shadow.map((x) => ({ value: x.score, title: `${new Date(x.ts).toLocaleDateString()}: ${x.score}` })), "Shadowing scores over time"), $("p", { className: "muted" }, `${s.shadow.length} tries · average ${avg(s.shadow, "score")} (intonation ${avg(s.shadow, "intonation")}, rhythm ${avg(s.shadow, "rhythm")})`)] : $("p", { className: "muted" }, "No shadowing yet."),
    $("h3", {}, "Dictation"),
    s.dictation.length ? [bars(s.dictation.map((x) => ({ value: x.accuracy * 100, title: `${new Date(x.ts).toLocaleDateString()}: ${Math.round(x.accuracy * 100)}%` })), "Dictation accuracy over time"), $("p", { className: "muted" }, `${s.dictation.length} cues · average ${Math.round((s.dictation.reduce((t, x) => t + x.accuracy, 0) / s.dictation.length) * 100)}%`)] : $("p", { className: "muted" }, "No dictation yet."),
    $("h3", {}, "Minimal pairs"),
    s.pairs.length ? $("table", {}, ...s.pairs.map((p) => $("tr", {}, $("td", {}, p.set), $("td", { className: "n" }, `${p.correct}/${p.seen}`), $("td", { className: "n" }, `${Math.round(p.accuracy * 100)}%`)))) : $("p", { className: "muted" }, "No minimal pairs yet."),
  ];
}

async function loadRecordings() {
  state.recordings = await alst.audio.recordings.usage();
}

function settingsView() {
  const o = state.options;
  const set = (k, v) => { o[k] = v; saveOptions(); render(); };
  const r = state.recordings;
  return [
    $("label", {}, "Shadowing mode", $("select", { on: { change: (e) => set("mode", e.target.value) } }, $("option", { value: "listen", selected: o.mode === "listen" }, "Listen, then repeat"), $("option", { value: "along", selected: o.mode === "along" }, "Speak along (headphones advised)"))),
    $("label", {}, "Native speed", $("select", { on: { change: (e) => set("speed", Number(e.target.value)) } }, ...[0.75, 1].map((v) => $("option", { value: v, selected: o.speed === v }, `${v}×`)))),
    $("label", { className: "inline" }, $("input", { type: "checkbox", checked: o.autoAdvance, on: { change: (e) => set("autoAdvance", e.target.checked) } }), "Go to the next cue after a scored try"),
    $("label", {}, "Recordings to keep per cue", $("select", { on: { change: (e) => set("keep", Number(e.target.value)) } }, ...[[3, "The last 3"], [1, "The last one"], [0, "None after I leave the cue"]].map(([v, t]) => $("option", { value: v, selected: o.keep === v }, t)))),
    $("p", { className: "muted" }, "Recordings stay on this device. Only your scores sync."),
    $("div", { className: "row" },
      $("button", { disabled: !r?.count, on: { click: guard(async () => { await alst.audio.recordings.deleteAll(); await loadRecordings(); state.shadow.rec = null; render(); }) } }, "Delete all recordings"),
      $("span", { className: "muted" }, r ? `${r.count} recording${r.count === 1 ? "" : "s"}, ${mb(r.bytes)}` : ""),
    ),
  ];
}

// ---- practice screen -------------------------------------------------------------------------------

function pickerView(withMaterial = true) {
  const w = state.works ?? [];
  const mine = w.filter((x) => x.language === state.language);
  if (!state.works) return [$("p", { className: "muted" }, "Loading…")];
  if (!w.length) return [$("p", { className: "muted" }, "Shadowing and dictation need audio with timed text: add an episode, a video with subtitles, or a song with lyrics, or transcribe an audio file first.")];
  return [
    withMaterial && !mine.length && $("p", { className: "muted" }, "Nothing in this language has audio with timed text yet: add an episode, a video with subtitles, or a song with lyrics, or transcribe an audio file first."),
    withMaterial && mine.length > 0 && $("label", {}, "Material", $("select", { on: { change: guard(async (e) => { if (e.target.value) { await openWork(e.target.value); render(); } }) } }, $("option", { value: "" }, "Choose…"), ...mine.map((x) => $("option", { value: x.id, selected: state.work?.id === x.id }, x.title)))),
    withMaterial && state.parts.length > 1 && $("label", {}, "Part", $("select", { on: { change: guard(async (e) => { await openPart(e.target.value); render(); }) } }, ...state.parts.map((p, i) => $("option", { value: p.id, selected: state.part?.id === p.id }, p.title ?? `Part ${i + 1}`)))),
  ];
}

function cueNav() {
  const n = cues().length;
  return $("div", { className: "row cuenav" },
    $("button", { disabled: state.cueIx === 0, "aria-label": "Previous cue", on: { click: () => gotoCue(state.cueIx - 1) } }, "‹"),
    $("span", { className: "grow center" }, `Cue ${state.cueIx + 1} of ${n} · ${clock(cue().start)}`),
    $("button", { disabled: state.cueIx >= n - 1, "aria-label": "Next cue", on: { click: () => gotoCue(state.cueIx + 1) } }, "›"),
    $("button", { on: { click: () => alst.ui.openPart(state.part.id, cue().start) } }, "Open in reader"),
  );
}

function practiceView() {
  const tabs = [["shadow", "Shadowing"], ["dictation", "Dictation"], ["pairs", "Minimal pairs"]];
  const needsMaterial = state.activity !== "pairs";
  return [
    $("div", { className: "row tabs" }, ...tabs.map(([id, t]) => $("button", { className: state.activity === id ? "on" : "", on: { click: guard(async () => { silence(); state.activity = id; if (id === "pairs" && !state.pairs.sets) await loadPairs(); render(); }) } }, t))),
    pickerView(needsMaterial),
    needsMaterial && state.part && cues().length ? [cueNav(), state.activity === "shadow" ? shadowView() : dictationView()] : null,
    state.activity === "pairs" ? pairsView() : null,
    needsMaterial && state.work && !cues().length ? $("p", { className: "muted" }, "This part has no timed cues.") : null,
  ];
}

function nav() {
  const tabs = [["practice", "Practice"], ["stats", "Stats"], ["settings", "Settings"]];
  return $("nav", {}, ...tabs.map(([id, t]) => $("button", { className: state.view === id ? "on" : "", on: { click: guard(async () => { state.view = id; silence(); if (id === "stats") await loadStats(); if (id === "settings") await loadRecordings(); render(); }) } }, t)));
}

function render() {
  const view = state.view === "practice" ? practiceView() : state.view === "stats" ? statsView() : settingsView();
  app.replaceChildren(...[nav(), state.error && $("p", { className: "error" }, state.error), state.notice && $("p", { className: "muted" }, state.notice), view].flat(Infinity).filter((k) => k != null && k !== false && k !== ""));
}

document.addEventListener("keydown", (e) => {
  if (state.view !== "practice" || e.target.matches("textarea, input, select")) return;
  if (state.activity === "pairs" && state.pairs.round && state.pairs.ix < state.pairs.round.length) {
    if (e.key === "1" || e.key === "ArrowLeft") answer("a");
    else if (e.key === "2" || e.key === "ArrowRight") answer("b");
    else if (e.key === " ") { e.preventDefault(); speakPair(); }
    return;
  }
  if (!state.part || !cue()) return;
  if (e.key === " ") { e.preventDefault(); guard(() => sound.run([native()]))(); }
  else if (e.key === "r" && state.activity === "shadow") guard(() => shadowRecord(state.options.mode === "along"))();
  else if (e.key === "ArrowRight") gotoCue(state.cueIx + 1);
  else if (e.key === "ArrowLeft") gotoCue(state.cueIx - 1);
});

// A cue action in the reader opens this screen at that cue.
alst.on("open", guard(async (p) => {
  if (!p) return;
  silence();
  await loadWorks();
  state.view = "practice";
  state.activity = p.mode === "dictation" ? "dictation" : "shadow";
  if (p.workId) {
    if (!state.works.some((w) => w.id === p.workId)) state.works.push({ id: p.workId, language: p.language, title: "This work", timedParts: 1 });
    await openWork(p.workId, p.partId);
    // The reader's cue and the stored one can differ by rounding: take the nearest start within a second, else the cue there.
    const want = Number(p.cue?.start);
    if (Number.isFinite(want)) {
      let best = cues().findIndex((c) => c.start === want && c.a === p.cue.a), gap = best < 0 ? 1000 : 0;
      cues().forEach((c, i) => { const d = Math.abs(c.start - want); if (d < gap) { gap = d; best = i; } });
      if (best < 0) best = cues().findLastIndex((c) => c.start <= want);
      if (best >= 0) state.cueIx = best;
    }
  }
  render();
}));

alst.on("language", guard(async (id) => {
  state.appLanguage = id;
  if (id === state.language) return;
  setLanguage(id);
  if (state.activity === "pairs") await loadPairs();
  render();
}));

// The app keeps this screen loaded when the learner goes elsewhere: it falls silent, and looks for new material on return.
alst.on("quiet", (on) => { state.quiet = on !== false; });
alst.on("visible", guard(async (yes) => {
  visible = yes === true;
  if (!visible) {
    silence();
    if (state.shadow.phase === "recording") { // the app ends the recording
      state.shadow = { phase: "idle", rec: null, result: null, msg: "" };
      render();
    }
  } else if (state.works) {
    await loadWorks();
    if (state.view === "practice" && !state.part) render();
  }
}));

(async () => {
  try {
    await loadOptions();
    await loadWorks();
  } catch (e) {
    state.error = e.message;
  }
  render();
})();
