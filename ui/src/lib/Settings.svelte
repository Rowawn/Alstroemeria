<script lang="ts">
  import About from "./About.svelte";
  import type { Language } from "./api";
  import Appearance from "./Appearance.svelte";
  import Devices from "./Devices.svelte";
  import Dictionaries from "./Dictionaries.svelte";
  import Export from "./Export.svelte";
  import { screenKey, type ExtScreen } from "./ext/places";
  import Extensions from "./Extensions.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Languages from "./Languages.svelte";
  import { route } from "./route.svelte";
  import ScreenHost from "./ScreenHost.svelte";
  import { sync } from "./sync.svelte";
  import Transcription from "./Transcription.svelte";
  import { updates } from "./updates.svelte";

  // One place for everything that is set up rather than used daily. The list first, then one section at a time.
  let { languages, language, transcription, others, onLanguagesChanged, onExtensionsChanged }: {
    languages: Language[];
    language: Language;
    /** Screens of transcribers, part of the Transcription section. */
    transcription: ExtScreen[];
    /** Screens of extensions that have no place of their own. */
    others: ExtScreen[];
    onLanguagesChanged: () => Promise<void>;
    onExtensionsChanged: () => void;
  } = $props();

  type Row = { id: string; title: string; icon: IconName; text: string; warn?: boolean };
  const groups = $derived<{ title: string; rows: Row[] }[]>([
    {
      title: "Learning",
      rows: [
        { id: "dictionaries", title: "Dictionaries", icon: "book", text: "Add, order, turn on or off" },
        { id: "languages", title: "Languages", icon: "globe", text: "Words you already know, language data, how word forms are described" },
        { id: "transcription", title: "Transcription", icon: "podcast", text: "Text for audio and video without subtitles" },
      ],
    },
    {
      title: "App",
      rows: [
        { id: "appearance", title: "Appearance", icon: "settings", text: "Menu position, Library view" },
        { id: "devices", title: "Devices", icon: "sync", ...syncRow() },
        { id: "extensions", title: "Extensions", icon: "puzzle", text: "Install, turn on or off, options" },
        { id: "export", title: "Export", icon: "out", text: "Words for Anki" },
        { id: "about", title: "About and updates", icon: "info", text: updates.available ? `Version ${updates.available.version} is available` : "" },
      ],
    },
    { title: "From extensions", rows: others.map((s) => ({ id: `screen:${screenKey(s)}`, title: s.title, icon: "puzzle", text: s.ext.name })) },
  ]);

  function syncRow(): { text: string; warn?: boolean } {
    const o = sync.overview;
    if (!sync.available || !o || !o.peers.length) return { text: "Pair and sync" };
    if (o.status.state === "error") return { text: "Sync error", warn: true };
    return { text: o.status.state === "syncing" ? "Syncing…" : `${o.peers.length} paired` };
  }

  const section = $derived(route.now.section);
  const screen = $derived(others.find((s) => `screen:${screenKey(s)}` === section));
  const open = (id: string) => route.open("settings", id);
</script>

{#if section}
  <button class="quiet back" onclick={() => route.list()}><Icon name="back" />Settings</button>
{/if}
{#if section === "dictionaries"}
  <Dictionaries {languages} language={language.id} />
{:else if section === "languages"}
  <Languages {languages} {language} onChanged={onLanguagesChanged} />
{:else if section === "transcription"}
  <Transcription {languages} language={language.id} screens={transcription} onOpenExtensions={() => open("extensions")} onChanged={onExtensionsChanged} />
{:else if section === "appearance"}
  <Appearance />
{:else if section === "devices"}
  <Devices />
{:else if section === "extensions"}
  <Extensions {languages} language={language.id} onChanged={onExtensionsChanged} />
{:else if section === "export"}
  <Export {language} />
{:else if section === "about"}
  <About />
{:else if screen}
  {#key section}<ScreenHost ext={screen.ext} screenId={screen.id} language={language.id} />{/key}
{:else}
  <h1>Settings</h1>
  {#each groups.filter((g) => g.rows.length) as g (g.title)}
    <h2>{g.title}</h2>
    <div class="list">
      {#each g.rows as r (r.id)}
        <button onclick={() => open(r.id)}>
          <Icon name={r.icon} /><strong>{r.title}</strong><span class="small" class:muted={!r.warn} class:warn={r.warn}>{r.text}</span>
        </button>
      {/each}
    </div>
  {/each}
{/if}

<style>
  .back {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    gap: var(--sp-1);
    margin: 0 0 var(--sp-2) calc(-1 * var(--sp-3));
  }
  h2 {
    font-size: var(--t-s);
    font-weight: 500;
    color: var(--muted);
  }
  .list button {
    display: grid;
    grid-template-columns: 24px auto minmax(0, 1fr);
    gap: var(--sp-3);
    align-items: center;
    width: 100%;
    min-height: 56px;
    padding: var(--sp-2);
    text-align: left;
    background: none;
    border: 0;
    border-top: 1px solid var(--border);
    border-radius: 0;
  }
  .list button:focus-visible {
    outline-offset: -2px;
  }
  .list button span {
    text-align: right;
  }
  .warn {
    color: var(--warn);
  }
  @media (max-width: 760px) {
    .list button {
      grid-template-columns: 24px minmax(0, 1fr);
      row-gap: 0;
    }
    .list button span {
      grid-column: 2;
      text-align: left;
    }
  }
</style>
