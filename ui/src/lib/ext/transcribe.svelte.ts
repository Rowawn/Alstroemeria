// Transcription jobs (SPEC §18.3): which audio files are being transcribed, their progress, and writing the result.

import { api } from "../api";
import type { ExtensionHost } from "./host";
import type { ExtInfo } from "./types";

export type TranscribeJob = {
  extId: string;
  extName: string;
  workId: string;
  mediaHash: string;
  job: number;
  fraction: number;
  message: string;
  cancelled: boolean;
};

/** Running jobs by media hash. */
export const jobs = $state<Record<string, TranscribeJob>>({});

let nextJob = 1;

/** Transcribers that can handle `language` among the active extensions. */
export function transcribersFor(active: ExtInfo[], language: string): { ext: ExtInfo; id: string; title: string }[] {
  return active.flatMap((ext) =>
    (ext.contributes.transcribers ?? [])
      .filter((t) => t.languages.includes("*") || t.languages.includes(language))
      .map((t) => ({ ext, id: t.id, title: t.title })),
  );
}

export function onProgress(extId: string, job: number, fraction: number, message: string) {
  const j = Object.values(jobs).find((x) => x.extId === extId && x.job === job);
  if (j) {
    j.fraction = fraction;
    j.message = message;
  }
}

/** Transcribe `mediaHash` with `ext`, write the result into the work and resolve with the new part ids. */
export async function transcribe(host: ExtensionHost, ext: ExtInfo, language: string, workId: string, mediaHash: string): Promise<string[]> {
  if (jobs[mediaHash]) throw new Error("this file is already being transcribed");
  const job = nextJob++;
  jobs[mediaHash] = { extId: ext.id, extName: ext.name, workId, mediaHash, job, fraction: 0, message: "Starting…", cancelled: false };
  try {
    const { cues } = await host.transcribe(ext, language, { job, mediaHash, language });
    if (jobs[mediaHash]?.cancelled) throw new Error("cancelled");
    if (!cues.length) throw new Error("no speech was found in this audio");
    return await api.setTranscript(workId, mediaHash, cues);
  } finally {
    delete jobs[mediaHash];
  }
}

export function cancel(host: ExtensionHost, mediaHash: string) {
  const j = jobs[mediaHash];
  if (!j) return;
  j.cancelled = true;
  j.message = "Cancelling…";
  host.cancelTranscribe(j.extId, j.job);
}
