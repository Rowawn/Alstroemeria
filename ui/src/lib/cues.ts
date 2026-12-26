// Cue lookup for the cue-synced reader (SPEC §8). `parts.timing` cues are sorted by start time.

export type Cue = { start: number; end: number; a: number; b: number };
export type Timing = { v: number; cues: Cue[] };

/** What "Starts now" did: how far the lines moved, how many, and how many before them have no time of their own any more. */
export type TimingChange = { byMs: number; moved: number; squeezed: number };

/** Index of the last cue that has started by `ms`, or -1 before the first one. */
export function cueAt(cues: Cue[], ms: number): number {
  let lo = 0;
  let hi = cues.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (cues[mid].start <= ms) {
      found = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return found;
}

/** The next (1) or previous (-1) cue to go to, passing those without a time of their own (SPEC §8.6); the same one at an end. */
export function stepCue(cues: Cue[], from: number, dir: number): number {
  for (let k = from + dir; k >= 0 && k < cues.length; k += dir) if (cues[k].end > cues[k].start) return k;
  return Math.min(cues.length - 1, Math.max(0, from));
}

/** For each cue, the indexes of the reader units that start inside it (units are in text order). */
export function groupUnits(units: { start: number }[], cues: Cue[]): number[][] {
  const groups: number[][] = cues.map(() => []);
  let k = 0;
  units.forEach((u, i) => {
    while (k + 1 < cues.length && cues[k + 1].a <= u.start) k++;
    if (cues.length && u.start >= cues[0].a) groups[k].push(i);
  });
  return groups;
}

export function clock(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(s / 60) % 60;
  const sec = String(s % 60).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

/** Where to jump when "repeat" ends a pass: the locked cue's start, or null to keep playing. */
export function repeatTarget(cues: Cue[], locked: number, ms: number): number | null {
  const c = cues[locked];
  return c && c.end > c.start && ms >= c.end - 40 ? c.start : null;
}

/** What "Starts now" did, in words. `here`: lines of the open part from the one pressed. */
export function movedMessage({ byMs, moved, squeezed }: TimingChange, here: number): string {
  if (!byMs) return "This line starts now already.";
  const tenths = Math.round(Math.abs(byMs) / 100);
  const [min, sec] = [Math.floor(tenths / 600), (tenths % 600) / 10];
  const far = !tenths ? "less than 0.1 s" : [min && `${min} min`, sec && `${sec} s`].filter(Boolean).join(" ");
  const what = moved === 1 ? "this line" : `this line and the ${moved - 1} after it`;
  const parts = moved > here ? ", in later parts too" : "";
  const lost = squeezed ? ` The ${squeezed === 1 ? "line before it is" : `${squeezed} lines before it are`} skipped now.` : "";
  return `Moved ${far} ${byMs > 0 ? "later" : "earlier"}: ${what}${parts}.${lost}`;
}
