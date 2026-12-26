<script lang="ts">
  import { onDestroy, onMount, tick as rendered, untrack } from "svelte";
  import { createSaver, firstBelow } from "./position";
  import { sync, syncApi } from "./sync.svelte";
  import { api, mediaUrl, type Language, type PartView, type ReadingPosition, type TermView, type Unit } from "./api";
  import { clock, cueAt, groupUnits, movedMessage, repeatTarget, stepCue } from "./cues";
  import { extHost, readerBridge } from "./ext";
  import type { MergedHints } from "./ext/hints";
  import { hintStyle } from "./ext/render";
  import type { ExtInfo, LookupSection, ResolvedView, Token } from "./ext/types";
  import { cancel as cancelTranscribe, jobs as transcribing, transcribe, transcribersFor } from "./ext/transcribe.svelte";
  import Icon from "./Icon.svelte";
  import Menu from "./Menu.svelte";
  import Parts from "./Parts.svelte";
  import { dismiss, toast } from "./notify.svelte";
  import LangData from "./LangData.svelte";
  import { langdata, needsLangData } from "./langdata-state.svelte";
  import { onScreenKeyboard } from "./on-screen-keyboard";
  import { openDialog } from "./route.svelte";
  import { palette } from "./palette.svelte";
  import PanelHost from "./PanelHost.svelte";
  import { actionFor, allowed, findWord, focusOf, growTo, nothingFound, repeats, scrollFor, type Dir, type Kind } from "./reader-keys";
  import Shortcuts from "./Shortcuts.svelte";
  import { screens } from "./ext/screens.svelte";
  import { stopsWithPage } from "./stops-with-page";
  import TermEditor from "./TermEditor.svelte";

  let { partId, start, languages, onOpen, onBack, from }: {
    partId: string;
    /** Open at this offset, to look at a sentence: the learner's place in the work stays where it is. */
    start?: number;
    languages: Language[];
    onOpen: (partId: string) => void;
    onBack: () => void;
    /** Where Back goes. */
    from: string;
  } = $props();

  /** Remembers the "mark remaining new words as known" box on this device. */
  const MARK_KNOWN = "alst.reader.markKnown";

  // Raw: thousands of words, always replaced as a whole.
  let view = $state.raw<PartView | null>(null);
  let error = $state("");
  /** Set while this part waits for language data (SPEC §17.3). */
  let langdataId = $state("");
  // Selection as source offsets so it survives a reload that regroups units into a multi-word term.
  let sel = $state<{ start: number; end: number } | null>(null);
  // The end that stays and the end that moves when Shift and an arrow grow the selection, also as offsets.
  let ends: { anchor: number; focus: number } | null = null;
  let editor = $state<TermEditor>();
  let passing = $state(false); // an arrow key is held down
  let help = $state(false);
  let selGen = $state(0); // new editor instance per click/drag, not per extend
  let finishing = $state(false);
  let markKnown = $state(localStorage.getItem(MARK_KNOWN) === "yes");
  let opened = Date.now();
  // Extensions (SPEC §6.9.6): annotators run once per part, decorators after every term change.
  let resolved = $state<ResolvedView | null>(null);
  let hints = $state.raw<MergedHints[]>([]);
  let annotated: Token[] = []; // tokens with annotations, for lookup providers
  let runGen = 0;
  let openPanelRef = $state<{ ext: ExtInfo; panelId: string } | null>(null);
  let detached = $state<{ text: string } | null>(null);
  let refreshPanels = $state(0);

  const language = $derived(languages.find((l) => l.id === view?.work.language));
  const units = $derived(view?.units ?? []);
  const range = $derived.by(() => {
    if (!sel) return null;
    const lo = units.findIndex((u) => u.end > sel!.start);
    let hi = lo;
    units.forEach((u, i) => {
      if (u.start < sel!.end) hi = i;
    });
    return lo < 0 ? null : { lo, hi: Math.max(lo, hi) };
  });
  const selectedText = $derived(range ? units.slice(range.lo, range.hi + 1).map((u) => u.text).join("") : "");
  const sentenceText = $derived(
    range ? units.filter((u) => u.sentence === units[range.lo].sentence).map((u) => u.text).join("").trim() : "",
  );
  // From the selection's first word to the end of its sentence, for conjugation-aware lookup (SPEC §16.6).
  const scanText = $derived(
    range
      ? units
          .slice(range.lo)
          .filter((u) => u.sentence === units[range.lo].sentence)
          .map((u) => u.text)
          .join("")
          .slice(0, 60)
      : "",
  );
  // Media (SPEC §8): the player, the current cue and the repeat lock.
  let player = $state<HTMLMediaElement | null>(null);
  let cur = $state(-1);
  let repeat = $state(false);
  let locked = -1;
  let rate = $state(1);
  let playing = $state(false);
  /** Where the file is and how long it is, in seconds, for the phone's own controls. */
  let at = $state(0);
  let length = $state(0);
  let playError = $state("");
  /** MediaError codes: 1 aborted, 2 network, 3 decode, 4 source not supported. */
  function onMediaError() {
    const e = player?.error;
    const detail = e ? ` [code ${e.code}${e.message ? `: ${e.message}` : ""}${player ? `, at ${player.currentTime.toFixed(1)}s` : ""}]` : "";
    playError = `This device can't play this file (${view?.media?.mime}).${detail}`;
  }
  let listened = 0; // seconds of actual playback, reported as `media.listen`
  let playedAt = 0;
  let raf = 0;
  const cues = $derived(view?.timing?.cues ?? null);
  const groups = $derived(cues ? groupUnits(units, cues) : []);
  const idx = $derived(view?.parts.findIndex((p) => p.id === partId) ?? -1);

  /** Under the title: the part, unless it is the only one, and who made the work. */
  const about = $derived(view ? [view.parts.length > 1 ? view.parts[idx]?.title?.trim() || `Part ${idx + 1}` : "", view.work.author ?? ""].filter(Boolean).join(" · ") : "");
  let menuAt = $state<HTMLElement | null>(null);
  let listing = $state(false);

  const panels = $derived(
    (resolved?.active ?? []).flatMap((ext) => ext.contributes.panels.map((p) => ({ ext, panel: p }))),
  );

  function tick() {
    raf = 0;
    if (!player || !cues) return;
    const ms = player.currentTime * 1000;
    const back = repeat ? repeatTarget(cues, locked, ms) : null;
    if (back !== null) {
      player.currentTime = back / 1000;
      cur = locked;
    } else {
      const k = cueAt(cues, ms);
      if (k !== cur) {
        cur = k;
        const row = playing && !fixing && textEl?.querySelector(`[data-cue="${k}"]`);
        if (row) bringIntoView(row.getBoundingClientRect(), true);
      }
    }
    if (playing) raf = requestAnimationFrame(tick);
  }

  // A screen over the reader (Shadow, Dictation) has its own sound.
  $effect(() => {
    if (screens.overlay) untrack(() => player?.pause());
  });

  function playPause() {
    if (player?.paused) void player.play().catch(() => {});
    else player?.pause();
  }

  function onTime() {
    if (!player) return;
    at = player.currentTime;
    length = Number.isFinite(player.duration) ? player.duration : 0;
    if (playing) notePlace();
  }

  /** A click on the player would leave Space and the arrows with it; reached with Tab, it keeps them. */
  function letGo(e: FocusEvent) {
    const p = e.currentTarget as HTMLElement;
    if (!p.matches(":focus-visible")) p.blur();
  }

  function onPlay() {
    playing = true;
    touched = true;
    ended = false;
    playedAt = Date.now();
    if (!raf) raf = requestAnimationFrame(tick);
  }

  function onPause() {
    if (playing) listened += (Date.now() - playedAt) / 1000;
    playing = false;
    tick();
    notePlace();
  }

  function onLoaded() {
    // A part later in a long file starts at its first cue.
    const ms = resumeMs() ?? (cues?.length && cues[0].start > 1000 ? cues[0].start : 0);
    if (player && ms && player.currentTime === 0) player.currentTime = ms / 1000;
    if (player) player.playbackRate = rate;
    tick();
    void place(); // the player has its height now
  }

  function onEnded() {
    onPause();
    if (idx === (view?.parts.length ?? 0) - 1) {
      ended = true;
      notePlace();
    }
  }

  function seek(k: number, play = true) {
    if (!player || !cues?.[k]) return;
    player.currentTime = cues[k].start / 1000;
    cur = k;
    if (repeat) locked = k;
    if (play) void player.play().catch(() => {});
  }

  function step(delta: number) {
    if (!cues) return;
    seek(stepCue(cues, Math.max(cur, 0), delta));
  }

  function toggleRepeat() {
    repeat = !repeat;
    locked = repeat ? Math.max(cur, 0) : -1;
  }

  // Fixing the times (SPEC §8.6): every line has a "Starts now" button instead of the extensions' ones, and the text doesn't
  // follow the audio, since the line being heard is not the one marked.
  let fixing = $state(false);
  let moving = $state(false);
  let moveNote = $state("");
  let pressedAt: number | null = null;
  const canFix = $derived(!!cues?.length && !!view?.media?.present);

  async function toggleFixing() {
    fixing = !fixing;
    moveNote = "";
    // The buttons change how the lines wrap: what was being read stays in place.
    const i = playing && cur >= 0 ? cues![cur].a : offsetNow();
    const top = () => elementOf(findWord(units, Math.max(0, unitAt(i)), 1))?.getBoundingClientRect().top;
    const was = top();
    await rendered();
    const is = top();
    if (was !== undefined && is !== undefined) window.scrollBy({ top: is - was, behavior: "instant" });
  }

  async function moved(change: Promise<string>) {
    moving = true;
    try {
      moveNote = await change;
    } catch (e) {
      moveNote = String(e);
    }
    await load();
    moving = false;
    if (closed) return;
    // Repeat goes on with the line that is heard now, instead of jumping to where another one went.
    if (repeat && player && cues) locked = Math.max(0, cueAt(cues, player.currentTime * 1000));
    tick();
    notePlace();
  }

  function startsNow(e: MouseEvent, k: number) {
    e.stopPropagation();
    // The moment the button went down; a key has only its click.
    const now = e.detail && pressedAt !== null ? pressedAt : player?.currentTime;
    pressedAt = null;
    // Space plays and pauses again, instead of pressing this once more.
    if (e.detail) (e.currentTarget as HTMLElement).blur();
    if (moving || now === undefined || !cues) return;
    const here = cues.length - k;
    void moved(api.startCueAt(partId, k, cues[k].start, Math.round(now * 1000)).then((c) => movedMessage(c, here)));
  }

  function cueClick(e: MouseEvent, k: number) {
    if (fixing) return; // beside a button is not a wish to jump
    if ((e.target as Element).closest(".w") || !window.getSelection()?.isCollapsed) return;
    seek(k);
  }

  function reportListening() {
    if (playing) {
      listened += (Date.now() - playedAt) / 1000;
      playedAt = Date.now();
    }
    if (listened >= 1) void api.logListen(partId, listened).catch(() => {});
    listened = 0;
  }

  $effect(() => {
    if (player) player.playbackRate = rate;
  });

  let loadGen = 0;
  let loading: Promise<void> = Promise.resolve();
  const load = () => (loading = reload());
  async function reload() {
    const gen = ++loadGen;
    try {
      const v = await api.partView(partId);
      if (gen !== loadGen) return; // a newer reload is on its way
      const first = !view;
      view = v;
      if (first) {
        shownPlace = v.position?.readAt ?? 0;
        void place();
      }
      else remotePlace(v.position);
    } catch (e) {
      if (gen !== loadGen) return;
      const id = needsLangData(e);
      if (id) {
        langdataId = id;
        langdata.start();
      } else error = String(e).startsWith("no part ") ? "This item is no longer in your library." : String(e);
      return;
    }
    langdataId = "";
    void runExtensions();
  }

  // Synced changes (new terms from another device, a file that finished downloading) reload the part.
  let seenData = langdata.tick;
  $effect(() => {
    const t = langdata.tick;
    if (t !== seenData) {
      seenData = t;
      if (langdataId) void load();
    }
  });

  let seenTick = sync.tick;
  $effect(() => {
    const t = sync.tick;
    if (t !== seenTick) {
      seenTick = t;
      void load();
    }
  });
  let seenMoved = sync.moved;
  $effect(() => {
    const t = sync.moved;
    if (t !== seenMoved) {
      seenMoved = t;
      if (view) void api.position(view.work.id).then(remotePlace).catch(() => {});
    }
  });
  let downloading = $state(false);
  let downloadError = $state("");
  async function downloadNow(hash: string) {
    downloading = true;
    downloadError = "";
    try {
      if (await syncApi.downloadMedia(hash)) await load();
      else downloadError = "No paired device that has this file is reachable right now.";
    } catch (e) {
      downloadError = String(e);
    } finally {
      downloading = false;
    }
  }

  // Cue actions (SPEC §18.2): buttons contributed by extensions on each cue row of a cue-synced part.
  const cueActions = $derived((resolved?.active ?? []).flatMap((ext) => (ext.contributes.cueActions ?? []).map((a) => ({ ext, a }))));

  async function runCueAction(ext: ExtInfo, command: string, k: number) {
    const c = cues?.[k];
    if (!c || !view) return;
    const text = (groups[k] ?? []).map((i) => units[i].text).join("");
    try {
      await extHost.runCommand($state.snapshot(ext) as ExtInfo, view.work.language, command, {
        workId: view.work.id,
        partId,
        language: view.work.language,
        cue: { start: c.start, end: c.end, mediaHash: view.media?.hash, text, a: c.a, b: c.b },
      });
    } catch (e) {
      toast(String(e), "error");
    }
  }

  // Transcription (SPEC §18.3): a part with audio and no text offers the active transcribers.
  const transcribers = $derived(view && resolved ? transcribersFor(resolved.active, view.work.language) : []);
  const needsTranscript = $derived(!!view?.media?.present && !view.timing && view.units.length === 0);
  let transcriberChoice = $state("");
  let transcribeError = $state("");
  const myJob = $derived(view?.media ? transcribing[view.media.hash] : undefined);

  async function startTranscribe() {
    if (!view?.media || !resolved) return;
    const t = transcribers.find((x) => `${x.ext.id}/${x.id}` === transcriberChoice) ?? transcribers[0];
    if (!t) return;
    transcribeError = "";
    const workId = view.work.id;
    try {
      const ids = await transcribe(extHost, $state.snapshot(t.ext) as ExtInfo, view.work.language, workId, view.media.hash);
      toast("Transcript added");
      if (ids[0]) onOpen(ids[0]);
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e);
      if (m !== "cancelled") transcribeError = m;
    }
  }

  async function runExtensions() {
    if (!view) return;
    // Snapshots: $state proxies can't be structured-cloned into a worker.
    const v = $state.snapshot(view) as PartView;
    const gen = ++runGen;
    const lang = v.work.language;
    try {
      resolved ??= await api.resolveExtensions(lang);
      const r = $state.snapshot(resolved) as ResolvedView;
      extHost.retain(new Set(r.active.map((e) => e.id)));
      const tokens = await extHost.annotate(partId, lang, v.tokens, r);
      if (gen !== runGen) return;
      annotated = tokens;
      const merged = await extHost.decorate(lang, v.units, tokens, r);
      if (gen !== runGen) return;
      hints = merged;
      void place(); // readings above the words move the lines
      refreshPanels++;
    } catch (e) {
      console.warn("extensions failed", e);
    }
  }

  onMount(() => {
    opened = Date.now();
    readerBridge.openPanel = (extId, panelId) => {
      const ext = resolved?.active.find((e) => e.id === extId);
      if (ext) showPanel(ext, panelId);
    };
    readerBridge.openTerm = (lang, text) => {
      if (lang === view?.work.language) {
        sel = null;
        selGen++;
        detached = { text };
        front = "word";
      }
    };
    load();
    // A text that fits the screen is never scrolled: staying with it counts as reading it.
    const stay = setTimeout(() => view?.position?.partId !== partId && notePlace(true), 10_000);
    return () => clearTimeout(stay);
  });

  $effect(() => {
    // Keep the bridge's view of "what is open" current for `alst.reader.current()`.
    readerBridge.current = view ? { workId: view.work.id, partId, language: view.work.language } : null;
  });

  let closed = false;
  onDestroy(() => {
    closed = true;
    saver.flush();
    reportListening();
    if (raf) cancelAnimationFrame(raf);
    runGen++;
    readerBridge.current = null;
    readerBridge.openPanel = () => {};
    readerBridge.openTerm = () => {};
  });

  function unitIndex(node: Node | null): number | null {
    const el = node instanceof Element ? node : node?.parentElement;
    const i = el?.closest<HTMLElement>("[data-i]")?.dataset.i;
    return i === undefined ? null : Number(i);
  }

  function pick(from: number, to: number, fresh = true) {
    if (fresh) selGen++;
    let lo = Math.min(from, to);
    let hi = Math.max(from, to);
    while (lo < hi && !units[lo].isWord) lo++;
    while (hi > lo && !units[hi].isWord) hi--;
    if (!units[lo].isWord) return;
    sel = { start: units[lo].start, end: units[hi].end };
    ends = from <= to ? { anchor: units[lo].start, focus: units[hi].start } : { anchor: units[hi].start, focus: units[lo].start };
    detached = null;
    front = "word";
  }

  function onPointerUp(e: MouseEvent) {
    passing = false;
    const s = window.getSelection();
    if (s && !s.isCollapsed && s.anchorNode && s.focusNode) {
      const a = unitIndex(s.anchorNode);
      const b = unitIndex(s.focusNode);
      if (a !== null && b !== null) {
        s.removeAllRanges();
        pick(a, b);
        return void uncover(b);
      }
    }
    const i = unitIndex(e.target as Node);
    if (i !== null && units[i].isWord) {
      pick(i, i);
      void uncover(i);
    }
  }

  /** Grow the selection by one word on either side (for touch screens, where dragging is awkward). */
  function extend(side: "left" | "right") {
    if (!range) return;
    if (side === "left") {
      let i = range.lo - 1;
      while (i >= 0 && !units[i].isWord) i--;
      if (i >= 0 && units[i].sentence === units[range.lo].sentence) pick(range.hi, i, false);
    } else {
      let i = range.hi + 1;
      while (i < units.length && !units[i].isWord) i++;
      if (i < units.length && units[i].sentence === units[range.hi].sentence) pick(range.lo, i, false);
    }
  }

  function closeWord() {
    sel = null;
    detached = null;
  }

  // Keyboard shortcuts (SPEC §8.4). What each key means is in reader-keys.ts.
  let textEl = $state<HTMLElement>();
  let playerEl = $state<HTMLElement>();
  let layoutEl = $state<HTMLElement>();
  let wordEl = $state<HTMLElement>();
  let panelEl = $state<HTMLElement>();

  // The word window and an extension's panel (SPEC §8.5). In a narrow window both lie along the bottom: one hides the other.
  let front = $state<"word" | "panel">("word");
  const wordOpen = $derived(!!((sel && range) || detached) && !!language);
  const panelBeside = matchMedia("(min-width: 900px)");
  const showsPanel = (ext: ExtInfo, panelId: string) => openPanelRef?.ext.id === ext.id && openPanelRef.panelId === panelId;
  function showPanel(ext: ExtInfo, panelId: string) {
    openPanelRef = { ext, panelId };
    front = "panel";
  }
  function togglePanel(ext: ExtInfo, panelId: string) {
    const hidden = wordOpen && front === "word" && !panelBeside.matches;
    if (showsPanel(ext, panelId) && !hidden) openPanelRef = null;
    else showPanel(ext, panelId);
  }

  // On a phone they are sheets over the text, which Back closes before it leaves the reader.
  const sheets = matchMedia("(max-width: 760px)");
  const panelOpen = $derived(!!openPanelRef);
  $effect(() => {
    if (panelOpen && sheets.matches) return openDialog(() => (openPanelRef = null));
  });
  $effect(() => {
    if (wordOpen && sheets.matches) return openDialog(closeWord);
  });

  // Below the text there is room to scroll its end clear of the window. When the window closes, the room stays if the text
  // would jump without it.
  let room = $state(false);
  $effect(() => {
    if (wordOpen || openPanelRef) room = true;
    else if (untrack(() => room) && layoutEl) {
      const spare = document.documentElement.scrollHeight - innerHeight - scrollY;
      room = spare < parseFloat(getComputedStyle(layoutEl).paddingBottom);
    }
  });

  // The on-screen keyboard: the window sits on top of it, and the word and the field stay in sight.
  let keyboard = $state(onScreenKeyboard(0, null));
  onMount(() => {
    const measure = () => (keyboard = onScreenKeyboard(innerHeight, visualViewport));
    const fit = async () => {
      measure();
      if (!wordOpen) return;
      await rendered();
      const field = document.activeElement;
      if (field?.matches("input, textarea") && wordEl?.contains(field)) field.scrollIntoView({ block: "center" });
      if (ends) void uncover(unitAt(ends.focus));
    };
    addEventListener("resize", fit);
    visualViewport?.addEventListener("resize", fit);
    visualViewport?.addEventListener("scroll", measure); // Android moves the page up to a field a moment later
    return () => {
      removeEventListener("resize", fit);
      visualViewport?.removeEventListener("resize", fit);
      visualViewport?.removeEventListener("scroll", measure);
    };
  });

  function onKey(e: KeyboardEvent) {
    const a = actionFor(e);
    if (!a || !view || e.defaultPrevented || document.fullscreenElement) return;
    if (help && a.do === "help") {
      e.preventDefault();
      help = false;
      return;
    }
    if (document.querySelector('dialog[open], [role="dialog"]')) return;
    const at = e.target as HTMLElement;
    const focus = focusOf(at);
    if (!allowed(a, focus)) return;
    if (a.do === "play" && !player) return; // the page scrolls
    if ((a.do === "status" || a.do === "edit") && !editor) return;
    e.preventDefault();
    if (e.repeat && !repeats(a)) return;
    if (a.do === "step") go(a.dir, a.kind, e.repeat);
    else if (a.do === "grow") grow(a.dir, e.repeat);
    else if (a.do === "status") void setStatus(a.status);
    else if (a.do === "edit") {
      front = "word";
      void rendered().then(() => editor?.editTranslation());
    }
    else if (a.do === "help") help = true;
    else if (a.do === "play") {
      playPause();
    } else if (focus === "field") at.blur();
    else closeWord();
  }

  /** Why a key did nothing: one message at a time, gone once a key works again. */
  let said = -1;
  const say = (message: string) => (dismiss(said), (said = toast(message)));

  /** Statuses set by key that the text doesn't show yet, so that N and L don't stop at the same word again. */
  const marked = new Map<string, number>();
  const statusOf = (u: Unit) => marked.get(u.key ?? "") ?? u.status ?? 0;

  async function setStatus(s: number) {
    const key = range?.lo === range?.hi ? units[range?.lo ?? -1]?.key : null;
    if (key) marked.set(key, s);
    await editor?.setStatus(s);
    for (let l; l !== loading; ) await (l = loading);
    if (key && marked.get(key) === s) marked.delete(key);
  }

  const unitAt = (offset: number) => units.findIndex((u) => u.end > offset);
  const elementOf = (i: number) => textEl?.querySelector<HTMLElement>(`[data-i="${i}"]`);

  const menuHeight = () => (textEl ? parseFloat(getComputedStyle(textEl).scrollMarginTop) || 0 : 0);
  /** The part of the window where text can be read: below the menu and the player, above what is docked at the bottom. */
  function readable() {
    const top = Math.max(menuHeight() + keyboard.above, playerEl?.getBoundingClientRect().bottom ?? 0);
    const docked = [wordEl, panelEl].filter((el) => el && getComputedStyle(el).position === "fixed");
    return { top, bottom: Math.min(innerHeight, ...docked.map((el) => el!.getBoundingClientRect().top)) };
  }

  /** Where to start with no word open: at the word that was open last if it is on screen, else at the edge of the screen. */
  function startFrom(dir: Dir): number {
    const { top, bottom } = readable();
    const seen = (i: number) => {
      const r = elementOf(i)?.getBoundingClientRect();
      return !!r && r.bottom > top && r.top < bottom;
    };
    const last = ends ? unitAt(ends.focus) : -1;
    if (last >= 0 && seen(last)) return last + dir;
    let i = findWord(units, dir > 0 ? 0 : units.length - 1, dir);
    while (i >= 0 && !seen(i)) i = findWord(units, i + dir, dir);
    return i >= 0 ? i : dir > 0 ? 0 : units.length - 1;
  }

  function go(dir: Dir, kind: Kind, held: boolean) {
    if (!units.some((u) => u.isWord)) return;
    const from = range ? (dir > 0 ? range.hi + 1 : range.lo - 1) : startFrom(dir);
    const i = findWord(units, from, dir, kind, statusOf);
    if (i < 0) {
      const back = range ? (dir > 0 ? range.lo - 1 : range.hi + 1) : from - dir;
      return say(nothingFound(kind, dir, findWord(units, back, -dir as Dir, kind, statusOf) >= 0));
    }
    dismiss(said);
    passing = held;
    pick(i, i);
    void reveal(i);
  }

  function grow(dir: Dir, held: boolean) {
    if (!range || !ends) return go(dir, "word", held);
    const [anchor, focus] = [unitAt(ends.anchor), unitAt(ends.focus)];
    const i = growTo(units, anchor, focus, dir);
    if (i < 0) return say("A phrase stays within its sentence");
    dismiss(said);
    passing = held;
    pick(anchor, i, false);
    void reveal(i);
  }

  // The learner's place (SPEC §4.6): the first word on screen, and the time in the recording.
  const saver = createSaver((p) => api.savePosition(p));
  /** The learner has scrolled, typed, clicked or played here; until then the text is put where they left it. */
  let touched = false;
  let ended = false;
  let looking = 0;

  /** Where this part opens: null for its beginning. */
  function resumeAt() {
    if (start !== undefined) return { offset: start, mediaMs: view?.timing?.cues.find((c) => start! < c.b)?.start ?? null };
    const p = view?.position;
    return p && p.partId === partId && !p.finished ? p : null;
  }
  const resumeMs = () => (touched ? null : (resumeAt()?.mediaMs ?? null));

  async function place() {
    await rendered();
    const at = resumeAt();
    if (touched || closed || !at?.offset) return;
    const box = elementOf(findWord(units, Math.max(0, unitAt(at.offset)), 1))?.getBoundingClientRect();
    // The menu, and a player that sticks below it, cover what is under them.
    if (box) window.scrollBy(0, box.top - menuHeight() - (playerEl?.offsetHeight ?? 0) - 6);
  }

  function offsetNow(): number {
    if (playing && cues?.[cur]) return cues[cur].a;
    const words = textEl?.querySelectorAll<HTMLElement>(".w[data-i]") ?? [];
    const { top } = readable();
    const i = firstBelow(words.length, (k) => words[k].getBoundingClientRect().bottom, top + 2);
    return i > 0 ? units[Number(words[i].dataset.i)].start : i < 0 && words.length ? units[Number(words[words.length - 1].dataset.i)].start : 0;
  }

  function mediaNow(): number | null {
    // Without the file here, keep the time another device saved.
    if (!player) return view?.position?.partId === partId ? view.position.mediaMs : null;
    const ms = Math.round(player.currentTime * 1000);
    return ms > 0 ? Math.min(ms, cues?.at(-1)?.end ?? ms) : null;
  }

  function notePlace(stayed = false) {
    if (!view || closed || start !== undefined || !(touched || stayed)) return;
    saver.note({ partId, offset: offsetNow(), mediaMs: mediaNow(), finished: ended });
  }

  function onScroll() {
    if (touched && !looking) looking = requestAnimationFrame(() => ((looking = 0), notePlace()));
  }

  /** Another device saved a place while this text is open: follow it if the learner hasn't done anything here yet. */
  function remotePlace(p: ReadingPosition | null) {
    const old = view?.position;
    if (!view || !p || touched || start !== undefined || p.readAt <= shownPlace) return;
    shownPlace = p.readAt;
    if (old !== p) view = { ...view, position: p };
    if (p.finished) return;
    if (p.partId === partId) {
      if (player && p.mediaMs) player.currentTime = p.mediaMs / 1000;
      void place();
    } else {
      toast(`You were last in ${p.partTitle ?? `part ${p.partIndex + 1}`} on another device`, "info", { label: "Go there", run: () => !closed && onOpen(p.partId) });
    }
  }
  let shownPlace = 0;

  /** Scroll just far enough to see `box`; not at all if it is in sight. */
  function bringIntoView(box: DOMRect, smooth: boolean, room = 12) {
    const { top, bottom } = readable();
    const by = scrollFor(box, top, bottom, room);
    if (by) window.scrollBy({ top: by, behavior: smooth && !matchMedia("(prefers-reduced-motion: reduce)").matches ? "smooth" : "instant" });
  }

  /** After a step by key: with some text around the word. */
  async function reveal(i: number) {
    await rendered(); // the word window is there now
    const box = elementOf(i)?.getBoundingClientRect();
    if (box) bringIntoView(box, false, 48);
  }

  /** After a click: only if the word window covers the word. */
  async function uncover(i: number) {
    await rendered();
    const box = elementOf(i)?.getBoundingClientRect();
    if (box) bringIntoView(box, true);
  }

  // Runs after this reader has gone, so it touches only shared state.
  async function undoFinish(undo: string) {
    try {
      const n = await api.undoFinish(undo);
      sync.tick++; // whatever is open now reloads
      toast(n === 1 ? "1 word is new again" : `${n} words are new again`);
    } catch (e) {
      toast(`Could not undo: ${e}`, "error");
    }
  }

  async function finish() {
    if (finishing) return;
    finishing = true;
    reportListening();
    const next = view?.parts[idx + 1];
    try {
      saver.flush();
      const { marked, undo } = await api.finishPart(partId, markKnown, Date.now() - opened);
      saver.stop(); // the place is now the next part
      if (marked && undo) {
        toast(`Marked ${marked} ${marked === 1 ? "word" : "words"} as known`, "info", { label: "Undo", run: () => undoFinish(undo) });
      }
    } catch (e) {
      toast(`Could not finish this part: ${e}`, "error");
      return;
    } finally {
      finishing = false;
    }
    if (closed) return; // the user has already gone elsewhere
    sel = null;
    if (next) onOpen(next.id);
    else onBack();
  }

  /** Sections from lookup providers for the open selection (SPEC §16.8). */
  async function lookupSections(tv: TermView): Promise<LookupSection[]> {
    if (!view || !resolved || !range) return [];
    const toks = (annotated.length ? annotated : view.tokens).slice(units[range.lo].tokenRange[0], units[range.hi].tokenRange[1] + 1);
    const first = toks.find((t) => t.isWord);
    const input = {
      language: view.work.language,
      unit: { text: selectedText, key: tv.key, lemma: first?.lemma, status: tv.term?.status ?? 0 },
      tokens: $state.snapshot(toks) as Token[],
      sentence: sentenceText,
    };
    return extHost.lookup(view.work.language, input, $state.snapshot(resolved) as ResolvedView);
  }

  type Cmd = { ext: ExtInfo; id: string; title: string; action?: boolean };
  function commandsFor(context: "term" | "reader"): Cmd[] {
    const cmds: Cmd[] = (resolved?.active ?? []).flatMap((ext) =>
      ext.contributes.commands
        .filter((c) => c.context === context)
        .map((c) => ({ ext, id: c.id, title: c.title })),
    );
    // Term actions (SPEC §11.1) appear beside the term editor's commands.
    if (context === "term") {
      for (const ext of resolved?.active ?? []) {
        for (const a of ext.contributes.termActions ?? []) cmds.push({ ext, id: a.id, title: a.title, action: true });
      }
    }
    return cmds;
  }

  /** The selected term's whole sentence with its range in the part text, and the cue that covers it (SPEC §11.1). */
  function sentenceInfo() {
    if (!view || !range) return null;
    const su = units.filter((u) => u.sentence === units[range.lo].sentence);
    const raw = su.map((u) => u.text).join("");
    const lead = raw.length - raw.trimStart().length;
    const text = raw.trim();
    const start = su[0].start + lead;
    const end = start + text.length;
    const cue = view.timing?.cues.find((c) => start >= c.a && start < Math.max(c.b, c.a + 1));
    return {
      sentence: { text, start, end },
      // A line without a time of its own (SPEC §8.6) has no sound to give.
      cue: cue && cue.end > cue.start && view.media ? { start: cue.start, end: cue.end, mediaHash: view.media.hash } : undefined,
    };
  }

  async function runCommand(c: Cmd, context: "term" | "reader") {
    if (!view) return;
    if (c.action) {
      const info = sentenceInfo();
      if (!info) return;
      await extHost.runTermAction(c.ext, view.work.language, c.id, {
        term: selectedText,
        language: view.work.language,
        sentence: info.sentence,
        partId,
        workId: view.work.id,
        cue: info.cue,
      });
      return;
    }
    const args =
      context === "term"
        ? { language: view.work.language, text: selectedText, sentence: sentenceText }
        : { language: view.work.language, partId };
    await extHost.runCommand(c.ext, view.work.language, c.id, args);
  }

  // The selection is marked on its own words: asking every word of a long part whether it is selected takes longer than all
  // the rest of opening one. Runs again when new statuses have replaced the classes.
  $effect(() => {
    if (!range) return;
    const marked: Element[] = [];
    for (let i = range.lo; i <= range.hi; i++) {
      const el = units[i].isWord && elementOf(i);
      if (el) marked.push(el);
    }
    for (const el of marked) el.classList.add("sel");
    return () => marked.forEach((el) => el.classList.remove("sel"));
  });
