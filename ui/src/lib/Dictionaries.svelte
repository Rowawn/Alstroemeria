<script lang="ts">
  import { onMount, tick } from "svelte";
  import { sync } from "./sync.svelte";
  import { dictionaryImport as importing } from "./dictionary-import.svelte";
  import { api, type DictInfo, type Language } from "./api";

  let { languages, language }: { languages: Language[]; language: string } = $props();

  let dicts = $state<DictInfo[]>([]);
  let file = $state<File | null>(null);
  let error = $state("");

  const refresh = async () => (dicts = await api.dictionaries());

  async function add(event: Event) {
    event.preventDefault();
    if (!file) return;
    error = "";
    if (await importing.run(language, file)) {
      file = null;
      (event.target as HTMLFormElement).reset();
    }
  }

  /** The next dictionary of the same language in that direction: results never mix languages, so the others don't count. */
  function neighbour(i: number, by: -1 | 1): number {
    for (let k = i + by; k >= 0 && k < dicts.length; k += by) if (dicts[k].language === dicts[i].language) return k;
    return -1;
  }

  let list: HTMLUListElement | undefined = $state();
  let moved = $state("");
  let saving: Promise<void> = Promise.resolve(); // one at a time, so that the last move is the one that stays
  async function move(i: number, by: -1 | 1) {
    const k = neighbour(i, by);
    if (k < 0) return;
    const d = dicts[i];
    const order = [...dicts];
    [order[i], order[k]] = [order[k], order[i]];
    dicts = order;
    error = "";
    try {
      const ids = order.map((x) => x.id);
      const mine = saving.then(() => api.setDictionaryOrder(ids));
      saving = mine.catch(() => {});
      await mine;
      const same = order.filter((x) => x.language === d.language);
      moved = `${d.title} is now number ${same.indexOf(d) + 1} of ${same.length}`;
    } catch (e) {
      error = `The order was not saved: ${e}`;
      await refresh();
    }
    // The row moved, so the focus went with its old place: give it back, so a key can be pressed again.
    await tick();
    const row = list?.children[dicts.findIndex((x) => x.id === d.id)];
    const buttons = [...(row?.querySelectorAll<HTMLButtonElement>(".order button") ?? [])];
    (buttons[by === -1 ? 0 : 1]?.disabled ? buttons[by === -1 ? 1 : 0] : buttons[by === -1 ? 0 : 1])?.focus();
  }

  let seenTick = sync.tick + importing.done;
  $effect(() => {
    const t = sync.tick + importing.done;
    if (t !== seenTick) {
      seenTick = t;
      void refresh();
    }
  });

  onMount(refresh);
  const nameOf = (id: string) => languages.find((l) => l.id === id)?.name ?? id;
  const here = $derived(dicts.filter((d) => d.language === language).length);
</script>

<h1>Dictionaries</h1>
<p class="muted">
  Import Yomitan-format dictionaries (a .zip with <code>index.json</code> and <code>term_bank_*.json</code>). Data stays
  on this device. Attribution: respect each dictionary's own license.
</p>

{#if here === 0}
  <p>No dictionaries for {nameOf(language)} yet. Online lookup links in the word window still work.</p>
{:else}
  <p class="muted">Results in the word window follow this order.</p>
  <ul bind:this={list}>
    {#each dicts as d, i (d.id)}
      {#if d.language === language}
      <li>
        <span class="order">
          <button aria-label={`Move ${d.title} up`} title="Move up" disabled={neighbour(i, -1) < 0} onclick={() => move(i, -1)}>↑</button>
          <button aria-label={`Move ${d.title} down`} title="Move down" disabled={neighbour(i, 1) < 0} onclick={() => move(i, 1)}>↓</button>
        </span>
        <label class="name">
          <input
            type="checkbox"
            checked={d.enabled}
            onchange={async (e) => {
              await api.setDictionaryEnabled(d.id, e.currentTarget.checked);
              await refresh();
            }}
          />
          <strong>{d.title}</strong>
        </label>
        <div class="about small">
        <span class="muted">{d.entryCount.toLocaleString()} entries{#if d.metaCount} · {d.metaCount.toLocaleString()} frequency/pitch rows{/if}</span>
        {#if d.needsReimport}
          <span class="warn">Import the same file again to separate its meanings and find dictionary forms</span>
        {:else if !d.sourceId && sync.overview && sync.overview.peers.length > 0}
          <span class="muted" title="This dictionary was imported before sync existed">Re-import to share with other devices</span>
        {/if}
        {#if !d.rulesImported && languages.find((l) => l.id === d.language)?.scanLookup}
          <span class="warn" title="This dictionary was imported before conjugation rules were stored">Re-import to enable conjugation lookup</span>
        {/if}
        </div>
        <button
          onclick={async () => {
            await api.deleteDictionary(d.id);
            await refresh();
          }}>Delete</button
        >
      </li>
      {/if}
    {/each}
  </ul>
  <p class="announce" role="status">{moved}</p>
{/if}

{#if dicts.length > here}<p class="muted">{dicts.length - here} for other languages: switch the language in the menu to see them.</p>{/if}

<h2>Import for {nameOf(language)}</h2>
<form onsubmit={add}>
  <input type="file" accept=".zip,application/zip" onchange={(e) => (file = e.currentTarget.files?.[0] ?? null)} required />
  <button class="primary" type="submit" disabled={importing.busy || !file}>{importing.busy ? "Importing…" : "Import"}</button>
</form>
{#if importing.file}<p class="muted" role="status">Importing {importing.file}. A large dictionary takes a few minutes; you can use the app meanwhile.</p>{/if}
{#if importing.error}<p class="error" role="alert">{importing.error}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    grid-template-areas: "order name delete" "order about delete";
    column-gap: var(--sp-3);
    align-items: center;
    padding: var(--sp-2) 0;
    border-top: 1px solid var(--border);
  }
  .order {
    grid-area: order;
  }
  .name {
    grid-area: name;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .about {
    grid-area: about;
  }
  .about span {
    display: block;
  }
  li > button {
    grid-area: delete;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .order {
    display: inline-flex;
    gap: 0.2rem;
  }
  .order button {
    width: 44px;
    min-height: 44px;
    padding: 0;
  }
  @media (max-width: 480px) {
    li {
      grid-template-areas: "name name name" "order about delete";
    }
  }
  .announce {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .warn {
    color: var(--role-warn);
    font-size: 0.85rem;
  }
</style>
