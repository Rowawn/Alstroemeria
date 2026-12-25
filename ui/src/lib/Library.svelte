<script lang="ts">
  import LangData from "./LangData.svelte";
  import { needsLangData } from "./langdata-state.svelte";
  import { onMount } from "svelte";
  import { sync } from "./sync.svelte";
  import { api, type Language, type PackInfo, type PackOpened, type PartInfo, type ReadingPosition, type Work } from "./api";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { errorText } from "./langdata-state.svelte";
  import { packInbox } from "./pack-inbox.svelte";
  import { options } from "./options.svelte";
  import MediaImport from "./MediaImport.svelte";
  import PackReview from "./PackReview.svelte";
  import Podcast from "./Podcast.svelte";
  import WorkDialog from "./WorkDialog.svelte";
  import YouTube from "./YouTube.svelte";
  import { jobs as transcribing } from "./ext/transcribe.svelte";

  let { languages, language, onOpen }: { languages: Language[]; language: string; onOpen: (partId: string) => void } = $props();

  let works = $state<Work[]>([]);
  let expanded = $state<string | null>(null);
  let changing = $state<{ work: Work; action: "rename" | "delete" } | null>(null);
  let parts = $state<PartInfo[]>([]);
  let places = $state<Record<string, ReadingPosition>>({});

  let tab = $state<"text" | "epub" | "url" | "media" | "podcast" | "youtube">("text");
  let ytdlp = $state(false); // YouTube tab only when yt-dlp is installed (desktop)
  let title = $state("");
  let text = $state("");
  let url = $state("");
  let file = $state<File | null>(null);
  let busy = $state(false);
  let error = $state("");
  let langdataId = $state("");

  // Content packs (SPEC §10): the review screen, the pack filter and the pack view.
  let packs = $state<PackInfo[]>([]);
  let packFilter = $state(""); // "" all, "none" works without a pack, or a pack id
  let opened = $state<PackOpened | null>(null);
  let packError = $state("");
  let packBusy = $state(false);
  let dragging = $state(false);

  const nameOf = (id: string) => languages.find((l) => l.id === id)?.name ?? id;
  const mine = $derived(works.filter((w) => w.language === language));
  const shown = $derived(packFilter === "" ? mine : mine.filter((w) => (packFilter === "none" ? !w.packId : w.packId === packFilter)));
  const minePacks = $derived(packs.filter((p) => p.language === language || p.id === packFilter));
  const activePack = $derived(packs.find((p) => p.id === packFilter) ?? null);

  async function refresh() {
    works = await api.works();
    packs = await api.packs().catch(() => []);
    places = Object.fromEntries((await api.positions().catch(() => [])).map((p) => [p.workId, p]));
  }

  async function openPack(open: () => Promise<PackOpened>) {
    packError = "";
    packBusy = true;
    try {
      if (opened) await api.packClose(opened.handle).catch(() => {});
      opened = await open();
    } catch (e) {
      opened = null;
      packError = errorText(e);
    } finally {
      packBusy = false;
    }
  }
  /** What a pack added is shown, so the language in use becomes the pack's. */
  function packAdded(of: string) {
    if (of !== language && languages.some((l) => l.id === of)) options.setLanguage(of);
    return refresh();
  }
  const openPackFile = (f: File) => openPack(() => api.packOpenFile(f));
  const openPackPath = (path: string) => openPack(() => api.packOpenPath(path));

  function pickPack(e: Event & { currentTarget: HTMLInputElement }) {
    const f = e.currentTarget.files?.[0];
    e.currentTarget.value = "";
    if (f) void openPackFile(f);
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    const f = [...(e.dataTransfer?.files ?? [])].find((f) => f.name.toLowerCase().endsWith(".alpack"));
    if (f) void openPackFile(f);
  }

  $effect(() => {
    const p = packInbox.path;
    if (p) {
      packInbox.path = null;
      void openPackPath(p);
    }
  });

  // The desktop webview delivers dropped files as paths through its own event.
  onMount(() => {
    let off: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((e) => {
        const t = e.payload.type;
        if (t === "enter" || t === "over") dragging = true;
        else if (t === "leave") dragging = false;
        else if (t === "drop") {
          dragging = false;
          const path = e.payload.paths.find((p) => p.toLowerCase().endsWith(".alpack"));
          if (path) void openPackPath(path);
        }
      })
      .then((f) => (off = f))
      .catch(() => {});
    return () => off?.();
  });

  async function open(w: Work) {
    const ps = await api.parts(w.id);
    if (ps.length === 1) return onOpen(ps[0].id);
    parts = ps;
    expanded = expanded === w.id ? null : w.id;
  }

  async function add(event: Event) {
    event.preventDefault();
    error = "";
    langdataId = "";
    busy = true;
    try {
      if (tab === "text") await api.createWork(language, title, text);
      else if (tab === "epub") {
        if (!file) throw "Choose an .epub file";
        await api.importEpub(language, file);
      } else await api.importUrl(language, url);
      title = text = url = "";
      file = null;
      await refresh();
    } catch (e) {
      error = String(e);
      langdataId = needsLangData(e) ?? "";
    } finally {
      busy = false;
    }
  }

  const howFar = (p: ReadingPosition | undefined) => (!p ? "" : p.finished ? " · finished" : ` · ${Math.round(p.progress * 100)}% read`);

  let seenTick = sync.tick + sync.moved;
  $effect(() => {
    const t = sync.tick + sync.moved;
    if (t !== seenTick) {
      seenTick = t;
      void refresh();
    }
  });

  onMount(() => {
    refresh();
    api.ytdlpStatus().then((s) => (ytdlp = s.available)).catch(() => {});
  });
