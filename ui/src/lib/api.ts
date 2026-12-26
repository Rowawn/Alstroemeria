import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Timing, TimingChange } from "./cues";
import type { ExtInfo, ExtensionList, PackageInfo, ResolvedView, Token, UnitLike } from "./ext/types";

export type LookupUrl = { name: string; url: string };
export type Language = {
  id: string;
  name: string;
  rtl: boolean;
  lookupUrls: LookupUrl[];
  /** Words are keyed by lemma (SPEC §16.3). */
  lemmaKeys: boolean;
  /** Clicked text is looked up with `lookupScan` (SPEC §16.6). */
  scanLookup: boolean;
  /** No spaces between words. */
  spaceless: boolean;
  /** Languages form descriptions can be worded in, `[id, name]`, English first; empty if there is no choice (SPEC §7). */
  formWordings: [string, string][];
  formWording: string;
};
export type Work = {
  id: string;
  language: string;
  title: string;
  kind: string;
  author: string | null;
  sourceUrl: string | null;
  createdAt: number;
  partCount: number;
  /** Set for works imported from a content pack (SPEC §10). */
  packId: string | null;
  packItem: string | null;
  sourceLicense: string | null;
  attribution: string | null;
};
/** A place in a part, as the reader saves it (SPEC §4.6). `offset` is a UTF-16 offset in the part's text. */
export type Place = { partId: string; offset: number; mediaMs: number | null; finished: boolean };
/** Where the learner is in a work. */
export type ReadingPosition = Place & {
  workId: string;
  partTitle: string | null;
  /** The part's place among the work's parts, from 0. */
  partIndex: number;
  partCount: number;
  /** When the learner was last there (ms). */
  readAt: number;
  /** How much of the work's words lie before it, 0 to 1. */
  progress: number;
};
/** What deleting a work removes (SPEC §4.5). */
export type WorkDeletion = {
  title: string;
  parts: number;
  /** Media files that nothing else uses. */
  media: { id: string; mime: string; size: number; originalName: string | null }[];
  /** How many of its media files stay, because a card or another work uses them. */
  mediaKept: number;
};
export type PackStatus = "ready" | "needs-desktop" | "already-imported" | "license-warning";
export type PackPlanItem = {
  id: string;
  kind: string;
  title: string;
  tags: string[];
  how: string;
  domain: string | null;
  license: string | null;
  attribution: string | null;
  words: number | null;
  minutes: number | null;
  transcript: boolean | null;
  status: PackStatus;
  /** The user had it and deleted it. */
  deleted: boolean;
  checked: boolean;
};
export type SeedCounts = { new: number; fill: number; existing: number };
export type PackPlan = {
  id: string;
  title: string;
  language: string;
  topic: string | null;
  level: string | null;
  description: string | null;
  createdBy: string | null;
  createdAt: string | null;
  items: PackPlanItem[];
  vocabTotal: number;
  vocab: SeedCounts;
  languageInstalled: boolean;
};
export type PackOpened = { handle: string; plan: PackPlan };
export type PackProgress = {
  handle: string;
  itemId: string;
  index: number;
  total: number;
  state: "started" | "done" | "skipped" | "failed";
  error: string | null;
  workId: string | null;
};
export type PackReport = {
  imported: [string, string][];
  skipped: string[];
  failed: { itemId: string; error: string }[];
  vocab: SeedCounts | null;
  cancelled: boolean;
};
export type PackInfo = {
  id: string;
  title: string;
  language: string;
  topic: string | null;
  level: string | null;
  description: string | null;
  createdBy: string | null;
  itemCount: number;
};
export type PartInfo = { id: string; idx: number; title: string | null; wordCount: number };
export type Unit = {
  text: string;
  isWord: boolean;
  key: string | null;
  wordCount: number;
  status: number | null;
  termId: string | null;
  sentence: number;
  start: number;
  end: number;
  tokenRange: [number, number];
};
export type MediaView = { hash: string; mime: string; video: boolean; present: boolean; onDevice: string | null };
export type PartView = {
  work: Work;
  parts: PartInfo[];
  partId: string;
  rtl: boolean;
  units: Unit[];
  tokens: Token[];
  media: MediaView | null;
  timing: Timing | null;
  /** A change made here to the times of this file can be undone. */
  timingUndo: boolean;
  /** Where the learner is in this work, in this part or another. */
  position: ReadingPosition | null;
};
export type TranscriptRef = { url: string; mime: string };
export type Episode = {
  guid: string;
  title: string;
  published: string | null;
  duration: string | null;
  audioUrl: string | null;
  audioType: string | null;
  link: string | null;
  transcripts: TranscriptRef[];
};
export type Feed = { title: string; author: string | null; episodes: Episode[] };
export type TermRef = { id: string; text: string };
export type Term = {
  id: string;
  language: string;
  text: string;
  textLc: string;
  lemma: string | null;
  status: number;
  translation: string | null;
  reading: string | null;
  notes: string | null;
  wordCount: number;
  parents: TermRef[];
};
export type DictNote = { kind: "grammar" | "etymology" | "examples" | "synonyms" | "antonyms"; text: string };
export type DictResult = {
  dictId: number;
  dictTitle: string;
  term: string;
  reading: string;
  tags: string;
  score: number;
  /** One string per sense. */
  glossary: string[];
  /** What each sense is marked with ("zoology"), as long as `glossary`; absent if no sense is. */
  senseLabels?: string[];
  notes?: DictNote[];
};
/** A dictionary form the word can be a form of, such as *hablar* for *hablaron* (SPEC §7). */
/** `description` names the term, `relation` doesn't and may be empty. */
export type DictionaryForm = { term: string; description: string; relation: string; entries: DictResult[] };
export type TermView = {
  key: string;
  text: string;
  /** The text as read, when it differs from `text` (the lemma). */
  seenAs: string | null;
  wordCount: number;
  term: Term | null;
  /** Entries for the word itself. */
  entries: DictResult[];
  forms: DictionaryForm[];
  /** The word is also a dictionary form itself (*puesto*). */
  headword: boolean;
  /** The dictionary form to save as parent unless the user takes it away. */
  proposedParent: string | null;
};
export type ScanResult = {
  matched: string;
  lemma: string;
  reading: string;
  reasons: string[];
  entries: DictResult[];
  frequency: number | null;
};
export type MetaResult = { dictId: number; dictTitle: string; term: string; reading: string; mode: string; data: any };
/** `proposed` is saved only if the word still has no status and no parent. */
export type ParentEdits = { add: string[]; remove: string[]; proposed: string | null };
export type TermPatch = { status?: number; translation?: string; reading?: string; notes?: string; lemma?: string };
export type DictInfo = {
  id: number;
  title: string;
  revision: string | null;
  language: string;
  enabled: boolean;
  entryCount: number;
  /** False for dictionaries imported before conjugation rules were stored: re-import to enable them. */
  rulesImported: boolean;
  metaCount: number;
  /** The synced row this index came from; null if it can't be shared with other devices (imported before sync). */
  sourceId: string | null;
  /** Built by an older version, and this device doesn't have the file: it must be imported again. */
  needsReimport: boolean;
};

