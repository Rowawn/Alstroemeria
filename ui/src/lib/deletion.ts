// The words of the confirmation before a library item is deleted (SPEC §4.5).
import type { WorkDeletion } from "./api";

export function size(bytes: number): string {
  if (bytes < 1e6) return `${Math.max(1, Math.round(bytes / 1e3))} KB`;
  return bytes < 1e9 ? `${Math.round(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
}

export function whatGoes(d: WorkDeletion): { goes: string; stays: string } {
  const text = d.parts > 1 ? `the text (${d.parts} parts)` : "the text";
  const kind = d.media.some((m) => m.mime.startsWith("video/")) ? "video" : "audio";
  const file = d.media.length ? ` and the ${kind} (${size(d.media.reduce((n, m) => n + m.size, 0))})` : "";
  const kept = d.mediaKept ? ". Its recording also stays, because a card or another item uses it" : "";
  return { goes: text + file, stays: `your words, cards, reviews and reading history${kept}` };
}
