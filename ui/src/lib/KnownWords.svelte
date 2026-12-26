<script lang="ts">
  // Which words does the learner already know (SPEC §3.4)? The steps are in `setup.svelte.ts`.
  import { onMount, tick, untrack } from "svelte";
  import { api, type Language } from "./api";
  import Dialog from "./Dialog.svelte";
  import { langdata, megabytes } from "./langdata-state.svelte";
  import { advice, count, setupFor, type Stage } from "./setup.svelte";

  let { language, onClose }: { language: Language; onClose: () => void } = $props();
  const s = untrack(() => setupFor(language.id));
  const n = (v: number) => v.toLocaleString("en");
  const day = (ms: number) => new Date(ms).toLocaleString("en", { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit", hour12: false });

  const TITLES: Record<Stage, string> = {
    start: "Words you already know",
    check: "Quick check",
    estimate: "Your estimate",
    sweep: "Tap the words you don’t know",
    paste: "Your own list of words",
    preview: "Before anything is saved",
  };
  let listPicker = $state<HTMLInputElement>();
  let wordPicker = $state<HTMLInputElement>();
  let body = $state<HTMLElement>();
  const question = $derived(s.questions[s.at]);
  const page = $derived(s.pages[s.page]);
  const pkg = $derived(s.about?.package);
  const status = $derived(pkg && langdata.get(pkg.id));
  const progress = $derived(pkg && langdata.progress[pkg.id]);
  const problem = $derived(s.error || (pkg && langdata.errors[pkg.id]) || "");
  // Where the learner said yes to too many invented words, and where a page asks for another way on.
  const hint = $derived(page && advice(page, s.unknown, s.page === 0));

  onMount(() => {
    langdata.start();
    void s.refresh();
  });
  $effect(() => {
    if (langdata.tick) untrack(() => void s.refresh());
  });
  // Another step or page: begin at its top, with the keyboard inside the window.
  $effect(() => {
    void [s.stage, s.page, s.pages];
    void tick().then(() => {
      if (!body) return;
      body.closest("dialog")?.scrollTo(0, 0);
      if (!body.contains(document.activeElement) || s.stage !== "check") body.focus({ preventScroll: true });
    });
  });

  const picked = (use: (f: File) => void) => (e: Event & { currentTarget: HTMLInputElement }) => {
    const f = e.currentTarget.files?.[0];
    e.currentTarget.value = "";
    if (f) use(f);
  };
  const useList = (f: File) => void (/\.zip$/i.test(f.name) && pkg ? langdata.importFile(f, pkg.id) : s.useList(f));
  async function readWords(f: File) {
    try {
      s.text = await api.setupReadText(f);
      s.error = "";
    } catch (e) {
      s.error = String(e);
    }
  }
  function key(e: KeyboardEvent) {
    if (s.stage !== "check" || e.repeat || e.ctrlKey || e.metaKey || e.altKey) return;
    const act = ({ ArrowRight: () => s.answer(true), y: () => s.answer(true), ArrowLeft: () => s.answer(false), n: () => s.answer(false), Backspace: s.back } as Record<string, () => unknown>)[
      e.key.length === 1 ? e.key.toLowerCase() : e.key
    ];
    if (!act) return;
    e.preventDefault();
    void act();
  }
</script>

<svelte:window onkeydown={key} />

{#snippet more(words: string[])}{#each words as w, i (i)}{i ? ", " : ""}<span lang={language.id}>{w}</span>{/each}{/snippet}

<Dialog title={TITLES[s.stage]} width="42rem" {onClose} back={s.stage === "start" ? undefined : () => (s.stage = s.stage === "preview" ? s.from : s.stage === "sweep" ? "estimate" : "start")}>
  {#snippet children()}
    <div class="step" bind:this={body} tabindex="-1">
      {#if s.stage === "start"}
        <p>
          The reader shows every word it hasn’t met as new. Tell it which {language.name} words you know, and what stays marked is
          worth looking at. Nothing is saved until you have seen how many words it is, and all of it can be undone.
        </p>
        {#if s.done}<p class="ok" role="status">{s.done}</p>{/if}
        {#if s.about}
          <section class="box">
            <h3>Quick check</h3>
            {#if s.hasList}
              <p>
                About 40 words, from common to rare: do you know them? Some are invented. Then you look through the words around your
                level, 50 at a time.
              </p>
              <div class="row">
                {#if s.pages.length}
                  <button class="primary" disabled={s.busy} onclick={() => (s.stage = "sweep")}>Go on with your pages</button>
                {:else if s.estimate}
                  <button class="primary" disabled={s.busy} onclick={() => (s.stage = "estimate")}>Go on from your estimate</button>
                {:else if s.underway}
                  <button class="primary" disabled={s.busy} onclick={() => (s.stage = "check")}>Go on with the check</button>
                {/if}
                <button class:primary={!s.answers.length} disabled={s.busy} onclick={s.start}>
                  {s.answers.length ? "Start again" : s.reading ? "Reading the word list…" : "Start"}
                </button>
              </div>
              <div class="small muted source">
                {#if s.about.ownList !== null}
                  <span>Word list: {s.about.ownList}, your file, on this device only.</span>
                  <button class="quiet" disabled={s.busy} onclick={() => listPicker?.click()}>Replace</button>
                  <button class="quiet" disabled={s.busy} onclick={s.forgetList}>Remove</button>
                {:else if pkg}
                  <span>
                    Word list: {#if pkg.sourceUrl}<button class="link" onclick={() => api.openUrl(pkg.sourceUrl)}>{pkg.name}</button>{:else}{pkg.name}{/if}.
                    {pkg.attribution}
                    {#if pkg.licenseUrl}<button class="link" onclick={() => api.openUrl(pkg.licenseUrl)}>{pkg.license}</button>{:else}{pkg.license}{/if}
                  </span>
                  <button class="quiet" disabled={s.busy} onclick={() => listPicker?.click()}>Use a file of your own</button>
                {/if}
              </div>
            {:else}
              <p>
                This needs a list of {language.name} words by how common they are, and
                {#if status?.published}it isn’t on this device yet.{:else}the app has none for {language.name} yet.{/if}
                You can use a file of your own: plain text with a word and a count on each line, conjugated forms included. Or
                paste words you know, below.
              </p>
              {#if progress !== undefined && pkg}
                <progress value={progress} max="1"></progress>
                <button onclick={() => langdata.cancel(pkg.id)}>Cancel</button>
              {:else}
                <div class="row">
                  {#if status?.published && pkg}
                    <button class="primary" onclick={() => langdata.download(pkg.id)}>Download the list ({megabytes(status.size)})</button>
                  {/if}
                  <button disabled={s.busy} onclick={() => listPicker?.click()}>{s.busy ? "Reading…" : "Choose a file"}</button>
                </div>
                {#if status?.published && pkg}<p class="small muted">{pkg.name}. {pkg.attribution} {pkg.license}</p>{/if}
              {/if}
            {/if}
          </section>
          <section class="box">
            <h3>Your own list</h3>
            <p>Paste words you know or open a file, for instance an export from another app.</p>
            <button onclick={() => (s.stage = "paste")}>{s.text ? "Go on with your list" : "Paste or open a list"}</button>
          </section>
          {#if s.about.batches.length}
            <section>
              <h3>Marked before</h3>
              <ul class="batches">
                {#each s.about.batches as b (b.undo)}
                  <li>
                    <span>{count(b.count, "word", "words")} from {b.source === "sweep" ? "the quick check" : "a list"}, <span class="muted">{day(b.at)}</span></span>
                    <button disabled={s.busy} aria-label="Undo {count(b.count, 'word', 'words')} of {day(b.at)}" onclick={() => s.undo(b.undo)}>Undo</button>
                  </li>
                {/each}
              </ul>
              <p class="small muted">Undoing makes the words new again, except those you changed since. Only on the device that marked them.</p>
            </section>
          {/if}
        {/if}
      {:else if s.stage === "check" && question}
        <p class="muted small count" role="status">Word {s.at + 1} of {s.questions.length > 20 ? s.questions.length : 40}</p>
        <progress value={s.at} max={s.questions.length > 20 ? s.questions.length : 40} aria-label="Quick check"></progress>
        <p class="ask">Do you know what this means?</p>
        <p class="word" lang={language.id} aria-live="polite">{question.text}</p>
        <div class="yesno">
          <button class="big" class:was={question.yes === false} aria-keyshortcuts="ArrowLeft N" onclick={() => s.answer(false)}>No</button>
          <button class="big" class:was={question.yes === true} aria-keyshortcuts="ArrowRight Y" onclick={() => s.answer(true)}>Yes</button>
        </div>
        <div class="row foot">
          <button class="quiet" disabled={s.at === 0} onclick={s.back}>Word before</button>
          <span class="grow"></span>
          <button class="quiet" disabled={!s.canStop} title={s.canStop ? undefined : "A few more answers are needed for an estimate"} onclick={s.stop}>Stop here</button>
        </div>
        <p class="small muted">Some words are invented, so “no” is a good answer. <span class="keys">Keys: ← no, → yes, Backspace for the word before.</span></p>
      {:else if s.stage === "estimate" && s.estimate}
        {@const e = s.estimate}
        <p class="big-number">About <strong>{n(e.known)}</strong> words</p>
        <p>
          Probably between {n(e.low)} and {n(e.high)}, of the {n(s.total ?? 0)} in the list. It is a rough guess from {s.answers.length}
          answers. Each form counts as a word: <em>speak</em> and <em>spoke</em> are two.
        </p>
        {#if e.wholeList}<p>You may know more than this list has.</p>{/if}
        {#if e.inventedYes}
          <p>You said yes to {e.inventedYes} of the {e.invented} invented words, so the estimate is lower than your other answers alone would give.</p>
        {:else if !e.invented}
          <p>There were no invented words among them, so the estimate can’t tell if you were generous.</p>
        {/if}
        <p>
          Next come pages of 50 words from around this level.
          {#if e.start > 0}The more common ones before them are taken as known, unless you said no.{/if}
        </p>
        <div class="row">
          <button class="primary" disabled={s.busy} onclick={s.sweep}>Look through the words</button>
          <button disabled={s.busy} onclick={s.start}>Check again</button>
        </div>
      {:else if s.stage === "sweep" && page}
        <p class="muted small count" role="status">
          {page.words.length ? `Words ${n(page.start + 1)} to ${n(page.end)}, by how common they are` : "Every word around here has a status already."}
        </p>
        <ul class="words" lang={language.id} dir={language.rtl ? "rtl" : undefined}>
          {#each page.words as w (w.key)}
            <li><button aria-pressed={s.unknown.has(w.key)} onclick={() => s.toggle(w.key)}>{w.text}</button></li>
          {/each}
        </ul>
        <p class="small" role="status">
          {#if hint === "easier"}
            Many of these are new to you. Look at easier words too: all before this page are taken as known.
          {:else if hint === "finish"}
            Most of these are new to you, so this is a good place to finish.
          {:else}
            <span class="muted">Tapped words stay new. The others on the pages you saw count as known.</span>
          {/if}
        </p>
        <div class="foot bar">
          <button disabled={s.busy || (s.page === 0 && page.start === 0)} onclick={s.before}>{s.page ? "Page before" : "Easier words"}</button>
          <button class:primary={hint === "finish" || s.isLastPage} disabled={s.busy} onclick={() => s.review("sweep")}>Finish here</button>
          <button class:primary={hint !== "finish" && !s.isLastPage} disabled={s.busy || s.isLastPage} onclick={s.next}>Next page</button>
        </div>
      {:else if s.stage === "paste"}
        <label>
          One word per line, or a table with a column of words
          <textarea rows="9" lang={language.id} spellcheck="false" autocapitalize="off" bind:value={s.text}></textarea>
        </label>
        <div class="row">
          <button class="primary" disabled={s.busy || !s.text.trim()} onclick={() => s.review("paste")}>Preview</button>
          <button disabled={s.busy} onclick={() => wordPicker?.click()}>Open a file</button>
        </div>
      {:else if s.stage === "preview" && s.preview}
        {@const p = s.preview}
        <p class="big-number"><strong>{n(p.words)}</strong> {p.words === 1 ? "word" : "words"} will be marked as known</p>
        <ul class="counts">
          {#if s.from === "sweep"}
            {#if p.assumed}
              <li>
                <strong>{n(p.assumed)}</strong> of them you were not shown: they are more common than the pages you saw, such as {@render more(p.rarestAssumed)}.
                {#if p.doubtful}Perhaps {n(p.doubtful)} of these are words you don’t know.{/if}
              </li>
            {/if}
            {#if p.words > p.assumed}<li><strong>{n(p.words - p.assumed)}</strong> you said yes to, or left as they were on the pages you saw.</li>{/if}
            {#if p.refused}<li><strong>{n(p.refused)}</strong> you said you don’t know stay new.</li>{/if}
          {:else}
            {#if p.words}<li>{@render more(p.sample)}{p.words > p.sample.length ? " …" : ""}</li>{/if}
            {#if p.skipped}<li><strong>{n(p.skipped)}</strong> {p.skipped === 1 ? "line has" : "lines have"} no {language.name} word and {p.skipped === 1 ? "is" : "are"} left out.</li>{/if}
            {#if p.repeated}<li><strong>{n(p.repeated)}</strong> {p.repeated === 1 ? "word is" : "words are"} there more than once.</li>{/if}
          {/if}
          {#if p.already}<li><strong>{n(p.already)}</strong> already {p.already === 1 ? "has" : "have"} a status and {p.already === 1 ? "is" : "are"} not changed.</li>{/if}
          {#each s.behind as d (d.siteId)}
            <li>
              <strong>{d.name}</strong> {d.lastSeen ? `last synced on ${day(d.lastSeen)}` : "has not synced yet"} and can’t be reached now. Words you marked there keep
              their status, but may be counted here. To count them right, open the app there and go back a step.
            </li>
          {/each}
          <li>No review cards are made. You can undo all of it here later, or change any word in the reader.</li>
        </ul>
        <div class="row">
          <button class="primary" disabled={s.busy || !p.words} onclick={s.save}>{s.busy ? "Saving…" : `Mark ${count(p.words, "word", "words")}`}</button>
          <button disabled={s.busy} onclick={() => (s.stage = s.from)}>Back</button>
        </div>
      {/if}
      {#if s.syncing}<p class="small muted" role="status">Syncing with your other devices first…</p>{/if}
      {#if problem}<p class="error" role="alert">{problem}</p>{/if}
      <input bind:this={listPicker} type="file" accept=".txt,.csv,.tsv,.zip,text/plain" hidden onchange={picked(useList)} />
      <input bind:this={wordPicker} type="file" accept=".txt,.csv,.tsv,text/plain" hidden onchange={picked(readWords)} />
    </div>
  {/snippet}
</Dialog>

<style>
  .step:focus {
    outline: none;
  }
  h3 {
    margin: 0;
    font-size: var(--t-m);
  }
  .box,
  section {
    margin-top: var(--sp-4);
  }
  .box p {
    margin: var(--sp-2) 0 var(--sp-3);
  }
  .ok {
    color: var(--ok);
  }
  .source {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--sp-2);
    margin-top: var(--sp-2);
    overflow-wrap: anywhere;
  }
  .link {
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    text-decoration: underline;
  }
  progress {
    width: 100%;
    accent-color: var(--accent);
  }
  .batches,
  .words {
    list-style: none;
    margin: var(--sp-2) 0;
    padding: 0;
  }
  .batches li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    padding: var(--sp-1) 0;
  }
  .count {
    margin: 0 0 var(--sp-1);
  }
  .ask {
    margin: var(--sp-5) 0 0;
    text-align: center;
    color: var(--muted);
  }
  /* Room for a long word on a narrow phone, and the buttons don't move with it. */
  .word {
    display: grid;
    place-items: center;
    height: 104px;
    margin: 0;
    font: 600 clamp(26px, 8vw, 38px) / 1.2 var(--read);
    text-align: center;
    overflow-wrap: anywhere;
  }
  .yesno {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--sp-3);
  }
  .yesno .was {
    border-color: var(--accent);
    background: var(--soft);
  }
  .foot {
    margin-top: var(--sp-3);
  }
  @media (pointer: coarse) {
    .keys {
      display: none;
    }
  }
  .big-number {
    margin: var(--sp-2) 0;
    font-size: var(--t-l);
  }
  .big-number strong {
    font-size: var(--t-xl);
  }
  .words {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 100px), 1fr));
    gap: var(--sp-2);
  }
  .words button {
    width: 100%;
    height: 100%;
    padding: var(--sp-1) var(--sp-2);
    font: 17px/1.25 var(--read);
    overflow-wrap: anywhere;
  }
  /* The colour a new word has in the reader. */
  .words button[aria-pressed="true"] {
    background: var(--s0);
    border: 2px solid var(--accent);
    font-weight: 700;
  }
  .bar {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--sp-2);
    position: sticky;
    bottom: 0;
    margin-top: 0;
    padding: var(--sp-2) 0;
    background: var(--panel);
  }
  .bar button {
    padding: var(--sp-1);
    line-height: 1.2;
  }
  .counts {
    padding-left: 1.2em;
  }
  .counts li {
    margin: var(--sp-2) 0;
  }
  textarea {
    width: 100%;
    margin: var(--sp-2) 0;
    font-family: var(--read);
  }
</style>
