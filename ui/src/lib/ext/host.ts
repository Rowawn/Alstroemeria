// The UI-side extension host: owns one worker per active extension, routes `alst.*` calls to Rust with the
// worker's extension id, runs annotators and decorators, and tracks errors (SPEC §6.9.5, §6.9.6).

import { mergeAnnotations, mergeHints, type DecoratorOutput, type MergedHints } from "./hints";
import { sanitizeSections } from "./lookup";
import { RpcChannel, RpcFailure, type Port } from "./rpc";
import type { CoreEvent, ExtInfo, LookupInput, LookupSection, ResolvedView, Token, UnitLike } from "./types";

export const TIMEOUTS = { activate: 5000, annotate: 2000, decorate: 2000, lookup: 2000, command: 30000, event: 5000, panel: 10000 } as const;

/** What a term action's command receives. */
export type TermActionArgs = {
  term: string;
  language: string;
  sentence: { text: string; start: number; end: number };
  partId: string;
  workId: string;
  cue?: { start: number; end: number; mediaHash: string };
};

export type ExtStatus = "idle" | "starting" | "ready" | "errored";
export type ExtError = { message: string; at: number };

/** What the host needs from the outside world; replaced by fakes in tests. */
export type HostDeps = {
  /** Creates the worker for an extension. */
  createWorker(extId: string): Port & { terminate(): void };
  /** `alstext://` URL (or the Windows/Android http form) of a file in an extension. */
  entryUrl(extId: string, path: string): string;
  /** Rust host-API call. */
  extCall(extId: string, method: string, params: unknown): Promise<unknown>;
  ui: UiBridge;
  now(): number;
};

export type UiBridge = {
  toast(message: string, kind?: "info" | "error"): void;
  openPanel(extId: string, panelId: string): void;
  openTerm(language: string, text: string): void;
  copyText(text: string): Promise<void> | void;
  readerCurrent(): { workId: string; partId: string; language: string } | null;
  /** Show one of the extension's screens on top of whatever is open, with a payload for it (SPEC §11.1). */
  openScreen(extId: string, screenId: string, payload: unknown): void;
  /** Open a part in the reader ("Open in reader" on a review card). */
  openPart(partId: string, start?: number): void;
  /** Ask the user for a file and upload it to the staging area; resolves with the upload id (null if cancelled). */
  pickFile(extId: string, accept: string): Promise<{ uploadId: string; name: string } | null>;
  /** Progress of a host-started job such as a transcription (`alst.progress`, SPEC §18.3). */
  progress?(extId: string, job: number, fraction: number, message: string): void;
  /** Record from the microphone with the host's overlay (`alst.ui.record`, SPEC §18.4). */
  record?(extId: string, extName: string, maxMs: number, source: unknown): Promise<{ recordingId: string; durationMs: number }>;
  /** Text to speech (`alst.tts.*`, SPEC §18.7): the webview's `speechSynthesis`, or Android's `TextToSpeech`. */
  tts?: {
    voices(language: string): Promise<{ name: string; language: string; local: boolean }[]>;
    speak(text: string, language: string, rate: number): Promise<void>;
    stop(): void;
  };
};

type Running = { info: ExtInfo; worker: Port & { terminate(): void }; rpc: RpcChannel; ready: Promise<void> };

export class ExtensionHost {
  private running = new Map<string, Running>();
  private errors = new Map<string, ExtError>();
  private listeners = new Set<() => void>();
  private annotated = new Map<string, Token[]>();

  constructor(private deps: HostDeps) {}

  /** Subscribe to status changes (errors, starts, terminations). Returns an unsubscribe function. */
  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private changed() {
    this.listeners.forEach((fn) => fn());
  }

  status(id: string): ExtStatus {
    if (this.errors.has(id)) return "errored";
    return this.running.has(id) ? "ready" : "idle";
  }

  error(id: string): ExtError | undefined {
    return this.errors.get(id);
  }

  /** Forget an extension's error so it can start again (the Extensions screen's "Retry"). */
  clearError(id: string) {
    if (this.errors.delete(id)) this.changed();
  }

  /** Mark an extension errored for this run, terminate its worker and tell the user. */
  private fail(info: ExtInfo, message: string) {
    this.errors.set(info.id, { message, at: this.deps.now() });
    this.terminate(info.id);
    this.deps.ui.toast(`${info.name} stopped: ${message}`, "error");
    this.changed();
  }

