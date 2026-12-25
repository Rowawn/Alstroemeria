<script module lang="ts">
  import { EVERYTHING } from "./library";

  // Kept while the app runs, so that coming back from the reader shows the same list. A new start shows everything.
  const kept = $state({ language: "", show: { ...EVERYTHING }, scroll: 0 });
</script>

<script lang="ts">
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { onMount, tick, untrack } from "svelte";
  import AddDialog from "./AddDialog.svelte";
  import { adding } from "./adding.svelte";
  import { api, type HomeWork, type Language, type PackInfo, type PackOpened, type Work } from "./api";
  import Icon from "./Icon.svelte";
  import { jobs as transcribing } from "./ext/transcribe.svelte";
  import { KINDS, kindOf } from "./kinds";
  import { errorText } from "./langdata-state.svelte";
  import { groups, share, shown, size, SORTS, stateOf, STATES, where, type Item } from "./library";
  import Menu, { type MenuItem } from "./Menu.svelte";
  import { options } from "./options.svelte";
  import { packInbox } from "./pack-inbox.svelte";
  import PackReview from "./PackReview.svelte";
  import Parts from "./Parts.svelte";
  import { partName } from "./plan";
  import Progress from "./Progress.svelte";
  import { sync } from "./sync.svelte";
  import Tile from "./Tile.svelte";
  import WorkDialog from "./WorkDialog.svelte";

  let { languages, language, onOpen }: { languages: Language[]; language: string; onOpen: (partId: string) => void } = $props();

  let works = $state.raw<Work[] | null>(null);
  let places = $state.raw<{ language: string; works: Map<string, HomeWork> } | null>(null);
  let changing = $state<{ work: Work; action: "rename" | "delete" } | null>(null);
  let parts = $state.raw<Item | null>(null);
  let menu = $state.raw<{ item: Item; anchor: HTMLElement } | null>(null);
  let error = $state("");

  // What was looked for in one language says nothing about another.
  $effect.pre(() => {
    if (kept.language !== language) untrack(() => Object.assign(kept, { language, show: { ...EVERYTHING }, scroll: 0 }));
  });
  const show = $derived(kept.show);

  // Content packs (SPEC §10): the review screen and what a pack brought.
  let packs = $state<PackInfo[]>([]);
  let opened = $state<PackOpened | null>(null);
  let packError = $state("");
  let packBusy = $state(false);
  let dragging = $state(false);

  const nameOf = (id: string) => languages.find((l) => l.id === id)?.name ?? id;
  const mine = $derived<Item[] | null>(
    works && places?.language === language ? works.filter((w) => w.language === language).map((w) => ({ ...w, place: places!.works.get(w.id) ?? null })) : null,
  );
  const elsewhere = $derived([...new Set((works ?? []).filter((w) => w.language !== language).map((w) => nameOf(w.language)))]);
  const list = $derived(shown(mine ?? [], show, options.librarySort));
  const kinds = $derived(Object.keys(KINDS).filter((k) => show.kind === k || mine?.some((i) => i.kind === k)));
  const minePacks = $derived(packs.filter((p) => p.language === language || p.id === show.pack));
  const activePack = $derived(packs.find((p) => p.id === show.pack) ?? null);
  const writing = $derived(new Set(Object.values(transcribing).map((j) => j.workId)));

  let asked = 0;
  async function refresh() {
    const n = ++asked;
    const of = language;
    try {
      const [w, h, p] = await Promise.all([api.works(), api.libraryWorks(of), api.packs().catch(() => [])]);
      if (n !== asked) return;
      [works, places, packs, error] = [w, { language: of, works: new Map(h.map((x) => [x.id, x])) }, p, ""];
    } catch (e) {
      error = String(e);
    }
  }
  /** A renamed item may have moved, and a deleted one is gone: the keyboard goes on from there. */
  async function changed(id: string) {
    await refresh();
    await tick();
    if (document.activeElement === document.body) (document.getElementById(`more-${id}`) ?? document.getElementById("library"))?.focus();
  }
  /** What was added must be seen. */
  function added() {
    kept.show = { ...EVERYTHING };
    void refresh();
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
    added();
  }
  const openPackFile = (f: File) => openPack(() => api.packOpenFile(f));
  const openPackPath = (path: string) => openPack(() => api.packOpenPath(path));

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
    return () => {
      off?.();
      adding.open = false;
    };
  });

  function read(partId: string) {
    kept.scroll = scrollY;
    onOpen(partId);
  }
  /** Where the learner is, else at the beginning. A finished work in parts asks which one. */
  function open(i: Item) {
    if (!i.place) return;
    if (i.place.finished && i.place.partCount > 1) parts = i;
    else read(i.place.partId);
  }
  const menuOf = (i: Item): MenuItem[] => [
    ...(i.partCount > 1 ? [{ label: "Parts", detail: String(i.partCount), run: () => (parts = i) }] : []),
    { label: "Rename…", run: () => (changing = { work: i, action: "rename" }) },
    { label: "Delete…", danger: true, run: () => (changing = { work: i, action: "delete" }) },
  ];

  /** Two lines about an item: how far, and how long. */
  function lines(i: Item): [string, string] {
    if (writing.has(i.id)) return ["Transcribing…", ""];
    if (!i.place) return ["Not synced yet", ""];
    const s = stateOf(i);
    if (s !== "progress") return [s === "new" ? "Not started" : "Finished", size(i.place)];
    const part = partName(i.place);
    return part && i.place.words ? [part, `${share(i.place)}% of ${size(i.place)}`] : [where(i.place) || "Started", size(i.place)];
  }

  // Asked again when the language changes, a sync brought something, or a place moved.
  $effect(() => {
    void [language, sync.tick, sync.moved];
    untrack(refresh);
  });
  // Back from the reader: the list is where it was.
  $effect(() => {
    if (!mine || !kept.scroll) return;
    const to = kept.scroll;
    kept.scroll = 0;
    void tick().then(() => scrollTo(0, to));
  });
