import type { IconName } from "./Icon.svelte";

type Kind = { name: string; many: string; colour: string; icon: IconName };
/** What each kind of work (SPEC §4.2) is called, and its colour and icon. A filter lists them in this order. */
export const KINDS: Record<string, Kind> = {
  epub: { name: "Book", many: "Books", colour: "teal", icon: "book" },
  article: { name: "Article", many: "Articles", colour: "indigo", icon: "article" },
  text: { name: "Text", many: "Texts", colour: "indigo", icon: "article" },
  audio: { name: "Audio", many: "Audio", colour: "ochre", icon: "podcast" },
  video: { name: "Video", many: "Videos", colour: "plum", icon: "video" },
  /** Only the words of a video or recording: nothing to play. */
  subtitle: { name: "Subtitles", many: "Subtitles", colour: "plum", icon: "article" },
  lyrics: { name: "Song", many: "Songs", colour: "ochre", icon: "podcast" },
};
/** Packs call two of them differently (SPEC §10.2). */
const IN_PACKS: Record<string, Kind> = { book: KINDS.epub, podcast: { ...KINDS.audio, name: "Podcast" } };
export const kindOf = (kind: string): Kind => KINDS[kind] ?? IN_PACKS[kind] ?? KINDS.text;