  terminate(id: string) {
    const r = this.running.get(id);
    if (!r) return;
    this.running.delete(id);
    r.rpc.close("extension stopped");
    r.worker.terminate();
    this.annotated.clear();
    this.changed();
  }

  /** Terminate workers of extensions that are no longer in `keep`. */
  retain(keep: Set<string>) {
    for (const id of [...this.running.keys()]) if (!keep.has(id)) this.terminate(id);
  }

  /** Start the worker for `info` if needed; resolves when `activate` has finished. */
  private async ensure(info: ExtInfo, language: string): Promise<Running | null> {
    if (this.errors.has(info.id)) return null;
    let r = this.running.get(info.id);
    if (!r) {
      const worker = this.deps.createWorker(info.id);
      const rpc = new RpcChannel(worker, (method, params) => this.serveApi(info, method, params));
      const entry = info.entry;
      const ready = (async () => {
        if (!entry) throw new RpcFailure("no_entry", "extension has no runtime.entry");
        await rpc.call(
          "activate",
          { entry: this.deps.entryUrl(info.id, entry), extension: { id: info.id, version: info.version }, language },
          TIMEOUTS.activate,
        );
      })();
      r = { info, worker, rpc, ready };
      this.running.set(info.id, r);
      this.changed();
    }
    try {
      await r.ready;
      return r;
    } catch (e) {
      if (this.running.get(info.id) === r) this.fail(info, e instanceof Error ? e.message : String(e));
      return null;
    }
  }

  /** Call a hook in an extension's worker. Timeouts and thrown errors mark it errored and return `null`. */
  async callHook(info: ExtInfo, language: string, method: string, params: unknown, timeoutMs: number): Promise<{ value: unknown } | null> {
    const r = await this.ensure(info, language);
    if (!r) return null;
    try {
      return { value: await r.rpc.call(method, params, timeoutMs) };
    } catch (e) {
      if (this.running.get(info.id) === r) this.fail(info, describe(method, e));
      return null;
    }
  }

  // ---- reader pipeline ---------------------------------------------------------------------

  /**
   * Run annotators in order. Results are cached per part + fingerprint for the session; an extension that
   * errors is skipped (and not cached, so a retry can add its annotations later).
   */
  async annotate(partKey: string, language: string, tokens: Token[], resolved: ResolvedView): Promise<Token[]> {
    const key = `${partKey}|${resolved.fingerprint}`;
    const cached = this.annotated.get(key);
    if (cached) return cached;
    const out: Token[] = tokens.map((t) => ({ ...t, ann: { ...t.ann } }));
    let complete = true;
    for (const id of resolved.annotatorOrder) {
      const info = resolved.active.find((e) => e.id === id);
      if (!info || info.runtime === "declarative") continue;
      const res = await this.callHook(info, language, "annotate", { language, tokens: out }, TIMEOUTS.annotate);
      if (!res) {
        complete = false;
        continue;
      }
      const dropped = mergeAnnotations(out, res.value, info.provides);
      if (dropped.length) console.warn(`[${info.id}] annotate returned capabilities it doesn't provide, ignored: ${dropped.join(", ")}`);
    }
    if (complete) this.annotated.set(key, out);
    return out;
  }

  /** Run decorators in parallel and layer their hints in decorator order. */
  async decorate(language: string, units: UnitLike[], tokens: Token[], resolved: ResolvedView): Promise<MergedHints[]> {
    const outputs = await Promise.all(
      resolved.decoratorOrder.map(async (id): Promise<DecoratorOutput | null> => {
        const info = resolved.active.find((e) => e.id === id);
        if (!info || info.runtime === "declarative") return null;
        const res = await this.callHook(info, language, "decorate", { language, units, tokens }, TIMEOUTS.decorate);
        return res && res.value && typeof res.value === "object" ? { id, hints: res.value as Record<number, unknown> } : null;
      }),
    );
    return mergeHints(units.length, outputs.filter((o): o is DecoratorOutput => o !== null), units.map((u) => u.text));
  }