</script>

{#if menu}
  {@const { item, anchor } = menu}
  <Menu {anchor} label="More for {item.title}" items={menuOf(item)} onClose={() => (menu = null)} />
{/if}
{#if changing}
  <WorkDialog {...changing} onDone={() => changed(changing!.work.id)} onClose={() => (changing = null)} />
{/if}
{#if parts}
  <Parts work={parts} {language} place={parts.place} onOpen={read} onClose={() => (parts = null)} />
{/if}
{#if adding.open}
  <AddDialog {language} name={nameOf(language)} onAdded={added} onPack={openPackFile} onClose={() => (adding.open = false)} />
{/if}

{#snippet dots(i: Item)}
  <button class="quiet icon" id="more-{i.id}" aria-haspopup="menu" aria-label="More for {i.title}" onclick={(e) => (menu = { item: i, anchor: e.currentTarget })}><Icon name="more" /></button>
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="drop" class:dragging ondragover={(e) => { e.preventDefault(); dragging = true; }} ondragleave={() => (dragging = false)} ondrop={onDrop}>
  <div class="head">
    <h1 id="library" tabindex="-1">Library</h1>
    <div class="seg" role="group" aria-label="View">
      <button class="icon" aria-label="List" title="List" aria-pressed={options.libraryView === "list"} onclick={() => options.set("libraryView", "list")}><Icon name="list" /></button>
      <button class="icon" aria-label="Covers" title="Covers" aria-pressed={options.libraryView === "covers"} onclick={() => options.set("libraryView", "covers")}><Icon name="grid" /></button>
    </div>
    <button class="primary add" aria-haspopup="dialog" onclick={() => (adding.open = true)}><Icon name="plus" />Add</button>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if packBusy}<p class="muted" role="status">Opening the pack…</p>{/if}
  {#if packError}<p class="error" role="alert">{packError}</p>{/if}
  {#if opened}
    {#key opened.handle}
      <PackReview {opened} onChanged={() => packAdded(opened!.plan.language)} onClose={() => (opened = null)} />
    {/key}
  {/if}

  {#if mine && !mine.length}
    <div class="empty">
      <Icon name="library" />
      <h2>Nothing in {nameOf(language)} yet</h2>
      <p class="muted">
        Add a text, a book, an article, or audio or video with subtitles.
        {#if elsewhere.length}Your items in {elsewhere.join(", ")} are there when you switch the language in the menu.{/if}
      </p>
      <button class="big" onclick={() => (adding.open = true)}>Add something</button>
    </div>
  {:else if mine}
    <div class="filters">
      <input type="search" placeholder="Search titles" aria-label="Search titles" bind:value={show.search} />
      <select aria-label="Type" bind:value={show.kind}>
        <option value="">All types</option>
        {#each kinds as k (k)}<option value={k}>{KINDS[k].many}</option>{/each}
      </select>
      <select aria-label="Progress" bind:value={show.state}>
        <option value="">Any progress</option>
        {#each STATES as s (s.id)}<option value={s.id}>{s.title}</option>{/each}
      </select>
      <select aria-label="Sort by" value={options.librarySort} onchange={(e) => options.set("librarySort", e.currentTarget.value as typeof options.librarySort)}>
        {#each SORTS as s (s.id)}<option value={s.id}>{s.title}</option>{/each}
      </select>
      {#if minePacks.length}
        <select aria-label="Pack" bind:value={show.pack}>
          <option value="">With and without a pack</option>
          <option value="none">Not from a pack</option>
          {#each minePacks as p (p.id)}<option value={p.id}>Pack: {p.title}</option>{/each}
        </select>
      {/if}
    </div>
    {#if activePack}
      {@const got = mine.filter((i) => i.packId === activePack.id)}
      <section class="box pack">
        <strong>{activePack.title}</strong>
        <span class="muted small">{[activePack.level, activePack.topic, `${got.length} of ${activePack.itemCount} items added here`].filter(Boolean).join(" · ")}</span>
        {#if activePack.description}<p>{activePack.description}</p>{/if}
        <details>
          <summary>Sources and licences</summary>
          <ul>
            {#each got as w (w.id)}
              <li>
                {w.title}
                <span class="muted">— {w.attribution ?? "no attribution"}{w.sourceLicense ? ` · ${w.sourceLicense}` : ""}</span>
                {#if w.sourceUrl}<button class="link" onclick={() => api.openUrl(w.sourceUrl!)}>source</button>{/if}
              </li>
            {/each}
          </ul>
        </details>
      </section>
    {/if}
    <p class="hidden" role="status">{list.length} of {mine.length} shown</p>

    {#if !list.length}
      <div class="empty">
        <h2>Nothing matches</h2>
        <p class="muted">No item fits this search and these filters.</p>
        <button onclick={() => (kept.show = { ...EVERYTHING })}>Show everything</button>
      </div>
    {:else if options.libraryView === "covers"}
      <ul class="covers">
        {#each list as i (i.id)}
          <li>
            <Tile title={i.title} kind={i.kind} {language} lines={lines(i)} share={stateOf(i) === "progress" && i.place?.words ? share(i.place) : null} disabled={!i.place} onOpen={() => open(i)}>
              {#snippet more()}{@render dots(i)}{/snippet}
            </Tile>
          </li>
        {/each}
      </ul>
    {:else}
      {#each groups(list) as g (g.id)}
        <section>
          <h2 class="group">{g.title} <span class="muted">{g.items.length}</span></h2>
          <ul>
            {#each g.items as i (i.id)}
              {@const k = kindOf(i.kind)}
              {@const [how, long] = lines(i)}
              <li class="item">
                <span class="thumb" style="background: var(--c-{k.colour})"><Icon name={k.icon} /></span>
                <div class="what">
                  <button class="title" lang={language} title={i.title} disabled={!i.place} onclick={() => open(i)}><span>{i.title}</span></button>
                  <span class="small muted">{[k.name, i.author].filter(Boolean).join(" · ")}</span>
                  <span class="small muted narrow">{!long || !i.place ? how : g.id === "progress" ? where(i.place) : long}</span>
                </div>
                <div class="small muted wide">
                  {#if g.id === "progress" && i.place?.words}<Progress share={share(i.place)} />{/if}
                  {#if g.id === "progress" && i.place && i.place.partCount > 1}
                    <button class="quiet to-parts" title="Show all {i.partCount} parts" onclick={() => (parts = i)}>{how}</button>
                  {:else}
                    <span>{g.id === "progress" || !long ? how : long}</span>
                  {/if}
                </div>
                {@render dots(i)}
              </li>
            {/each}
          </ul>
        </section>
      {/each}
    {/if}
  {/if}
</div>

<style>
  .drop {
    flex: 1;
    border-radius: var(--r-box);
  }
  .drop.dragging {
    outline: 2px dashed var(--accent);
    outline-offset: var(--sp-2);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    margin-bottom: var(--sp-4);
  }
  .head h1 {
    flex: 1;
    margin: 0;
  }
  .add {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
  }
  .filters input {
    flex: 1 1 12rem;
    min-width: 0;
  }
  .pack {
    margin-top: var(--sp-4);
  }
  .pack > .small {
    display: block;
  }
  .pack summary {
    cursor: pointer;
    margin-top: var(--sp-2);
  }
  .pack li {
    padding: var(--sp-1) 0;
    font-size: var(--t-s);
  }
  .link {
    border: none;
    background: none;
    color: var(--accent);
    padding: 0 var(--sp-1);
    text-decoration: underline;
  }
  .empty {
    display: grid;
    justify-items: center;
    gap: var(--sp-3);
    padding: var(--sp-6) var(--sp-4);
    text-align: center;
  }
  .empty > * {
    margin: 0;
    max-width: 32em;
  }
  .hidden {
    position: absolute;
    clip-path: inset(50%);
    width: 1px;
    height: 1px;
    margin: 0;
    overflow: hidden;
    white-space: nowrap;
  }
  .group {
    margin: var(--sp-5) 0 var(--sp-2);
    font-size: var(--t-m);
  }
  .group span {
    margin-left: var(--sp-1);
    font-weight: 400;
  }
  .item {
    position: relative;
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) 136px var(--ctl-h);
    gap: var(--sp-3);
    align-items: center;
    padding: var(--sp-3) 0;
    border-top: 1px solid var(--border);
  }
  .thumb {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-ctl);
    color: #fff;
  }
  .what > span {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    max-width: 100%;
    min-height: 0;
    padding: 0;
    border: 0;
    background: none;
    font-weight: 600;
    line-height: 22px;
    text-align: left;
  }
  .title span {
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  /* The whole row opens the item; the buttons in it lie on top. */
  .title::after {
    content: "";
    position: absolute;
    inset: 0;
  }
  .title:focus-visible {
    outline: 0;
  }
  .title:focus-visible::after {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    border-radius: var(--r-ctl);
  }
  .to-parts,
  .item > :global(.icon) {
    position: relative;
  }
  .title:hover:not(:disabled) {
    background: none;
    text-decoration: underline;
  }
  .item .wide {
    min-width: 0;
  }
  .wide span,
  .to-parts {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .wide > span:last-child {
    display: block;
    margin-top: var(--sp-1);
  }
  .to-parts {
    display: block;
    max-width: 100%;
    min-height: 28px;
    padding: 0;
    text-decoration: underline;
    text-decoration-color: var(--ctl-line);
    text-underline-offset: 3px;
  }
  .what > .narrow {
    display: none;
  }
  .covers {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: var(--sp-5) var(--sp-4);
    margin-top: var(--sp-5);
  }
  @media (max-width: 760px) {
    .filters {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .item {
      grid-template-columns: 44px minmax(0, 1fr) var(--ctl-h);
    }
    .item .wide {
      display: none;
    }
    .item .narrow {
      display: block;
    }
    .covers {
      grid-template-columns: repeat(auto-fill, minmax(132px, 1fr));
    }
  }
</style>
