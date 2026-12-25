<script lang="ts" module>
  /** Saves run one after another, and opening a word waits for them, so moving on quickly never shows or saves old values. */
  let queue: Promise<unknown> = Promise.resolve();
</script>

<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { toast } from "./notify.svelte";
  import { api, lookupHref, STATUSES, statusLabel, type DictResult, type Language, type ScanResult, type Term, type TermView } from "./api";
  import type { LookupSection } from "./ext/types";
  import DictEntry from "./DictEntry.svelte";
  import PitchGraph from "./PitchGraph.svelte";
  import { sync } from "./sync.svelte";
  import * as drafts from "./term-draft";
  import { sameTerm, withSense } from "./words";

  let { language, text, sentence, scanText = "", passing = false, lookupSections, commands, onCommand, onSaved, onClose, onExtend }: {
    language: Language;
    text: string;
    sentence: string;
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
    onExtend: (side: "left" | "right") => void;
  } = $props();

  let tv = $state<TermView | null>(null);
  let scan = $state<ScanResult[]>([]);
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
    if (text === newParent) newParent = "";
  }
  function removeParent(text: string) {
    draft = drafts.removeParent(draft, text);
    edited();
  }
  /** Dictionary forms that could be the parent but aren't one yet. */
  const suggestions = $derived((tv?.forms ?? []).filter((f) => !parents.some((p) => sameTerm(p, f.term))));

  const useDefinition = (sense: string) => write("translation", withSense(draft.now.translation, sense));
</script>

<div class="head row">
  <h3 lang={language.id}>{tv?.text ?? text}</h3>
  <button onclick={onClose} aria-label="Close">✕</button>