  /**
   * Ask every lookup provider for sections when the term editor opens (SPEC §16.8), 2 s each. Sections come back in
   * decorator order (providers that aren't decorators follow, in run order). A provider that fails is skipped and
   * marked errored like any other hook.
   */
  async lookup(language: string, input: LookupInput, resolved: ResolvedView): Promise<LookupSection[]> {
    const rank = (id: string) => {
      const i = resolved.decoratorOrder.indexOf(id);
      return i < 0 ? Number.MAX_SAFE_INTEGER : i;
    };
    const providers = resolved.active.filter((e) => e.contributes.lookupProviders.length > 0 && e.runtime !== "declarative");
    const ordered = [...providers].sort((a, b) => rank(a.id) - rank(b.id));
    const results = await Promise.all(
      ordered.map(async (info) => {
        const res = await this.callHook(info, language, "lookup", input, TIMEOUTS.lookup);
        return res ? sanitizeSections(res.value) : [];
      }),
    );
    return results.flat();
  }

  // ---- events, commands, panels ------------------------------------------------------------

  /** Deliver a core or extension event to running workers allowed to see it. */
  deliverEvent(ev: CoreEvent) {
    for (const r of this.running.values()) {
      const own = ev.type.startsWith(`${r.info.id}/`);
      const isExt = ev.type.includes("/");
      const mayRead = own || (!isExt && r.info.permissions.some((p) => p.id === "events:read"));
      if (!mayRead) continue;
      r.rpc.call("event", { event: ev }, TIMEOUTS.event).catch((e) => {
        if (this.running.get(r.info.id) === r) this.fail(r.info, describe("event", e));
      });
    }
  }

  /** Forward a native call's or download's progress to the worker that started it (`ext:progress`). */
  deliverProgress(extId: string, job: number, fraction: number, message: string) {
    this.running.get(extId)?.rpc.call("progress", { job, fraction, message }, TIMEOUTS.event).catch(() => {});
  }

  /** Make sure workers for these extensions are running (used when a reader opens, so listeners exist early). */
  async warm(language: string, resolved: ResolvedView) {
    await Promise.all(
      resolved.active.filter((e) => e.runtime === "js" || e.runtime === "wasm" || e.runtime === "native").map((e) => this.ensure(e, language)),
    );
  }

  async runCommand(info: ExtInfo, language: string, commandId: string, args: unknown): Promise<unknown> {
    const res = await this.callHook(info, language, "command", { language, id: commandId, args }, TIMEOUTS.command);
    return res?.value ?? null;
  }

  /** Run a `contributes.termActions` entry: the host calls the action's command with the term and its sentence (SPEC §11.1). */
  async runTermAction(info: ExtInfo, language: string, actionId: string, args: TermActionArgs): Promise<unknown> {
    const action = info.contributes.termActions?.find((a) => a.id === actionId);
    if (!action) throw new RpcFailure("no_such_action", `no term action '${actionId}'`);
    return this.runCommand(info, language, action.command, args);
  }

  /**
   * Run an extension's `transcribe` hook (SPEC §18.3). No timeout: it can take as long as the audio. Unlike other hooks, a failure
   * (including the user's cancel) rejects to the caller and does not mark the extension errored.
   */
  async transcribe(info: ExtInfo, language: string, args: { job: number; mediaHash: string; language: string; from?: number; to?: number }): Promise<{ cues: { start: number; end: number; text: string }[]; engine?: string }> {
    const r = await this.ensure(info, language);
    if (!r) throw new RpcFailure("unavailable", `${info.name} is not running`);
    const out = (await r.rpc.call("transcribe", args)) as { cues?: unknown; engine?: string } | null;
    if (!out || !Array.isArray(out.cues)) throw new RpcFailure("bad_result", `${info.name} returned no cues`);
    const cues = out.cues
      .map((c) => c as { start?: unknown; end?: unknown; text?: unknown })
      .filter((c) => Number.isFinite(c.start) && Number.isFinite(c.end) && typeof c.text === "string")
      .map((c) => ({ start: Math.round(Number(c.start)), end: Math.round(Number(c.end)), text: String(c.text) }));
    return { cues, engine: typeof out.engine === "string" ? out.engine : undefined };
  }

  /** Ask the extension to stop a running transcription (its `cancelTranscribe` hook; the call then rejects). */
  cancelTranscribe(extId: string, job: number) {
    this.running.get(extId)?.rpc.call("cancelTranscribe", { job }, TIMEOUTS.event).catch(() => {});
  }

  async panelMessage(info: ExtInfo, language: string, panelId: string, msg: unknown): Promise<unknown> {
    const res = await this.callHook(info, language, "panelMessage", { language, panelId, msg }, TIMEOUTS.panel);
    return res?.value ?? null;
  }