export const STATUSES = [0, 1, 2, 3, 4, 5, 98, 99] as const;
export const statusLabel = (s: number) =>
  s === 0 ? "New" : s === 98 ? "Ignored" : s === 99 ? "Known" : `Learning ${s}`;

/** Media files go up in chunks so memory stays bounded and Android's JSON-encoded binary bodies stay small. */
const CHUNK = 1 << 20;

async function uploadMedia(file: File, onProgress?: (fraction: number) => void): Promise<string> {
  const id = await invoke<string>("media_upload_begin");
  for (let off = 0; off < file.size; off += CHUNK) {
    const chunk = new Uint8Array(await file.slice(off, off + CHUNK).arrayBuffer());
    await invoke("media_upload_chunk", chunk, { headers: { "x-upload-id": id } });
    onProgress?.(Math.min(1, (off + CHUNK) / file.size));
  }
  return id;
}

/**
 * Send a file to a command that takes one. A large one goes up in chunks first: Android turns a binary body into text, which
 * for a 22 MB dictionary took 1.8 GB and stopped the page for many seconds.
 */
async function sendFile<T>(command: string, file: File, headers: Record<string, string> = {}): Promise<T> {
  if (file.size <= CHUNK) return invoke<T>(command, await bytesOf(file), { headers });
  const staged = await uploadMedia(file);
  return invoke<T>(command, new Uint8Array(), { headers: { ...headers, "x-staged-id": staged } });
}

