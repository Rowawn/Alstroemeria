// Practice logic that needs no DOM (SPEC §18.7): dictation checking, minimal-pair rounds, statistics. Shared by the
// screen and the worker, and tested directly in Vitest.

/** Katakana → hiragana, so kana answers for kanji words (and katakana for hiragana) count. */
export const kata2hira = (s) => s.replace(/[ァ-ヶ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));

/** Case, width, kana type and punctuation ignored. */
export function normForm(s) {
  return kata2hira(String(s ?? "").normalize("NFKC").toLowerCase()).replace(/[\p{P}\p{S}\p{Z}\s]/gu, "");
}

/** Every form a token can be compared by: its normalised text and, where the tokenizer gives one, its reading. */
export function wordForms(tok) {
  const forms = new Set([normForm(tok.norm), normForm(tok.text)]);
  if (tok.reading) forms.add(normForm(tok.reading));
  forms.delete("");
  return forms;
}

const same = (a, b) => {
  for (const f of a) if (b.has(f)) return true;
  return false;
};

/**
 * Check what was typed against the cue text. Both are tokenized by the caller (the language's tokenizer); only words count.
 * Words are aligned in order (longest common subsequence); a word is right when its forms meet (normalised text or reading).
 * Returns the expected words flagged right/wrong, the typed words that matched nothing, and the accuracy (right / expected).
 */
export function checkDictation(expectedTokens, typedTokens) {
  const exp = expectedTokens.filter((t) => t.isWord).map((t) => ({ text: t.text, forms: wordForms(t) }));
  const got = typedTokens.filter((t) => t.isWord).map((t) => ({ text: t.text, forms: wordForms(t) }));
  const n = exp.length;
  const m = got.length;
  const dp = Array.from({ length: n + 1 }, () => new Array(m + 1).fill(0));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      dp[i][j] = same(exp[i].forms, got[j].forms) ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }
  const words = exp.map((w) => ({ text: w.text, ok: false }));
  const used = new Array(m).fill(false);
  for (let i = 0, j = 0; i < n && j < m; ) {
    if (same(exp[i].forms, got[j].forms) && dp[i][j] === dp[i + 1][j + 1] + 1) {
      words[i].ok = true;
      used[j] = true;
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) i++;
    else j++;
  }
  const right = words.filter((w) => w.ok).length;
  return { words, extra: got.filter((_, j) => !used[j]).map((w) => w.text), right, total: n, accuracy: n ? right / n : 0 };
}

/** Character diff for languages without spaces: `[{ch, type: "same" | "missing" | "extra"}]`, expected order. */
export function charDiff(expected, typed) {
  const a = [...normForm(expected)];
  const b = [...normForm(typed)];
  const dp = Array.from({ length: a.length + 1 }, () => new Array(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
  const out = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) (out.push({ ch: a[i], type: "same" }), i++, j++);
    else if (i < a.length && (j >= b.length || dp[i + 1][j] >= dp[i][j + 1])) (out.push({ ch: a[i], type: "missing" }), i++);
    else (out.push({ ch: b[j], type: "extra" }), j++);
  }
  return out;
}

export const pairKey = (setId, item) => `${setId}|${item.a}|${item.b}`;

/**
 * A round of minimal pairs: `n` items without repeats, weighted toward items missed before. `history[key] = {seen, missed}`.
 * Each item also gets `play`: which word is spoken ("a" or "b").
 */
export function buildRound(setId, items, history = {}, n = 20, rng = Math.random) {
  const pool = items.map((item) => {
    const h = history[pairKey(setId, item)];
    const weight = h && h.seen ? 1 + 4 * (h.missed / h.seen) : 1.5; // unseen items are a little likelier than ones always right
    return { item, weight };
  });
  const out = [];
  while (out.length < Math.min(n, items.length)) {
    const total = pool.reduce((s, p) => s + p.weight, 0);
    let r = rng() * total;
    let k = 0;
    while (k < pool.length - 1 && (r -= pool[k].weight) > 0) k++;
    const [{ item }] = pool.splice(k, 1);
    out.push({ ...item, play: rng() < 0.5 ? "a" : "b" });
  }
  return out;
}

/** The part of the history that `events` (own `pairs` events, any order) add up to. */
export function pairHistory(events) {
  const h = {};
  for (const e of events) {
    const p = e.payload;
    if (!p?.set || !p.item) continue;
    const key = `${p.set}|${p.item.a}|${p.item.b}`;
    const x = (h[key] ??= { seen: 0, missed: 0 });
    x.seen++;
    if (!p.correct) x.missed++;
  }
  return h;
}

const dayOf = (ts) => {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

/** Statistics for the Stats tab from the module's own events (`shadow`, `dictation`, `pairs`; types are `module.practice/...`). */
export function summarize(events) {
  const byDay = {};
  const shadow = [];
  const dictation = [];
  const pairs = {};
  for (const e of [...events].sort((a, b) => a.ts - b.ts)) {
    const type = e.type.split("/")[1];
    const p = e.payload ?? {};
    const day = dayOf(e.ts);
    byDay[day] = (byDay[day] ?? 0) + (Number(p.ms) || 0) / 60000;
    if (type === "shadow") shadow.push({ ts: e.ts, score: p.scores?.overall ?? 0, intonation: p.scores?.intonation ?? 0, rhythm: p.scores?.rhythm ?? 0 });
    else if (type === "dictation") dictation.push({ ts: e.ts, accuracy: p.accuracy ?? 0 });
    else if (type === "pairs") {
      const s = (pairs[p.set] ??= { seen: 0, correct: 0 });
      s.seen++;
      if (p.correct) s.correct++;
    }
  }
  return {
    minutesByDay: Object.entries(byDay).sort(([a], [b]) => a.localeCompare(b)).map(([day, minutes]) => ({ day, minutes: Math.round(minutes * 10) / 10 })),
    shadow,
    dictation,
    pairs: Object.entries(pairs).map(([set, s]) => ({ set, ...s, accuracy: s.seen ? s.correct / s.seen : 0 })),
  };
}

/** Which recordings of the same cue to delete so only the newest `keep` remain (`keep` 0 = none). Newest first in `list`.
 * `text`: the cue's part and place in its text, which stay when its times are corrected. */
export function recordingsToDelete(list, cueKey, keep, text) {
  const mine = list.filter(({ source: s }) => s?.cueKey === cueKey || (text && s?.partId === text.partId && s?.cue?.a === text.a));
  return mine.slice(keep).map((r) => r.id);
}
