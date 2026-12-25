// Runs inside each extension's dedicated Web Worker (SPEC §6.9.5). Installs the `alst` API, imports the
// extension's entry from `alstext://`, and dispatches host→extension calls to its exports.
// The worker has no DOM and no Tauri API; everything goes through RPC to the UI host.

import { RpcChannel, RpcFailure } from "./rpc";

type Hooks = {
  activate?: (ctx: unknown) => unknown;
  annotate?: (input: unknown) => unknown;
  decorate?: (input: unknown) => unknown;
  lookup?: (input: unknown) => unknown;
  commands?: Record<string, (args: unknown) => unknown>;
  onEvent?: (event: unknown) => unknown;
  onSettingsChanged?: (settings: unknown) => unknown;
  onPanelMessage?: (panelId: string, msg: unknown) => unknown;
  transcribe?: (input: unknown) => unknown;
  cancelTranscribe?: (input: unknown) => unknown;
};

const scope = self as unknown as {
  postMessage(msg: unknown): void;
  onmessage: ((e: { data: unknown }) => void) | null;
  alst?: unknown;
};

let hooks: Hooks = {};
// Progress callbacks of native calls and downloads in flight, by the worker's own job number (SPEC §18.1).
let nextJob = 1;
const progressHandlers = new Map<number, (fraction: number, message: string) => void>();

/** Run a host call that reports progress and can be cancelled: `job` ties the call to `ext:progress` events and `native.cancel`. */
function withJob(method: string, params: Record<string, unknown>, opts?: { onProgress?: (fraction: number, message: string) => void }) {
  const job = nextJob++;
  if (opts?.onProgress) progressHandlers.set(job, opts.onProgress);
  const promise = rpc.call(`alst.${method}`, { ...params, job }).finally(() => progressHandlers.delete(job));
  return Object.assign(promise, { job });
}
const extension = { id: "", version: "", language: "" };

// Extensions call the host through this channel; the host tags every call with this worker's extension id.
const rpc = new RpcChannel(scope, (method, params) => dispatch(method, params));
const call = (method: string, params?: unknown) => rpc.call(`alst.${method}`, params);

