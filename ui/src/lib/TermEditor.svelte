<script lang="ts" module>
  /** Saves run one after another, and opening a word waits for them, so moving on quickly never shows or saves old values. */
  let queue: Promise<unknown> = Promise.resolve();
</script>

<script lang="ts">
  import { onDestroy, tick as rendered, untrack } from "svelte";
  import { toast } from "./notify.svelte";
  import { api, lookupHref, statusLabel, type Language, type ScanResult, type Term, type TermView } from "./api";
  import type { LookupSection } from "./ext/types";
  import Icon from "./Icon.svelte";
  import PitchGraph from "./PitchGraph.svelte";
  import Senses from "./Senses.svelte";
  import { sync } from "./sync.svelte";
  import * as drafts from "./term-draft";
  import { sameTerm, withSense } from "./words";

  let { language, text, scanText = "", passing = false, lookupSections, commands, onCommand, onSaved, onClose, onExtend }: {
    language: Language;
    text: string;
    /** Text from the selection's start to the end of its sentence, for conjugation-aware lookup (SPEC §16.6). */
    scanText?: string;
    /** An arrow key is held down: look the word up only if the user stays on it. */
    passing?: boolean;
    /** Sections from lookup providers (SPEC §16.8), asked for once the term is open. */
    lookupSections?: (tv: TermView) => Promise<LookupSection[]>;
    /** `term`-context commands contributed by extensions (SPEC §6.9.7). */
    commands: { id: string; title: string; ext: { id: string; name: string } }[];
    onCommand: (c: { id: string; title: string; ext: any }) => unknown;
    onSaved: () => void;
    onClose: () => void;
    /** Take in the next word on either side. Absent if there is no text around the word. */
    onExtend?: (side: "left" | "right") => void;
  } = $props();

  let tv = $state<TermView | null>(null);
  /** Null until the answer is there. */
  let scan = $state<ScanResult[] | null>(null);
  let sections = $state<LookupSection[]>([]);
  let openGen = 0;
  /** The word shown isn't loaded yet: until then the fields still hold the word before it, or nothing. */
  let loading = $state(true);
  let opening: Promise<TermView | null> = Promise.resolve(null);
  let status = $state(0);
  /** The word as stored and as the user left it: only the difference is saved. */
  let draft = $state.raw(drafts.emptyDraft());
  const parents = $derived(drafts.shownParents(draft));
  /** What saves of this word sent that aren't answered yet. */
  let pending: drafts.Edits[] = [];
  let newParent = $state("");
  let addingParent = $state(false);
  let notesOpen = $state(false);
  let error = $state("");
  /** Feedback of the last save: shown beside the button until the next edit. */
  let saveState = $state<"" | "saving" | "saved">("");
  let loaded = "";

  // Reload when the selection is extended. Only the first load of an editor instance counts as a lookup event.
  $effect(() => {
    const t = text;
    const first = loaded === "";
    const gen = ++openGen;
    loading = true;
    pending = [];
    opening = open(language.id, t, first, untrack(() => passing), gen);
    opening
      .then((v) => {
        if (!v || closed || gen !== openGen) return; // the selection changed again before this answer came
        tv = v;
        status = v.term?.status ?? 0;
        draft = drafts.openDraft(v);
        notesOpen = !!draft.now.notes;
        loading = false;
        error = "";
        saveState = "";
        lookupSections?.(v)
          .then((s) => gen === openGen && (sections = s))
          .catch(() => gen === openGen && (sections = []));
      })
      .catch((e) => gen === openGen && ((error = String(e)), (saveState = "")));
    loaded = t;
  });

  async function open(lang: string, t: string, log: boolean, wait: boolean, gen: number) {
    const before = queue; // taken first: a save of this word may join the queue meanwhile, and that one waits for this
    if (wait) {
      await new Promise((r) => setTimeout(r, 150));
      if ((closed || gen !== openGen) && !saves) return null;
    }
    await before;
    return api.openTerm(lang, t, log);
  }

  // Another device, or an extension, may have changed the open word (SPEC §7).
  let seen = [sync.tick, sync.terms];
  $effect(() => {
    const [tick, terms] = [sync.tick, sync.terms];
    if (tick === seen[0] && terms === seen[1]) return;
    seen = [tick, terms];
    void untrack(refresh);
  });

  let refreshes = 0;
  /** The field with the cursor missed a newer value: look again when the cursor leaves. */
  let missed = false;
  /** Read the open word again, without touching what the user is editing. */
  async function refresh() {
    const [n, gen, lang, t] = [++refreshes, openGen, language.id, text];
    const stale = () => closed || gen !== openGen || n !== refreshes;
    if (!(await opening.catch(() => null))) return;
    let v: TermView;
    let at: number;
    do {
      // A save meanwhile is newer than what was read.
      at = saves;
      await queue;
      if (stale()) return;
      try {
        v = await api.openTerm(lang, t, false);
      } catch {
        return; // the word stays as shown
      }
      if (stale()) return;
    } while (at !== saves);
    const colours = status !== (v.term?.status ?? 0);
    tv = v;
    take(v.term, v.proposedParent);
    if (colours) onSaved();
  }

  function take(term: Term | null, proposal: string | null) {
    const on = document.activeElement;
    const held = on && on === field ? "translation" : on && on === notesField ? "notes" : null;
    const fresh = drafts.fieldsOf(term);
    status = term?.status ?? 0;
    draft = drafts.merge(draft, fresh, proposal, held);
    missed = !!held && draft.now[held] === draft.stored[held] && draft.stored[held] !== fresh[held];
  }
  const left = () => missed && ((missed = false), void refresh());

  $effect(() => {
    const s = scanText;
    if (!language.scanLookup || !s) {
      scan = [];
      return;
    }
    let stale = false;
    api
      .lookupScan(language.id, s)
      .then((r) => !stale && (scan = r))
      .catch(() => !stale && (scan = []));
    return () => (stale = true);
  });

  // Any edit after a save makes "Saved" untrue, also one made while it is being saved.
  let edits = 0;
  const edited = () => {
    edits++;
    if (saveState === "saved") saveState = "";
  };
  let saves = 0;
  let closed = false;
  onDestroy(() => (closed = true));

  /** Returns whether it was saved and is still the word shown. */
  async function save(patchStatus?: number): Promise<boolean> {
    if (error && !tv) return false; // it could not be opened
    const n = ++saves;
    const [lang, asked, gen, early] = [language.id, text, openGen, loading ? opening : null];
    // The user may open another word, or extend this one, before the answer comes.
    const here = () => !closed && gen === openGen;
    if (!early && newParent.trim()) addParent();
    const at = edits;
    const inFlight = pending;
    let word = tv;
    let sent = drafts.editsOf(draft, inFlight);
    if (!early) inFlight.push(sent);
    error = "";
    saveState = "saving";
    try {
      const saving = queue.then(async () => {
        if (early) {
          // A key can come before the word is loaded: save that word with what it has, not what the fields show.
          word = await early;
          if (!word) return null;
          inFlight.push((sent = drafts.editsOf(drafts.openDraft(word))));
        }
        if (!word) return null;
        return api.saveTerm(lang, word.text, { ...sent.patch, status: patchStatus }, sent.parents, [word.key, word.wordCount]);
      });
      queue = saving.catch(() => {});
      const t = await saving;
      if (!t) return false;
      onSaved();
      if (!here()) return false;
      draft = drafts.settle(draft, sent);
      if (n === saves) {
        take(t, null);
        saveState = at === edits ? "saved" : "";
      }
      return true;
    } catch (e) {
      if (!here()) toast(`“${word?.text ?? asked}” was not saved: ${e}`, "error");
      else {
        if (n === saves) saveState = "";
        error = `Not saved: ${e}`;
      }
      return false;
    } finally {
      const i = inFlight.indexOf(sent);
      if (i >= 0) inFlight.splice(i, 1);
    }
  }

  /** For the keyboard: the same as clicking a status button. */
  export const setStatus = (s: number) => save(s);
  export function editTranslation() {
    field?.focus();
    field?.setSelectionRange(field.value.length, field.value.length);
  }
  let field = $state<HTMLTextAreaElement>();
  let notesField = $state<HTMLTextAreaElement>();

  /** Run an extension's command on the saved word. What it changes comes back through `sync.terms`. */
  async function run(c: (typeof commands)[number]) {
    if (await save()) await onCommand(c);
  }

  function write(f: drafts.TextField, value: string) {
    draft = { ...draft, now: { ...draft.now, [f]: value } };
    edited();
  }
  function addParent(text = newParent) {
    draft = drafts.addParent(draft, text);
    edited();
    if (text === newParent) [newParent, addingParent] = ["", false];
  }
  function removeParent(text: string) {
    draft = drafts.removeParent(draft, text);
    edited();
  }
  const isParent = (term: string) => parents.some((p) => sameTerm(p, term));
  const toggleParent = (term: string) => (isParent(term) ? removeParent(parents.find((p) => sameTerm(p, term))!) : addParent(term));
  const forms = $derived(tv?.forms ?? []);
  /** Parents that aren't among the dictionary forms shown. */
  const others = $derived(parents.filter((p) => !forms.some((f) => sameTerm(p, f.term))));

  function openNotes() {
    notesOpen = true;
    void rendered().then(() => (notesField?.focus(), notesField?.scrollIntoView({ block: "nearest" })));
  }
  const focusNow = (el: HTMLElement) => el.focus();

  const useDefinition = (sense: string) => write("translation", withSense(draft.now.translation, sense));