/** URL the webview can play a media-store file from (`alstmedia://` protocol, SPEC §8). */
export const mediaUrl = (hash: string) => convertFileSrc(hash, "alstmedia");

/** Where the learner is in a work, as Home needs it (`alst_srs::today`). */
export type HomeWork = {
  id: string;
  title: string;
  kind: string;
  createdAt: number;
  words: number;
  partCount: number;
  partId: string;
  partTitle: string | null;
  partIndex: number;
  offset: number;
  wordsBefore: number;
  media: boolean;
  timed: boolean;
  mediaMs: number | null;
  mediaLeftMs: number | null;
  finished: boolean;
  readAt: number | null;
};
type Pace = { value: number; own: boolean };
export type HomeOverview = {
  day: number;
  works: HomeWork[];
  week: number[];
  wordsPerMinute: Pace;
  secondsPerCard: Pace;
  reviews: number;
  shadowed: number;
  listened: Record<string, number>;
  due: number;
  held: number;
};

/** Setup of known words (SPEC §3.4). `rank`: place in the frequency list, null for an invented word. */
export type WordAnswer = { rank: number | null; yes: boolean };
export type WordBatch = { undo: string; count: number; source: string; at: number };
export type SetupState = {
  marked: number;
  ownList: string | null;
  package: { id: string; installed: boolean; language: string; name: string; license: string; licenseUrl: string; attribution: string; sourceUrl: string } | null;
  batches: WordBatch[];
};
export type WordEstimate = {
  known: number;
  low: number;
  high: number;
  wholeList: boolean;
  start: number;
  invented: number;
  inventedYes: number;
};
export type WordPage = { start: number; end: number; words: { text: string; key: string }[] };
export type WordPick =
  | { from: "sweep"; total: number; answers: WordAnswer[]; start: number; end: number; unknown: string[] }
  | { from: "pasted"; text: string };
export type WordPreview = {
  words: number;
  assumed: number;
  doubtful: number;
  rarestAssumed: string[];
  already: number;
  refused: number;
  skipped: number;
  repeated: number;
  sample: string[];
};

const bytesOf = async (file: Blob) => new Uint8Array(await file.arrayBuffer());

/** Commands run side by side, so what reads or moves the learner's place waits for a reader that is still saving it. */
let placeSaved: Promise<unknown> = Promise.resolve();
let listenLogged: Promise<unknown> = Promise.resolve();
const tz = () => -new Date().getTimezoneOffset();