const alst = {
  extension,
  settings: { get: () => call("settings.get") },
  storage: {
    get: (key: string) => call("storage.get", { key }),
    set: (key: string, value: unknown) => call("storage.set", { key, value }),
    delete: (key: string) => call("storage.delete", { key }),
    keys: () => call("storage.keys"),
    local: {
      get: (key: string) => call("storage.local.get", { key }),
      set: (key: string, value: unknown) => call("storage.local.set", { key, value }),
      delete: (key: string) => call("storage.local.delete", { key }),
      keys: () => call("storage.local.keys"),
    },
  },
  terms: {
    get: (q: unknown) => call("terms.get", q),
    search: (q: unknown) => call("terms.search", q),
    update: (id: string, patch: unknown) => call("terms.update", { id, patch }),
  },
  events: {
    emit: (type: string, payload?: unknown) => call("events.emit", { type, payload }),
    query: (q?: unknown) => call("events.query", q ?? {}),
  },
  dict: {
    lookup: (language: string, query: string) => call("dict.lookup", { language, query }),
    meta: (language: string, q: { term?: string; terms?: string[]; reading?: string; mode: "freq" | "pitch" }) => call("dict.meta", { language, ...q }),
  },
  net: { fetch: (url: string, init?: Record<string, unknown>) => call("net.fetch", { url, ...init }) },
  ui: {
    toast: (message: string, opts?: { kind?: "info" | "error" }) => call("ui.toast", { message, kind: opts?.kind }),
    openPanel: (panelId: string) => call("ui.openPanel", { panelId }),
    openTerm: (language: string, text: string) => call("ui.openTerm", { language, text }),
    copyText: (text: string) => call("ui.copyText", { text }),
    openScreen: (screenId: string, payload?: unknown) => call("ui.openScreen", { screenId, payload }),
    pickFile: (accept?: string) => call("ui.pickFile", { accept }),
    /** Record from the microphone (the host shows a red bar); needs the `microphone` permission. */
    record: (opts?: { maxMs?: number; source?: unknown }) => call("ui.record", opts ?? {}),
    openPart: (partId: string, start?: number) => call("ui.openPart", { partId, start }),
  },
  // `alst.srs.<method>(params)` calls the host's `srs.<method>` (SPEC §11.1); the host checks srs:read / srs:write.
  srs: new Proxy({}, { get: (_t, name) => (params?: unknown) => call(`srs.${String(name)}`, params ?? {}) }),
  audio: {
    contour: (source: unknown) => call("audio.contour", { source }),
    compare: (p: unknown) => call("audio.compare", p),
    duration: (media: string) => call("audio.duration", { media }),
    recordings: {
      list: () => call("audio.recordings.list"),
      delete: (id: string) => call("audio.recordings.delete", { id }),
      deleteAll: () => call("audio.recordings.deleteAll"),
      usage: () => call("audio.recordings.usage"),
    },
  },
  core: { tokenize: (language: string, text: string) => call("core.tokenize", { language, text }) },
  library: {
    works: (q?: { language?: string; timed?: boolean }) => call("library.works", q ?? {}),
    parts: (workId: string) => call("library.parts", { workId }),
    part: (id: string) => call("library.part", { id }),
  },
  tts: {
    voices: (language: string) => call("tts.voices", { language }),
    speak: (text: string, opts?: { language?: string; rate?: number }) => call("tts.speak", { text, ...opts }),
    stop: () => call("tts.stop"),
  },
  extensions: {
    contributions: (point: string, opts?: { language?: string }) => call("extensions.contributions", { point, ...opts }),
  },
  // Native extensions only (SPEC §18.1, §18.2). `call` has no timeout; `cancel(job)` asks the library to stop.
  native: {
    call: (method: string, input?: unknown, opts?: { onProgress?: (fraction: number, message: string) => void }) =>
      withJob("native.call", { method, input: input ?? null }, opts),
    cancel: (job: number) => call("native.cancel", { job }),
  },
  files: {
    download: (url: string, name: string, opts?: { sha256?: string; size?: number; onProgress?: (fraction: number, message: string) => void }) =>
      withJob("files.download", { url, name, sha256: opts?.sha256, size: opts?.size }, opts),
    list: () => call("files.list"),
    delete: (name: string) => call("files.delete", { name }),
    usage: () => call("files.usage"),
  },
  /** Report progress of a host-started job (a `transcribe` call's `job`) to its progress row (SPEC §18.3). */
  progress: (job: number, fraction: number, message?: string) => call("progress", { job, fraction, message: message ?? "" }),
  reader: { current: () => call("reader.current") },
};
scope.alst = alst;

/** Normalize `export default { ... }` and named exports into one shape (named exports win over default's). */
function hooksOf(mod: Record<string, unknown>): Hooks {
  const def = mod.default && typeof mod.default === "object" ? (mod.default as Record<string, unknown>) : {};
  return { ...def, ...mod } as Hooks;
}

async function dispatch(method: string, params: unknown): Promise<unknown> {
  const p = (params ?? {}) as Record<string, unknown>;
  if (typeof p.language === "string") extension.language = p.language;
  switch (method) {
    case "activate": {
      const a = p as { entry: string; extension: { id: string; version: string }; language: string };
      extension.id = a.extension.id;
      extension.version = a.extension.version;
      extension.language = a.language;
      hooks = hooksOf(await import(/* @vite-ignore */ a.entry));
      await hooks.activate?.({ alst, extension });
      return null;
    }
    case "annotate":
      return (await hooks.annotate?.(p)) ?? {};
    case "decorate":
      return (await hooks.decorate?.(p)) ?? {};
    case "lookup":
      return (await hooks.lookup?.(p)) ?? [];
    case "command": {
      const fn = hooks.commands?.[p.id as string];
      if (!fn) throw new RpcFailure("no_such_command", `no command '${String(p.id)}'`);
      return (await fn(p.args)) ?? null;
    }
    case "event":
      await hooks.onEvent?.(p.event);
      return null;
    case "progress":
      progressHandlers.get(p.job as number)?.(Number(p.fraction), String(p.message ?? ""));
      return null;
    case "transcribe":
      return await hooks.transcribe?.(p);
    case "cancelTranscribe":
      return (await hooks.cancelTranscribe?.(p)) ?? null;
    case "settingsChanged":
      await hooks.onSettingsChanged?.(p.settings);
      return null;
    case "panelMessage":
      return (await hooks.onPanelMessage?.(p.panelId as string, p.msg)) ?? null;
    default:
      throw new RpcFailure("no_such_method", `unknown method ${method}`);
  }
}