</script>

<!-- Three columns side by side in the docked window; one below the other on a phone (SPEC §8.5). -->
<div class="cols">
  <div class="col word">
    <div class="head">
      <h3 lang={language.id}>{tv?.text ?? text}</h3>
      <span class="tools">
        {#if onExtend}
          <button class="quiet ib" onclick={() => onExtend("left")} title="Add the previous word" aria-label="Add the previous word">‹＋</button>
          <button class="quiet ib" onclick={() => onExtend("right")} title="Add the next word" aria-label="Add the next word">＋›</button>
        {/if}
        <button class="quiet ib" onclick={onClose} title="Close (Esc)" aria-label="Close"><Icon name="close" /></button>
      </span>
    </div>
    <!-- Nothing until the word is loaded, then all of it: what is on screen never moves. -->
    {#if tv}
      <div class="about">
        {#if tv.seenAs}<p class="muted">seen as <span lang={language.id}>{tv.seenAs}</span></p>{/if}
        {#if tv.wordCount > 1}<p class="muted">Phrase of {tv.wordCount} words</p>{/if}
        {#if forms.length === 1}
          <p>
            {#if !tv.headword}Dictionary form <i lang={language.id}>{forms[0].term}</i><br />{/if}
            <span class="muted" lang={language.formWording}>{tv.headword ? forms[0].description : forms[0].relation}</span>
          </p>
        {:else if forms.length}
          <p>Could be a form of {forms.length} words. Choose the parent:</p>
          <div class="choice">
            {#each forms as f (f.term)}
              <button aria-pressed={isParent(f.term)} onclick={() => toggleParent(f.term)}>
                <b lang={language.id}>{f.term}</b> <span class="muted" lang={language.formWording}>{f.relation}</span>
              </button>
            {/each}
          </div>
        {/if}
        <div class="row chips">
          <span class="muted">{forms.length > 1 && !others.length ? "Other parent" : others.length > 1 ? "Parents" : "Parent"}</span>
          {#if forms.length === 1}
            {@const on = isParent(forms[0].term)}
            <button class="chip" class:proposed={!!draft.proposed} aria-pressed={on} title={on ? "Take this parent away" : "Make this the parent"} onclick={() => toggleParent(forms[0].term)}>
              <span lang={language.id}>{forms[0].term}</span> <Icon name={on ? "check" : "plus"} />
            </button>
          {/if}
          {#each others as p (p)}
            <button class="chip" class:proposed={p === draft.proposed} aria-pressed="true" title="Take this parent away" aria-label={`Remove ${p}`} onclick={() => removeParent(p)}>
              <span lang={language.id}>{p}</span> <Icon name="close" />
            </button>
          {/each}
          {#if addingParent}
            <input
              class="grow"
              placeholder="Parent, then Enter"
              aria-label="Add a parent"
              lang={language.id}
              {@attach focusNow}
              bind:value={newParent}
              oninput={edited}
              onkeydown={(e) => e.key === "Enter" && (e.preventDefault(), addParent())}
              onblur={() => !newParent.trim() && (addingParent = false)}
            />
          {:else}
            <button class="quiet ib" title="Add a parent" aria-label="Add a parent" onclick={() => (addingParent = true)}><Icon name="plus" /></button>
          {/if}
        </div>
        {#if draft.proposed}<p class="muted note">Saved when you pick a status.</p>{/if}
      </div>
    {/if}
    {#if sections.length}
      <div class="sections">
        {#each sections as sec (sec.title)}
          <div class="muted">{sec.title}</div>
          {#each sec.items as it, k (k)}
            {#if it.kind === "text"}
              <div style={it.role ? `color: var(--role-${it.role})` : ""}>{it.text}</div>
            {:else if it.kind === "kv"}
              <div><span class="muted">{it.label}</span> {it.text}</div>
            {:else if it.kind === "pitch"}
              <PitchGraph reading={it.reading} downstep={it.downstep} />
            {:else if it.kind === "link"}
              <button onclick={() => api.openUrl(it.url).catch((e) => (error = String(e)))}>{it.label} ↗</button>
            {/if}
          {/each}
        {/each}
      </div>
    {/if}
  </div>

  <div class="col mine">
    <div class="statuses" role="group" aria-label="Status">
      {#each [1, 2, 3, 4, 5] as s (s)}
        <button class={`s${s}`} aria-pressed={status === s} onclick={() => save(s)} title={statusLabel(s)}>{s}</button>
      {/each}
      <button class="wide" aria-pressed={status === 99} onclick={() => save(99)} title="Mark as known (K)">Known</button>
      <button class="wide" aria-pressed={status === 98} onclick={() => save(98)} title="Ignore this word (X)">Ignore</button>
    </div>
    <label>
      Translation
      <textarea rows="2" placeholder="Type, or press ＋ on a sense" bind:this={field} readonly={loading} bind:value={() => draft.now.translation, (v) => write("translation", v)} onblur={left}
      ></textarea>
    </label>
    <div class="row actions">
      <button class="primary" disabled={(!tv && !!error) || saveState === "saving"} onclick={() => save()}>Save</button>
      {#each commands as c (c.ext.id + c.id)}
        <button onclick={() => run(c)} title={c.ext.name}>{c.title}</button>
      {/each}
      <span class="saved" role="status">{saveState === "saved" ? "✓ Saved" : saveState === "saving" ? "Saving…" : ""}</span>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </div>
    {#if tv}
      <div class="more">
        {#if notesOpen}
          <label>
            Notes
            <textarea rows="2" bind:this={notesField} readonly={loading} bind:value={() => draft.now.notes, (v) => write("notes", v)} onblur={left}></textarea>
          </label>
        {/if}
        <div class="row">
          {#if !notesOpen}<button class="quiet" onclick={openNotes}>Notes</button>{/if}
          {#if status !== 0}<button class="quiet" onclick={() => save(0)}>Mark as new</button>{/if}
          {#each language.lookupUrls as l (l.name)}
            <button class="quiet" onclick={() => api.openUrl(lookupHref(l.url, tv?.text ?? text)).catch((e) => (error = String(e)))}>{l.name} ↗</button>
          {/each}
        </div>
      </div>
    {/if}
  </div>

  <div class="col senses">
    {#if tv && scan}<Senses {tv} {scan} {language} onUse={useDefinition} />{/if}
  </div>
</div>

<style>
  .cols {
    display: grid;
    grid-template-columns: 0.8fr 1.1fr 1.3fr;
    gap: var(--sp-5);
    height: 100%;
    max-width: 1160px;
    margin: 0 auto;
    font-size: var(--t-s);
  }
  /* Each column scrolls by itself, so Save stays while the senses move. */
  .col {
    min-width: 0;
    overflow: auto;
    overscroll-behavior: contain;
    scrollbar-width: thin;
    /* Room for focus rings, which scrolling would cut off. */
    padding: var(--sp-4) var(--sp-1);
  }
  p {
    margin: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
  }
  /* A long word goes above its buttons rather than breaking beside them. */
  .tools {
    display: flex;
    margin-left: auto;
  }
  h3 {
    max-width: 100%;
    margin: 0;
    font: 650 var(--t-xl) / 1.3 var(--read);
    overflow-wrap: break-word;
  }
  h3:is(:lang(ja), :lang(ko), :lang(zh)) {
    font-family: var(--ui);
  }
  .ib {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 32px;
    min-height: 32px;
    padding: 0 var(--sp-1);
    white-space: nowrap;
    color: var(--muted);
  }
  .about,
  .sections {
    margin-top: var(--sp-2);
  }
  .about > * + * {
    margin-top: var(--sp-2);
  }
  .chips {
    gap: var(--sp-1) var(--sp-2);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
    min-height: 32px;
    padding: 0 var(--sp-3);
    border-radius: 16px;
    overflow-wrap: anywhere;
  }
  .chip {
    position: relative;
  }
  /* Taller to the finger than to the eye. */
  .chip::after {
    content: "";
    position: absolute;
    inset: -7px 0;
  }
  .chip :global(svg) {
    width: 14px;
    height: 14px;
  }
  .chip[aria-pressed="false"],
  .chip.proposed {
    border-style: dashed;
  }
  .chips input {
    min-width: 8rem;
    min-height: 32px;
  }
  .about .note {
    margin-top: var(--sp-1);
    font-size: var(--t-xs);
  }
  .choice {
    display: grid;
    gap: var(--sp-1);
  }
  .choice button {
    padding: var(--sp-1) var(--sp-3);
    text-align: left;
  }
  .statuses {
    display: flex;
    gap: var(--sp-1);
  }
  .statuses button {
    flex: 1 1 32px;
    min-width: 0;
    padding: 0;
  }
  .statuses .wide {
    flex-basis: 56px;
  }
  .statuses button[aria-pressed="true"] {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
    font-weight: 700;
  }
  .statuses .s1 {
    background: var(--s1);
  }
  .statuses .s2 {
    background: var(--s2);
  }
  .statuses .s3 {
    background: var(--s3);
  }
  .statuses .s4 {
    background: var(--s4);
  }
  .statuses .s5 {
    background: var(--s5);
  }
  .mine > * + * {
    margin-top: var(--sp-3);
  }
  label {
    display: block;
    color: var(--muted);
  }
  textarea {
    display: block;
    width: 100%;
    color: var(--fg);
    resize: vertical;
  }
  .saved {
    color: var(--ok);
  }
  .actions .error {
    flex-basis: 100%;
  }
  .more button {
    padding: 0 var(--sp-2);
    color: var(--muted);
  }
  .more .row {
    gap: 0;
    margin-left: calc(-1 * var(--sp-2));
  }
  @media (max-width: 1000px) {
    .cols {
      grid-template-columns: 0.9fr 1.2fr 1.2fr;
      gap: var(--sp-4);
    }
    h3 {
      font-size: var(--t-l);
    }
  }
  /* A sheet: one column that scrolls as a whole, with what is needed most first. */
  @media (max-width: 760px) {
    .cols {
      display: flex;
      flex-direction: column;
      gap: var(--sp-3);
      height: auto;
      padding: var(--sp-3) var(--sp-4);
    }
    .col {
      display: contents;
    }
    .cols > .col > :global(*) {
      margin: 0;
    }
    .head {
      align-items: center;
    }
    h3 {
      font-size: var(--t-xl);
    }
    /* The parent beside the form if there is room. */
    .about {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--sp-1) var(--sp-3);
    }
    .about > :global(*) {
      margin: 0;
      flex-basis: 100%;
    }
    .about > p:has(i) {
      flex: 1 1 140px;
    }
    .about > p:has(i) + .chips {
      flex: 0 1 auto;
    }
    .ib {
      min-width: 44px;
      min-height: 44px;
    }
    .sections {
      order: 2;
    }
    .more {
      order: 3;
    }
  }
</style>