export const api = {
  languages: () => invoke<Language[]>("list_languages"),
  setFormWording: (language: string, wording: string) => invoke<void>("set_form_wording", { language, wording }),
  works: () => invoke<Work[]>("list_works"),
  savePosition: (place: Place) => {
    const save = invoke<boolean>("save_position", { place });
    placeSaved = save.catch(() => {});
    return save;
  },
  position: (workId: string) => placeSaved.then(() => invoke<ReadingPosition | null>("reading_position", { workId })),
  /** Every work with a position, latest first. */
  positions: () => placeSaved.then(() => invoke<ReadingPosition[]>("reading_positions")),
  renameWork: (workId: string, title: string) => invoke<void>("rename_work", { workId, title }),
  workDeletion: (workId: string) => invoke<WorkDeletion>("work_deletion", { workId }),
  deleteWork: (workId: string) => invoke<void>("delete_work", { workId }),
  parts: (workId: string) => invoke<PartInfo[]>("list_parts", { workId }),
  createWork: (language: string, title: string, text: string) =>
    invoke<Work>("create_work", { language, title, text }),
  importEpub: (language: string, file: File) =>
    sendFile<Work>("import_epub", file, { "x-language": language, "x-filename": encodeURIComponent(file.name) }),
  importUrl: (language: string, url: string) => invoke<Work>("import_url", { language, url }),
  importMedia: async (language: string, title: string, media: File, subtitle: File | null, onProgress?: (f: number) => void) => {
    const upload = await uploadMedia(media, onProgress);
    return invoke<Work>("import_media_file", await bytesOf(subtitle ?? new Blob([])), {
      headers: {
        "x-language": language,
        "x-title": encodeURIComponent(title),
        "x-upload-id": upload,
        "x-media-name": encodeURIComponent(media.name),
        "x-media-type": media.type,
        "x-subtitle-name": encodeURIComponent(subtitle?.name ?? ""),
      },
    });
  },
  /** Write a transcript for a work's audio file (SPEC §18.3); resolves with the ids of the new parts. */
  setTranscript: (workId: string, mediaHash: string, cues: { start: number; end: number; text: string }[]) =>
    invoke<string[]>("set_transcript", { workId, mediaHash, cues }),
  /** Store a recording made by `alst.ui.record` (SPEC §18.4). */
  saveRecording: async (extId: string, wav: Uint8Array, source: unknown) =>
    invoke<{ recordingId: string; durationMs: number }>("recording_save", wav, {
      headers: { "x-ext": encodeURIComponent(extId), "x-source": encodeURIComponent(JSON.stringify(source ?? {})) },
    }),
  packs: () => invoke<PackInfo[]>("list_packs"),
  packOpenPath: (path: string) => invoke<PackOpened>("pack_open_path", { path }),
  packOpenFile: async (file: File, onProgress?: (f: number) => void) => {
    const uploadId = await uploadMedia(file, onProgress);
    return invoke<PackOpened>("pack_open_upload", { uploadId });
  },
  packPlan: (handle: string) => invoke<PackPlan>("pack_plan", { handle }),
  packRun: (handle: string, items: string[], seedVocab: boolean) => invoke<PackReport>("pack_run", { handle, items, seedVocab }),
  packCancel: (handle: string) => invoke<void>("pack_cancel", { handle }),
  packClose: (handle: string) => invoke<void>("pack_close", { handle }),
  takePendingPack: () => invoke<string | null>("take_pending_pack"),
  podcastFeed: (url: string) => invoke<Feed>("podcast_feed", { url }),
  podcastImport: (language: string, feedUrl: string, guid: string) => invoke<Work>("podcast_import", { language, feedUrl, guid }),
  ytdlpStatus: () => invoke<{ available: boolean; version: string | null }>("ytdlp_status"),
  importYoutube: (language: string, url: string) => invoke<Work>("import_youtube", { language, url }),
  logListen: (partId: string, seconds: number) => {
    const log = invoke<void>("log_listen", { partId, seconds });
    listenLogged = log.catch(() => {});
    return log;
  },
  partView: (partId: string) => placeSaved.then(() => invoke<PartView>("get_part_view", { partId })),
  /** "This line starts now": it and every later line of the file move. `seenStart`: where the text shows the line. */
  startCueAt: (partId: string, cue: number, seenStart: number, now: number) => invoke<TimingChange>("start_cue_at", { partId, cue, seenStart, now }),
  undoTiming: (partId: string) => invoke<void>("undo_timing", { partId }),
  openTerm: (language: string, text: string, logLookup: boolean) =>
    invoke<TermView>("open_term", { language, text, logLookup }),
  /** Fields left out of `patch`, and parents not named, stay as they are. */
  saveTerm: (language: string, text: string, patch: TermPatch, parents: ParentEdits, key?: [string, number]) =>
    invoke<Term>("save_term", { language, text, patch, parents, key: key ?? null }),
  lookupScan: (language: string, text: string, maxLen?: number) =>
    invoke<ScanResult[]>("lookup_scan", { language, text, maxLen: maxLen ?? null }),
  dictMeta: (language: string, term: string, mode: "freq" | "pitch", reading?: string) =>
    invoke<MetaResult[]>("dict_meta", { language, term, reading: reading ?? null, mode }),
  /** How many cards Review would ask right now in a language, cards of decks without a language included. */
  reviewDue: (language: string) => invoke<number>("review_due", { language, tz: tz() }),
  libraryWorks: (language: string) => placeSaved.then(() => invoke<HomeWork[]>("library_works", { language })),
  home: (language: string) =>
    Promise.all([placeSaved, listenLogged]).then(() => invoke<HomeOverview>("home_overview", { language, tz: tz() })),
  glance: (partId: string, offset: number) => invoke<{ text: string; newWords: number }>("part_glance", { partId, offset }),
  finishPart: (partId: string, markKnown: boolean, durationMs: number) =>
    invoke<{ marked: number; undo: string | null }>("finish_part", { partId, markKnown, durationMs }),
  undoFinish: (undo: string) => invoke<number>("undo_finish", { undo }),
  // Known words (SPEC §3.4).
  setupState: (language: string) => invoke<SetupState>("setup_state", { language }),
  setupList: (language: string) => invoke<{ words: number; dropped: Record<"notWords" | "names" | "repeated" | "unlisted", number> }>("setup_list", { language }),
  setupKeepList: (language: string, file: File) =>
    sendFile<void>("setup_keep_list", file, { "x-language": language, "x-filename": encodeURIComponent(file.name) }),
  setupForgetList: (language: string) => invoke<void>("setup_forget_list", { language }),
  setupReadText: (file: File) => sendFile<string>("setup_read_text", file),
  setupQuestions: (language: string, seed: number, answers: WordAnswer[], shown: string[]) =>
    invoke<{ text: string; rank: number | null }[]>("setup_questions", { language, seed, answers, shown }),
  setupEstimate: (language: string, answers: WordAnswer[]) => invoke<WordEstimate | null>("setup_estimate", { language, answers }),
  setupPage: (language: string, at: number, before: boolean) => invoke<WordPage>("setup_page", { language, at, before }),
  setupPreview: (language: string, pick: WordPick) => invoke<WordPreview>("setup_preview", { language, pick }),
  setupSave: (language: string, pick: WordPick) => invoke<{ marked: number; undo: string }>("setup_save", { language, pick }),
  setupUndo: (undo: string) => invoke<number>("setup_undo", { undo }),
  dictionaries: () => invoke<DictInfo[]>("list_dictionaries"),
  importDictionary: (language: string, file: File) =>
    sendFile<DictInfo>("import_dictionary", file, { "x-language": language }),
  deleteDictionary: (id: number) => invoke<void>("delete_dictionary", { id }),
  setDictionaryEnabled: (id: number, enabled: boolean) => invoke<void>("set_dictionary_enabled", { id, enabled }),
  setDictionaryOrder: (ids: number[]) => invoke<void>("set_dictionary_order", { ids }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  exportTsv: (language: string, minStatus: number, maxStatus: number) =>
    invoke<{ tsv: string; count: number }>("export_tsv", { language, minStatus, maxStatus }),
  saveExport: (filename: string, content: string) => invoke<string>("save_export", { filename, content }),

  // extensions (SPEC §6.9)
  extensions: () => invoke<ExtensionList>("list_extensions"),
  resolveExtensions: (language: string) => invoke<ResolvedView>("resolve_extensions", { language }),
  inspectExtension: (file: File) => sendFile<PackageInfo>("inspect_extension", file),
  installExtension: (file: File) => sendFile<ExtInfo>("install_extension", file),
  nativePins: () =>
    invoke<{ id: string; name: string; version: string; author: string; size: number; published: boolean; installedVersion: string | null; availableHere: boolean }[]>("native_pins"),
  installPinned: (id: string) => invoke<ExtInfo>("install_pinned", { id }),
  uninstallExtension: (id: string) => invoke<void>("uninstall_extension", { id }),
  setExtensionEnabled: (id: string, enabled: boolean) => invoke<void>("set_extension_enabled", { id, enabled }),
  allowNativeExtension: (id: string) => invoke<void>("allow_native_extension", { id }),
  setExtensionLanguages: (id: string, languages: string[]) => invoke<void>("set_extension_languages", { id, languages }),
  setExtensionSettings: (id: string, settings: Record<string, unknown>) =>
    invoke<void>("set_extension_settings", { id, settings }),
  setProvider: (language: string, capability: string, extId: string) =>
    invoke<void>("set_provider", { language, capability, extId }),
  setDecoratorOrder: (language: string, ids: string[]) => invoke<void>("set_decorator_order", { language, ids }),
  uploadStaged: (file: File, onProgress?: (fraction: number) => void) => uploadMedia(file, onProgress),
  extCall: (extId: string, method: string, params: unknown) => invoke<unknown>("ext_call", { extId, method, params }),
};

export type { UnitLike };

/** Fill a lookup URL template (`###` placeholder, SPEC §7). */
export const lookupHref = (template: string, term: string) => template.replace("###", encodeURIComponent(term));
