// Quiet and Review's sound (SPEC §3.2). The review screen keeps its mute in its own storage on this device: `true` or `false`
// when the learner pressed its speaker. Quiet writes "quiet" there, so that it can take back its own mute and no other.
import { api } from "./api";

const KEY = "audio.muted";
export type Muted = boolean | "quiet";

/** What Quiet writes when it is switched, or null to leave the mute alone. */
export function muteFor(quiet: boolean, now: Muted): Muted | null {
  if (quiet) return now ? null : "quiet";
  return now === "quiet" ? false : null;
}

/** The mute of the extension behind Review. `null`: never set. */
export const readMuted = (extId: string) => api.extCall(extId, "storage.local.get", { key: KEY }) as Promise<Muted | null>;

/** Switch the mute along with Quiet; resolves with the mute after it. */
export async function applyQuiet(extId: string, quiet: boolean): Promise<Muted> {
  const now = (await readMuted(extId)) ?? false;
  const value = muteFor(quiet, now);
  if (value === null) return now;
  await api.extCall(extId, "storage.local.set", { key: KEY, value });
  return value;
}