</div>
{#if tv?.seenAs}<p class="muted small">seen as <span lang={language.id}>{tv.seenAs}</span></p>{/if}
{#each tv?.forms ?? [] as f (f.term)}<p class="form" lang={language.formWording}>{f.description}</p>{/each}
{#if tv && tv.wordCount > 1}<p class="muted">Phrase of {tv.wordCount} words</p>{/if}
<p class="sentence muted">{sentence}</p>
<div class="row">
  <button onclick={() => onExtend("left")} title="Add the previous word">‹ word</button>
  <button onclick={() => onExtend("right")} title="Add the next word">word ›</button>
</div>

<div class="statuses">
  {#each STATUSES as s}
    <button class:active={status === s} class={`b s${s}`} onclick={() => save(s)} title={statusLabel(s)}>{s}</button>
  {/each}
</div>
<p class="muted small">{statusLabel(status)}</p>

<label>
  Translation
  <textarea rows="2" bind:this={field} readonly={loading} bind:value={() => draft.now.translation, (v) => write("translation", v)} onblur={left}></textarea>
</label>
<label>
  Notes
  <textarea rows="2" bind:this={notesField} readonly={loading} bind:value={() => draft.now.notes, (v) => write("notes", v)} onblur={left}></textarea>
</label>
<div>
  Parents
  <div class="row chips">
    {#each parents as p (p)}
      <span class="chip" class:proposed={p === draft.proposed}><span lang={language.id}>{p}</span> <button class="x" aria-label={`Remove ${p}`} onclick={() => removeParent(p)}>✕</button></span>
    {/each}
    {#each suggestions as f (f.term)}
      <button class="chip suggestion" title={f.description} onclick={() => addParent(f.term)}>＋ <span lang={language.id}>{f.term}</span></button>
    {/each}
  </div>
  {#if draft.proposed}<p class="muted small">Saved with the word when you pick a status.</p>{/if}
  <div class="row">
    <input
      placeholder="Add parent term"
      bind:value={newParent}
      oninput={edited}
      onkeydown={(e) => e.key === "Enter" && (e.preventDefault(), addParent())}
    />
    <button onclick={() => addParent()}>Add</button>
  </div>
</div>
<div class="row actions">
  <button class="primary" disabled={!tv || saveState === "saving"} onclick={() => save()}>Save</button>
  <span class="saved" role="status">{saveState === "saved" ? "✓ Saved" : saveState === "saving" ? "Saving…" : ""}</span>
</div>
{#if error}<p class="error" role="alert">{error}</p>{/if}

{#if commands.length}
  <div class="row links">
    {#each commands as c (c.ext.id + c.id)}
      <button onclick={() => run(c)} title={c.ext.name}>{c.title}</button>
    {/each}
  </div>
{/if}

{#if language.lookupUrls.length}
  <div class="row links">
    {#each language.lookupUrls as l (l.name)}
      <button onclick={() => api.openUrl(lookupHref(l.url, tv?.text ?? text)).catch((e) => (error = String(e)))}>{l.name} ↗</button>
    {/each}
  </div>
{/if}

{#each sections as sec (sec.title)}
  <div class="dict">
    <div class="muted small">{sec.title}</div>
    {#each sec.items as it, k (k)}
      {#if it.kind === "text"}
        <div style={it.role ? `color: var(--role-${it.role})` : ""}>{it.text}</div>
      {:else if it.kind === "kv"}
        <div><span class="muted">{it.label}</span> {it.text}</div>
      {:else if it.kind === "pitch"}
        <PitchGraph reading={it.reading} downstep={it.downstep} />
      {:else if it.kind === "link"}
        <button class="linkbtn" onclick={() => api.openUrl(it.url).catch((e) => (error = String(e)))}>{it.label} ↗</button>
      {/if}
    {/each}
  </div>
{/each}

{#if scan.length}
  <div class="dict">
    {#each scan as r, i (i)}
      <div class="entry">
        <div class="muted small" lang={language.id}>
          {r.matched}{#if r.reasons.length} ← {r.lemma} ({r.reasons.join(", ")}){/if}
        </div>
        {#each r.entries as e, j (j)}
          <DictEntry entry={e} language={language.id} onUse={useDefinition} />
        {/each}
      </div>
    {/each}
  </div>
{:else if tv && (tv.entries.length || tv.forms.length)}
  <div class="dict">
    {#if tv.headword}{@render own(tv.entries)}{/if}
    {#each tv.forms as f (f.term)}
      {#if tv.headword || tv.forms.length > 1}<div class="muted small" lang={language.formWording}>{f.description}</div>{/if}
      {@render own(f.entries)}
      {#if !f.entries.length}<p class="muted small">No definition of <span lang={language.id}>{f.term}</span> in your dictionaries.</p>{/if}
    {/each}
    {#if !tv.headword}{@render own(tv.entries)}{/if}
  </div>
{/if}

{#snippet own(entries: DictResult[])}
  {#each entries as r, i (i)}
    <div class="entry"><DictEntry entry={r} language={language.id} onUse={useDefinition} /></div>
  {/each}
{/snippet}

<style>
  .head {
    justify-content: space-between;
  }
  h3 {
    margin: 0;
  }
  .sentence {
    font-size: 0.85rem;
    margin: 0.4rem 0;
  }
  .small {
    font-size: 0.8rem;
    margin: 0.2rem 0 0.6rem;
  }
  label {
    display: block;
    margin-bottom: 0.5rem;
  }
  textarea {
    width: 100%;
    display: block;
  }
  .statuses {
    display: flex;
    gap: 0.3rem;
    margin-top: 0.6rem;
    flex-wrap: wrap;
  }
  .b {
    min-width: 2.2rem;
  }
  .b.active {
    outline: 2px solid var(--accent);
    font-weight: bold;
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
  .chips {
    margin: 0.3rem 0;
  }
  .chip {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 0 0.5rem;
  }
  .chip.proposed,
  .chip.suggestion {
    border-style: dashed;
  }
  .form {
    margin: 0.1rem 0;
    font-size: 0.9rem;
  }
  .x {
    border: none;
    padding: 0 0.3rem;
    background: transparent;
  }
  .saved {
    color: var(--role-info);
    font-size: 0.9rem;
  }
  .actions,
  .links {
    margin: 0.6rem 0;
  }
  .dict {
    border-top: 1px solid var(--border);
    margin-top: 0.6rem;
    padding-top: 0.4rem;
  }
  .entry {
    margin-bottom: 0.7rem;
  }
  .linkbtn {
    margin: 0.2rem 0.3rem 0.2rem 0;
  }
</style>
