<script lang="ts">
  import { Import } from "./adding.svelte";
  import { api } from "./api";
  import LangData from "./LangData.svelte";
  import { needsLangData } from "./langdata-state.svelte";

  let { way, language, onDone }: { way: "text" | "epub" | "url"; language: string; onDone: () => void } = $props();

  let title = $state("");
  let text = $state("");
  let url = $state("");
  let file = $state<File | null>(null);
  const job = new Import();
  const langdata = $derived(needsLangData(job.cause));

  function add(event: Event) {
    event.preventDefault();
    void job.run(() => (way === "text" ? api.createWork(language, title, text) : way === "epub" ? api.importEpub(language, file!) : api.importUrl(language, url.trim())), onDone);
  }
</script>

<form class="form" onsubmit={add}>
  {#if way === "text"}
    <label>Title <input bind:value={title} required /></label>
    <label>Text <textarea rows="8" bind:value={text} required></textarea></label>
  {:else if way === "epub"}
    <label>EPUB file <input type="file" accept=".epub,application/epub+zip" required onchange={(e) => (file = e.currentTarget.files?.[0] ?? null)} /></label>
  {:else}
    <label>Address of the article <input type="url" placeholder="https://…" bind:value={url} required /></label>
  {/if}
  {#if langdata}<LangData id={langdata} />{:else if job.error}<p class="error" role="alert">{job.error}</p>{/if}
  <button class="primary" type="submit" disabled={job.busy}>{job.busy ? "Adding…" : "Add"}</button>
</form>
