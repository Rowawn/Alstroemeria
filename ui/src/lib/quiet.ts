// Quiet and Review's sound (SPEC §3.2). While Quiet is on, the review screen is told so and is silent whatever is stored here. The
// stored mute is the review screen's own, on this device: `true` or `false` when the learner pressed its speaker, "unquiet" when they
// turned the sound on during Quiet. Quiet writes "quiet" there, so that it can take back its own mute and no other.
import { api } from "./api";

const KEY = "audio.muted";
export type Muted = boolean | "quiet" | "unquiet";

/** What Quiet writes when it is switched, or null to leave the mute alone. */
export function muteFor(quiet: boolean, now: Muted): Muted | null {
  if (quiet) return now === true || now === "quiet" ? null : "quiet";
  return now === "quiet" || now === "unquiet" ? false : null;
}

/** The mute of the extension behind Review. */
const read = async (extId: string) => ((await api.extCall(extId, "storage.local.get", { key: KEY })) as Muted | null) ?? false;

async function write(extId: string, quiet: boolean, now: Muted): Promise<Muted> {
  const value = muteFor(quiet, now);
  if (value === null) return now;
  await api.extCall(extId, "storage.local.set", { key: KEY, value });
  return value;
}

// One at a time, so that a slow switch can't finish after a later one.
let queue: Promise<unknown> = Promise.resolve();
let switched = 0;
function next<T>(run: () => Promise<T>): Promise<T> {
  const result = queue.then(run);
  queue = result.catch(() => {});
  return result;
}

/** Switch the mute along with Quiet; resolves with the mute after it, or null if Quiet was switched again meanwhile. */
export function applyQuiet(extId: string, quiet: boolean): Promise<Muted | null> {
  const turn = ++switched;
  return next(async () => (turn === switched ? write(extId, quiet, await read(extId)) : null));
}

/** Bring the mute in line with Quiet; resolves with it. If the learner has turned the sound on in Review during Quiet, `end` is called. */
export function checkQuiet(extId: string, quiet: () => boolean, end: () => void): Promise<Muted> {
  return next(async () => {
    const turn = switched;
    const now = await read(extId);
    if (turn !== switched) return now; // switched meanwhile: that one is next
    if (quiet() && now === "unquiet") {
      end();
      return now;
    }
    return write(extId, quiet(), now);
  });
}