</script>

<svelte:window
  onkeydowncapture={() => (touched = true)}
  onpointerdowncapture={() => (touched = true)}
  onwheel={() => (touched = true)}
  ontouchmove={() => (touched = true)}
  onscroll={onScroll}
  onblur={saver.flush}
  onpagehide={saver.flush}
  onkeydown={onKey}
/>
<svelte:document onvisibilitychange={() => document.hidden && saver.flush()} />
{#if help}<Shortcuts onClose={() => (help = false)} />{/if}
{#if menuAt}
  <Menu
    anchor={menuAt}
    label="More"
    items={[
      ...panels.map(({ ext, panel }) => ({ label: panel.title, checked: showsPanel(ext, panel.id), run: () => togglePanel(ext, panel.id) })),
      ...(canFix ? [{ label: "Fix timing", checked: fixing, run: () => void toggleFixing() }] : []),
      { label: "Commands", detail: "Ctrl/Cmd+K", run: () => palette.toggle() },
      { label: "Keyboard shortcuts", detail: "?", run: () => (help = true) },
    ]}
    onClose={() => (menuAt = null)}
  />
{/if}
{#if listing && view}
  <Parts work={view.work} language={view.work.language} parts={view.parts} place={{ partId, finished: false, readAt: 0 }} onOpen={(id) => id !== partId && onOpen(id)} onClose={() => (listing = false)} />
{/if}

{#if error}
  <p class="error">{error}</p>
  <button onclick={onBack}>Back</button>
{:else if langdataId}
  <LangData id={langdataId} />
  <button onclick={onBack}>Back</button>
{:else if view}
  <div class="layout" class:room class:media={!!view.media} class:paneled={!!openPanelRef} style:--keyboard={`${keyboard.height}px`} style:--covered={`${keyboard.cover}px`} bind:this={layoutEl}>
    <div class="main">
      <header>
        <button class="quiet icon" aria-label="Back to {from}" title="Back to {from}" onclick={onBack}><Icon name="back" /></button>
        <div class="names" lang={language?.id}>
          <strong title={view.work.title}>{view.work.title}</strong>
          {#if about}<span class="small muted" title={about}>{about}</span>{/if}
        </div>
        {#each panels as { ext, panel } (ext.id + panel.id)}
          <button class="quiet small beside" aria-pressed={showsPanel(ext, panel.id)} onclick={() => togglePanel(ext, panel.id)}>{panel.title}</button>
        {/each}
        {#if view.parts.length > 1}
          <div class="parts" role="group" aria-label="Parts">
            <button class="quiet icon" aria-label="Previous part" title="Previous part" disabled={idx <= 0} onclick={() => onOpen(view!.parts[idx - 1].id)}><Icon name="back" /></button>
            <button class="quiet small count" aria-haspopup="dialog" title="All parts" onclick={() => (listing = true)}>{idx + 1} of {view.parts.length}</button>
            <button class="quiet icon next" aria-label="Next part" title="Next part" disabled={idx >= view.parts.length - 1} onclick={() => onOpen(view!.parts[idx + 1].id)}><Icon name="back" /></button>
          </div>
        {/if}
        <button class="quiet icon" aria-haspopup="menu" aria-label="More" onclick={(e) => (menuAt = e.currentTarget)}><Icon name="more" /></button>
      </header>

      {#snippet unitView(u: Unit, i: number)}{#if u.isWord}{@const h = hints[i]}<span
            class={`w s${u.status}`}
            style={hintStyle(h)}
            title={h?.tooltip}
            data-i={i}
            >{#if h?.rubySegments}{#each h.rubySegments as seg}{#if seg.rt}<ruby>{seg.base}<rt>{seg.rt}</rt></ruby>{:else}{seg.base}{/if}{/each}{:else if h?.ruby}<ruby>{u.text}<rt>{h.ruby}</rt></ruby>{:else}{u.text}{/if}{#each h?.badges ?? [] as b}<sup
                class="badge"
                style={b.role ? `color: var(--role-${b.role})` : ""}>{b.text}</sup
              >{/each}</span
          >{:else}<span class="nw" data-i={i}>{u.text}</span>{/if}{/snippet}

      {#if view.media}
        <div class="player" class:film={view.media.video && view.media.present} bind:this={playerEl}>
          {#if !view.media.present}
            <p class="error">
              {view.media.onDevice ? `On ${view.media.onDevice}, not downloaded.` : "This file is on another paired device and hasn't been downloaded here."}
              <button disabled={downloading} onclick={() => downloadNow(view!.media!.hash)}>{downloading ? "Downloading…" : "Download now"}</button>
            </p>
            {#if downloadError}<p class="error">{downloadError}</p>{/if}
          {:else}
            {#if view.media.video}
              <!-- svelte-ignore a11y_media_has_caption -->
              <video
                bind:this={player}
                use:stopsWithPage
                src={mediaUrl(view.media.hash)}
                controls
                playsinline
                preload="metadata"
                onfocus={letGo}
                onplay={onPlay}
                onpause={onPause}
                onended={onEnded}
                ontimeupdate={onTime}
                ondurationchange={onTime}
                onseeked={tick}
                onloadedmetadata={onLoaded}
                onerror={onMediaError}
              ></video>
            {:else}
              <!-- svelte-ignore a11y_media_has_caption -->
              <audio
                bind:this={player}
                use:stopsWithPage
                src={mediaUrl(view.media.hash)}
                controls
                preload="metadata"
                onfocus={letGo}
                onplay={onPlay}
                onpause={onPause}
                onended={onEnded}
                ontimeupdate={onTime}
                ondurationchange={onTime}
                onseeked={tick}
                onloadedmetadata={onLoaded}
                onerror={onMediaError}
              ></audio>
            {/if}
            <!-- In a wide window the file's own controls are beside these. On a phone there are only these, to leave room for the text. -->
            <div class="controls" class:uncued={!cues}>
              {#if cues}<button class="icon" onclick={() => step(-1)} aria-label="Previous sentence" title="Previous sentence" disabled={cues.length < 2}><Icon name="previous" /></button>{/if}
              <button class="icon phone" aria-label={playing ? "Pause" : "Play"} onclick={playPause}><Icon name={playing ? "pause" : "play"} /></button>
              {#if cues}
                <button class="icon" onclick={() => step(1)} aria-label="Next sentence" title="Next sentence" disabled={cues.length < 2}><Icon name="next" /></button>
                <button class="icon" aria-label="Repeat the sentence" title="Repeat the sentence" aria-pressed={repeat} onclick={toggleRepeat}><Icon name="repeat" /></button>
              {/if}
              <select aria-label="Speed" title="Speed" bind:value={rate}>
                {#each [0.5, 0.75, 1, 1.25, 1.5] as r}<option value={r}>{r}×</option>{/each}
              </select>
              {#if canFix}<button class="small fix" aria-pressed={fixing} title="When the text and the audio don't match" onclick={toggleFixing}>Fix timing</button>{/if}
              {#if !view.media.video}<span class="phone small muted time">{clock(at * 1000)}</span>{/if}
            </div>
            {#if !view.media.video}
              <input
                class="phone seek"
                type="range"
                aria-label="Position"
                aria-valuetext="{clock(at * 1000)} of {clock(length * 1000)}"
                min="0"
                max={length || 1}
                step="0.1"
                value={at}
                oninput={(e) => player && (player.currentTime = +e.currentTarget.value)}
                onpointerup={(e) => e.currentTarget.blur()}
              />
            {/if}
            {#if playError}<p class="error">{playError}</p>{/if}
            {#if fixing}
              <div class="fixing small">
                <span role="status">{moveNote || "When you hear a line begin, press “Starts now” on it. That line and all after it move; the ones before stay."}</span>
                {#if view.timingUndo}<button disabled={moving} onclick={() => moved(api.undoTiming(partId).then(() => "Undone."))}>Undo</button>{/if}
                <button onclick={toggleFixing}>Done</button>
              </div>
            {/if}
          {/if}
        </div>
      {/if}

      {#if needsTranscript || myJob}
        <div class="transcribe">
          {#if myJob}
            <div class="row">
              <span class="grow">{myJob.extName}: {myJob.message}</span>
              <button onclick={() => cancelTranscribe(extHost, myJob.mediaHash)} disabled={myJob.cancelled}>Cancel</button>
            </div>
            <progress max="1" value={myJob.fraction}></progress>
          {:else if transcribers.length}
            <p>This audio has no text yet.</p>
            <div class="row">
              {#if transcribers.length > 1}
                <select bind:value={transcriberChoice}>
                  {#each transcribers as t (t.ext.id + t.id)}<option value={`${t.ext.id}/${t.id}`}>{t.title}</option>{/each}
                </select>
              {/if}
              <button class="primary" onclick={startTranscribe}>Transcribe{transcribers.length === 1 ? ` with ${transcribers[0].title}` : ""}</button>
            </div>
          {:else}
            <p class="muted">This audio has no text yet. Install a transcriber (for example Whisper, under Settings → Transcription) to write it.</p>
          {/if}
          {#if transcribeError}<p class="error">{transcribeError}</p>{/if}
        </div>
      {/if}

      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="text" class:cued={!!cues} class:cjk={language?.spaceless} lang={language?.id} bind:this={textEl} dir={view.rtl ? "rtl" : "ltr"} onmouseup={onPointerUp}>
        {#if cues}
          {#each cues as c, k}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="cue" class:cur={k === cur} data-cue={k} onclick={(e) => cueClick(e, k)}>
              <button class="cue-play" aria-label={`Play from ${clock(c.start)}`} onclick={() => seek(k)}>▶ {clock(c.start)}</button>
              <span class="ctext">{#each groups[k] as i}{@render unitView(units[i], i)}{/each}</span>
              {#if fixing}
                <button class="cue-now" aria-disabled={moving} onpointerdown={() => (pressedAt = player?.currentTime ?? null)} onclick={(e) => startsNow(e, k)}>Starts now</button>
              {:else}
                {#each cueActions as { ext, a } (ext.id + a.id)}
                  <button class="cue-action" onclick={(e) => (e.stopPropagation(), runCueAction(ext, a.command, k))}>{a.title}</button>
                {/each}
                {#if k === cur && canFix}<button class="cue-action fix-here" onclick={(e) => (e.stopPropagation(), void toggleFixing())}>Fix timing</button>{/if}
              {/if}
            </div>
          {/each}
        {:else}
          {#each units as u, i}{@render unitView(u, i)}{/each}
        {/if}
      </div>

      {#if idx === view.parts.length - 1 && (view.work.attribution || view.work.sourceLicense)}
        <p class="attribution muted">
          Source: {view.work.attribution ?? view.work.author ?? ""}{view.work.sourceLicense && view.work.sourceLicense !== "unknown" ? ` (${view.work.sourceLicense})` : ""}
          {#if view.work.sourceUrl}<button class="link" onclick={() => api.openUrl(view!.work.sourceUrl!)}>{view.work.sourceUrl}</button>{/if}
        </p>
      {/if}

      <div class="row bar">
        <button disabled={idx <= 0} onclick={() => onOpen(view!.parts[idx - 1].id)}>‹ Previous</button>
        <div class="row finish">
          <label class="row">
            <input type="checkbox" bind:checked={markKnown} onchange={() => localStorage.setItem(MARK_KNOWN, markKnown ? "yes" : "no")} />
            Mark remaining new words as known
          </label>
          <button class="primary" disabled={finishing} onclick={finish}>Finish part ✓</button>
        </div>
        <button disabled={idx >= view.parts.length - 1} onclick={() => onOpen(view!.parts[idx + 1].id)}>Next ›</button>
      </div>
    </div>

    {#if openPanelRef}
      <aside class="panel docked" class:behind={wordOpen && front === "word"} bind:this={panelEl}>
        <PanelHost
          ext={openPanelRef.ext}
          panelId={openPanelRef.panelId}
          language={view.work.language}
          refresh={refreshPanels}
          onClose={() => (openPanelRef = null)}
        />
      </aside>
    {/if}
    {#if wordOpen && language}
      <aside class="editor docked" class:behind={openPanelRef && front === "panel"} aria-label="Word" bind:this={wordEl}>
        {#key selGen}
          <TermEditor
            bind:this={editor}
            {language}
            {passing}
            text={detached?.text ?? selectedText}
            {scanText}
            {lookupSections}
            commands={detached ? [] : commandsFor("term")}
            onCommand={(c) => runCommand(c, "term")}
            onSaved={load}
            onClose={closeWord}
            onExtend={detached ? undefined : extend}
          />
        {/key}
      </aside>
    {/if}
  </div>
{/if}

<style>
  .cue-action {
    min-height: 32px;
    margin-left: 0.4rem;
    font-size: 0.78rem;
    padding: 0.1rem 0.5rem;
  }
  .transcribe {
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.5rem 0.7rem;
    margin: 0.5rem 0;
  }
  .transcribe progress {
    width: 100%;
  }
  .layout {
    /* The word window's height is the same for every word, so nothing moves while results arrive or from word to word. */
    --word-h: clamp(208px, 36dvh, 340px);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--sp-5);
  }
  .layout.room {
    padding-bottom: var(--word-h);
  }
  .docked {
    background: var(--panel);
  }
  .editor {
    position: fixed;
    left: var(--frame-left);
    right: 0;
    bottom: var(--frame-bottom);
    height: var(--word-h);
    z-index: 5;
    padding: 0 max(var(--sp-5), env(safe-area-inset-right, 0px)) 0 max(var(--sp-5), env(safe-area-inset-left, 0px));
    border-top: 1px solid var(--ctl-line);
  }
  .text {
    scroll-margin-top: var(--frame-top);
    white-space: pre-wrap;
    font: 1.3rem / 1.9 var(--read);
    max-width: 760px;
    margin: var(--sp-4) auto;
    user-select: text;
  }
  .text button {
    font-family: var(--ui);
  }
  /* The reading font has no letters of these languages. */
  .text:is(:lang(ja), :lang(ko), :lang(zh)) {
    font-family: var(--ui);
  }
  /* SPEC §16.9: no inter-word spaces are added for CJK, and line breaks follow strict rules. */
  .text.cjk,
  .text:lang(ko) {
    line-break: strict;
  }
  .text:lang(ko) {
    word-break: keep-all;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    margin: calc(-1 * var(--sp-3)) 0 0 calc(-1 * var(--sp-2));
    padding-bottom: var(--sp-1);
    border-bottom: 1px solid var(--border);
  }
  .names {
    flex: 1;
    min-width: 0;
    margin: 0 var(--sp-2);
  }
  .names > * {
    display: block;
    line-height: 20px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .parts {
    display: flex;
    align-items: center;
    flex: none;
  }
  .count {
    padding: 0 var(--sp-1);
    white-space: nowrap;
  }
  .next :global(svg) {
    transform: scaleX(-1);
  }
  .player {
    position: sticky;
    top: var(--frame-top);
    z-index: 4;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2) var(--sp-3);
    background: var(--bg);
    padding: var(--sp-2) 0;
    border-bottom: 1px solid var(--border);
  }
  .player audio {
    flex: 1 1 16rem;
    height: 40px;
  }
  /* A video and its buttons side by side. */
  .film:not(:has(.error)) {
    flex-wrap: nowrap;
  }
  .player video {
    flex: 1 1 0;
    min-width: 0;
    background: #000;
    /* With the word window open there are still some lines of text to read. */
    max-height: clamp(110px, calc(100dvh - var(--frame-top) - var(--word-h) - 220px), 40dvh);
  }
  .film:has(.error) video {
    flex-basis: 100%;
  }
  .film {
    --beside: 116px;
  }
  .film .controls {
    flex: 0 0 var(--beside);
    flex-wrap: wrap;
    justify-content: center;
  }
  .player p {
    flex-basis: 100%;
    margin: 0;
  }
  .controls {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
  }
  .controls select {
    padding: 0 16px 0 var(--sp-1);
    background-position: right 3px center;
  }
  .phone,
  .uncued,
  .fix-here {
    display: none;
  }
  .fixing {
    display: flex;
    flex: 1 0 100%;
    align-items: center;
    gap: var(--sp-2);
  }
  .fixing span {
    flex: 1;
  }
  .film:has(.fixing) {
    flex-wrap: wrap;
  }
  .film:has(.fixing) video {
    flex-basis: calc(100% - var(--beside) - var(--sp-3));
  }
  .cue-now {
    flex: none;
    min-height: 32px;
    padding: 0 var(--sp-2);
    font-size: var(--t-xs);
  }
  .text.cued {
    white-space: normal;
  }
  .cue {
    display: flex;
    gap: 0.6rem;
    align-items: baseline;
    padding: 0.1rem 0.4rem;
    border-radius: 6px;
    border-left: 3px solid transparent;
    cursor: default;
  }
  .cue.cur {
    background: var(--panel);
    border-left-color: var(--accent);
  }
  .cue-play {
    flex: none;
    min-height: 32px;
    font-size: 0.7rem;
    min-width: 4.2rem;
    padding: 0.1rem 0.3rem;
    opacity: 0.7;
  }
  .ctext {
    flex: 1;
  }
  @media (max-width: 40rem) {
    /* The sentence has the whole width; its buttons share a line above it. */
    .cue {
      flex-wrap: wrap;
      align-items: center;
      gap: 0 var(--sp-1);
      padding: 0 var(--sp-2) var(--sp-2);
    }
    .ctext {
      order: 1;
      flex-basis: 100%;
    }
    .cue-play,
    .cue-action {
      position: relative;
      min-width: 0;
      margin: 0;
      padding: 0 var(--sp-2);
      border: 0;
      background: none;
      color: var(--muted);
      font-size: var(--t-xs);
    }
    .cue-play {
      margin-left: calc(-1 * var(--sp-2));
    }
    .fix {
      display: none;
    }
    .fix-here {
      display: block;
      margin-left: auto;
    }
    .fixing {
      flex-wrap: wrap;
      justify-content: flex-end;
      gap: var(--sp-1) var(--sp-2);
    }
    .fixing span {
      flex-basis: 100%;
      min-height: 2lh; /* the next message mostly fits, so the text stays where it is */
    }
    .cue-now {
      min-height: 44px;
      margin-left: auto;
      padding: 0 var(--sp-3);
    }
    /* Taller to the finger than to the eye. */
    .cue-play::after,
    .cue-action::after {
      content: "";
      position: absolute;
      inset: -6px 0;
    }
  }
  .w {
    cursor: pointer;
    border-radius: 3px;
    padding: 0 1px;
  }
  @media (hover: hover) {
    .w:hover {
      outline: 1px solid var(--accent);
    }
  }
  .s0 {
    background: var(--s0);
  }
  .s1 {
    background: var(--s1);
  }
  .s2 {
    background: var(--s2);
  }
  .s3 {
    background: var(--s3);
  }
  .s4 {
    background: var(--s4);
  }
  .s5 {
    background: var(--s5);
  }
  .s98 {
    text-decoration: underline dotted var(--muted);
  }
  .w:global(.sel) {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .bar {
    justify-content: space-between;
  }
  /* Where the window is narrow the panels are only in the menu. */
  .beside {
    flex: none;
  }
  @media (max-width: 899px) {
    .beside {
      display: none;
    }
  }
  .badge {
    font-size: 0.6em;
    margin-left: 1px;
    font-weight: 600;
  }
  ruby rt {
    font-size: 0.55em;
  }
  .attribution {
    font-size: 0.85rem;
    margin: 0.8rem 0 0;
    word-break: break-all;
  }
  .attribution .link {
    border: none;
    background: none;
    color: var(--accent);
    padding: 0;
    text-decoration: underline;
    cursor: pointer;
  }
  .finish {
    justify-content: center;
  }
  @media (max-width: 40rem) {
    /* Its own line, above Previous and Next. */
    .finish {
      order: -1;
      flex-basis: 100%;
    }
  }
  .finish input {
    width: 1.1rem;
    height: 1.1rem;
  }
  /* Beside the text and above the word window, whether that is open or not: opening a word changes neither. */
  @media (min-width: 900px) {
    .layout.paneled {
      grid-template-columns: minmax(0, 1fr) 22rem;
    }
    :global(:root main.reading:has(.paneled)) {
      --width: 1200px;
    }
    .panel {
      position: sticky;
      top: calc(var(--frame-top) + var(--sp-4));
      align-self: start;
      height: calc(100dvh - var(--frame-top) - var(--word-h) - 2 * var(--sp-4));
      padding: var(--sp-3);
      border: 1px solid var(--border);
      border-radius: var(--r-box);
    }
  }
  @media (max-width: 899px) {
    .panel {
      position: fixed;
      left: var(--frame-left);
      right: 0;
      bottom: var(--frame-bottom);
      height: var(--word-h);
      z-index: 5;
      padding: var(--sp-3) var(--sp-4);
      border-top: 1px solid var(--ctl-line);
    }
    .behind {
      visibility: hidden;
    }
  }
  /* A sheet from the bottom edge that leaves the word in sight, above the on-screen keyboard. */
  @media (max-width: 760px) {
    header {
      margin: 0 calc(-1 * var(--sp-3)) 0 calc(-1 * var(--sp-3));
      padding: 0;
    }
    .names {
      margin: 0;
    }
    .count {
      min-width: 44px;
      font-size: var(--t-xs);
      padding: 0;
    }
    /* The app's own small controls in place of the browser's large ones; a video lies beside them. */
    .player {
      gap: 0 var(--sp-2);
      padding: var(--sp-1) 0;
    }
    .player audio {
      display: none;
    }
    .controls.uncued,
    .controls {
      display: flex;
      flex: 1;
    }
    button.phone {
      display: inline-grid;
    }
    span.phone {
      display: block;
      margin-left: auto;
    }
    .seek {
      display: block;
      flex: 1 0 100%;
      height: 28px;
      min-height: 0;
      margin: 0;
      padding: 0;
      accent-color: var(--accent);
    }
    .film video {
      max-height: 96px;
    }
    .film {
      --beside: 140px;
    }
    .layout {
      --word-h: calc((100dvh - var(--keyboard, 0px)) * 0.54);
    }
    .layout.media {
      --word-h: calc((100dvh - var(--keyboard, 0px)) * 0.46);
    }
    .docked {
      bottom: var(--covered, 0px);
      border: none;
      border-radius: 16px 16px 0 0;
      box-shadow: var(--shadow);
      overflow: auto;
      overscroll-behavior: contain;
    }
    .editor {
      padding: 0;
    }
  }
  /* The title needs the room; the count opens the list of parts. */
  @media (max-width: 370px) {
    .parts .icon {
      display: none;
    }
  }
</style>