</script>

{#if changing}
  <WorkDialog {...changing} onDone={refresh} onClose={() => (changing = null)} />
{/if}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="drop" class:dragging ondragover={(e) => { e.preventDefault(); dragging = true; }} ondragleave={() => (dragging = false)} ondrop={onDrop}>
<div class="row head">
  <h1>Library</h1>
  <label class="button">
    {packBusy ? "Opening…" : "Import pack…"}
    <input type="file" hidden onchange={pickPack} disabled={packBusy} />
  </label>
</div>
{#if packError}<p class="error">{packError}</p>{/if}
{#if opened}
  {#key opened.handle}
    <PackReview {opened} onChanged={() => packAdded(opened!.plan.language)} onClose={() => (opened = null)} />
  {/key}
{/if}

{#if minePacks.length > 0}
  <label class="row">
    Show
    <select bind:value={packFilter}>
      <option value="">All works</option>
      <option value="none">Not from a pack</option>
      {#each minePacks as p (p.id)}<option value={p.id}>Pack: {p.title}</option>{/each}
    </select>
  </label>
{/if}
{#if activePack}
  <section class="packview">
    <strong>{activePack.title}</strong>
    <span class="muted">{activePack.language}{activePack.level ? ` · ${activePack.level}` : ""}{activePack.topic ? ` · ${activePack.topic}` : ""} · {shown.length} of {activePack.itemCount} items imported here</span>
    {#if activePack.description}<p>{activePack.description}</p>{/if}
    <ul class="attrib">
      {#each shown as w (w.id)}
        <li>
          {w.title}
          <span class="muted">— {w.attribution ?? "no attribution"}{w.sourceLicense ? ` · ${w.sourceLicense}` : ""}</span>
          {#if w.sourceUrl}<button class="link" onclick={() => api.openUrl(w.sourceUrl!)}>source</button>{/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if works.length > mine.length && mine.length === 0}
  <p>Nothing in {nameOf(language)} yet. Your items in {[...new Set(works.map((w) => nameOf(w.language)))].join(", ")} are there when you switch the language in the menu.</p>
{:else if shown.length === 0 && works.length > 0}
  <p class="muted">No works match this filter.</p>
{:else if works.length === 0}
  <p class="muted">Nothing here yet. Add a text, an EPUB, a web article, or audio/video with subtitles below.</p>
{:else}
  <ul class="works">
    {#each shown as w (w.id)}
      <li>
        <div class="item">
        <button class="work" onclick={() => open(w)}>
          <strong>{w.title}</strong>
          <span class="muted">
            {w.kind}{w.author ? ` · ${w.author}` : ""}{w.partCount > 1 ? ` · ${w.partCount} parts` : ""}{howFar(places[w.id])}{#if Object.values(transcribing).some((j) => j.workId === w.id)}<span class="tag"> · transcribing…</span>{/if}
          </span>
        </button>
        <button aria-label={`Rename ${w.title}`} onclick={() => (changing = { work: w, action: "rename" })}>Rename</button>
        <button aria-label={`Delete ${w.title}`} onclick={() => (changing = { work: w, action: "delete" })}>Delete</button>
        </div>
        {#if expanded === w.id}
          {@const p = places[w.id]}
          <ol class="parts">
            {#if p && !p.finished}
              <li><button class="primary" onclick={() => onOpen(p.partId)}>Continue: {p.partTitle ?? `Part ${p.partIndex + 1}`}</button></li>
            {/if}
            {#each parts as p (p.id)}
              <li>
                <button onclick={() => onOpen(p.id)}>{p.title ?? `Part ${p.idx + 1}`}</button>
                <span class="muted">{p.wordCount} words</span>
              </li>
            {/each}
          </ol>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<h2>Add in {nameOf(language)}</h2>
<div class="row tabs">
  <button aria-pressed={tab === "text"} onclick={() => (tab = "text")}>Text</button>
  <button aria-pressed={tab === "epub"} onclick={() => (tab = "epub")}>EPUB</button>
  <button aria-pressed={tab === "url"} onclick={() => (tab = "url")}>Web article</button>
  <button aria-pressed={tab === "media"} onclick={() => (tab = "media")}>Audio / video</button>
  <button aria-pressed={tab === "podcast"} onclick={() => (tab = "podcast")}>Podcast</button>
  {#if ytdlp}<button aria-pressed={tab === "youtube"} onclick={() => (tab = "youtube")}>YouTube</button>{/if}
</div>
{#if tab === "media"}
  <MediaImport {language} onDone={refresh} />
{:else if tab === "podcast"}
  <Podcast {language} onDone={refresh} />
{:else if tab === "youtube"}
  <YouTube {language} onDone={refresh} />
{:else}
<form onsubmit={add}>
  {#if tab === "text"}
    <input placeholder="Title" bind:value={title} required />
    <textarea placeholder="Paste text" rows="8" bind:value={text} required></textarea>
  {:else if tab === "epub"}
    <input
      type="file"
      accept=".epub,application/epub+zip"
      onchange={(e) => (file = e.currentTarget.files?.[0] ?? null)}
    />
  {:else}
    <input type="url" placeholder="https://…" bind:value={url} required />
  {/if}
  <button class="primary" type="submit" disabled={busy}>{busy ? "Importing…" : "Add"}</button>
  {#if langdataId}<LangData id={langdataId} />{:else if error}<p class="error">{error}</p>{/if}
</form>
{/if}
</div>

<style>
  .drop {
    border: 2px dashed transparent;
    border-radius: 10px;
  }
  .drop.dragging {
    border-color: var(--accent);
  }
  form .primary {
    align-self: flex-start;
  }
  .head h1 {
    margin: 0;
  }
  .head {
    margin-bottom: var(--sp-3);
    align-items: center;
    justify-content: space-between;
  }
  .button {
    cursor: pointer;
    border: 1px solid var(--ctl-line);
    border-radius: var(--r-ctl);
    padding: 0.3rem 0.7rem;
    min-height: var(--ctl-h);
    display: inline-flex;
    align-items: center;
  }
  .packview {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.6rem 0.8rem;
    margin: 0.5rem 0 0.8rem;
  }
  .attrib {
    margin: 0.3rem 0 0;
    padding-left: 1.2rem;
    font-size: 0.9rem;
  }
  .link {
    border: none;
    background: none;
    color: var(--accent);
    padding: 0 0.3rem;
    text-decoration: underline;
    cursor: pointer;
  }
  .works,
  .parts {
    list-style: none;
    padding: 0;
    margin: 0 0 1rem;
  }
  .parts {
    padding-left: 1.5rem;
  }
  .item {
    display: flex;
    gap: 0.4rem;
    align-items: center;
    margin-bottom: 0.4rem;
  }
  .work {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    flex: 1;
    min-width: 0;
    padding: var(--sp-2) var(--sp-3);
    text-align: left;
    overflow-wrap: anywhere;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    margin-top: 0.6rem;
  }
  .tabs {
    margin-bottom: 0.4rem;
    flex-wrap: wrap;
  }
</style>