  settingsChanged(id: string, settings: unknown) {
    const r = this.running.get(id);
    r?.rpc.call("settingsChanged", { settings }, TIMEOUTS.event).catch(() => {});
  }

  // ---- host API for extensions -------------------------------------------------------------

  /** Handle a call from an extension (worker or panel) as `info`. The id comes from here, never from the caller. */
  serveApi(info: ExtInfo, method: string, params: unknown): Promise<unknown> | unknown {
    if (!method.startsWith("alst.")) throw new RpcFailure("no_such_method", `unknown method ${method}`);
    const name = method.slice("alst.".length);
    const p = (params ?? {}) as Record<string, unknown>;
    const ui = this.deps.ui;
    switch (name) {
      case "ui.toast":
        ui.toast(String(p.message ?? "").slice(0, 300), p.kind === "error" ? "error" : "info");
        return null;
      case "ui.openPanel": {
        const id = String(p.panelId ?? "");
        if (!info.contributes.panels.some((x) => x.id === id)) throw new RpcFailure("no_such_panel", `no panel '${id}'`);
        ui.openPanel(info.id, id);
        return null;
      }
      case "ui.openScreen": {
        const id = String(p.screenId ?? "");
        if (!info.contributes.screens?.some((x) => x.id === id)) throw new RpcFailure("no_such_screen", `no screen '${id}'`);
        ui.openScreen(info.id, id, p.payload ?? null);
        return null;
      }
      case "ui.openPart":
        ui.openPart(String(p.partId ?? ""), p.start === undefined || p.start === null ? undefined : Number(p.start) || 0);
        return null;
      case "ui.pickFile":
        return ui.pickFile(info.id, String(p.accept ?? "").slice(0, 100));
      case "ui.openTerm":
        ui.openTerm(String(p.language ?? ""), String(p.text ?? ""));
        return null;
      case "ui.copyText":
        return Promise.resolve(ui.copyText(String(p.text ?? ""))).then(() => null);
      case "ui.record": {
        if (!info.permissions.some((x) => x.id === "microphone")) throw new RpcFailure("permission_denied", `permission denied: '${info.id}' needs the microphone permission`);
        if (!ui.record) throw new RpcFailure("unsupported", "recording is not available here");
        const max = Math.min(60_000, Math.max(500, Number(p.maxMs) || 60_000));
        return ui.record(info.id, info.name, max, p.source ?? {}).catch((e) => {
          throw new RpcFailure("error", e instanceof Error ? e.message : String(e));
        });
      }
      case "tts.voices":
        return ui.tts ? ui.tts.voices(String(p.language ?? "")) : [];
      case "tts.speak": {
        if (!ui.tts) throw new RpcFailure("unsupported", "text to speech is not available here");
        const text = String(p.text ?? "").slice(0, 1000);
        return ui.tts.speak(text, String(p.language ?? ""), Number(p.rate ?? 1)).then(
          () => null,
          (e) => {
            throw new RpcFailure("no_voice", e instanceof Error ? e.message : String(e));
          },
        );
      }
      case "tts.stop":
        ui.tts?.stop();
        return null;
      case "extensions.contributions":
        // The core lists the declarations; the URL they are served from is only known here (it differs by platform).
        return this.deps.extCall(info.id, name, params ?? {}).then(
          (items) => (items as { extensionId: string }[]).map((i) => ({ ...i, baseUrl: this.deps.entryUrl(i.extensionId, "") })),
          (e) => {
            throw new RpcFailure(codeOf(String(e)), String(e));
          },
        );
      case "progress":
        ui.progress?.(info.id, Number(p.job), Math.min(1, Math.max(0, Number(p.fraction) || 0)), String(p.message ?? "").slice(0, 200));
        return null;
      case "reader.current":
        return ui.readerCurrent();
      default:
        return this.deps.extCall(info.id, name, params ?? {}).catch((e) => {
          throw new RpcFailure(codeOf(String(e)), String(e));
        });
    }
  }
}

/** Rust errors arrive as plain strings; map the permission ones to a stable code for extensions. */
function codeOf(message: string): string {
  return message.startsWith("permission denied") ? "permission_denied" : "error";
}

/** Timeouts already name the method; other failures get it as a prefix. */
function describe(method: string, e: unknown): string {
  if (e instanceof RpcFailure && e.code === "timeout") return e.message;
  return `${method}: ${e instanceof Error ? e.message : String(e)}`;
}
