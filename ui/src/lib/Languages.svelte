<script lang="ts">
  import { onMount } from "svelte";
  import KnownWords from "./KnownWords.svelte";
  import LangData from "./LangData.svelte";
  import { api, type Language } from "./api";
  import { langdata } from "./langdata-state.svelte";

  let { languages, language, onChanged }: { languages: Language[]; language: Language; onChanged: () => Promise<void> } = $props();
  let known = $state(false);
  let error = $state("");

  onMount(() => langdata.start());

  async function setWording(language: string, wording: string) {
    error = "";
    try {
      await api.setFormWording(language, wording);
    } catch (e) {
      error = `Not saved: ${e}`;
    }
    await onChanged();
  }
</script>

<h1>Languages</h1>
<h2>Words you already know in {language.name}</h2>
<p class="muted">Mark many words as known at once, with a quick check or a list of your own, or undo that.</p>
<button onclick={() => (known = true)}>Set up known words</button>
{#if known}<KnownWords {language} onClose={() => (known = false)} />{/if}
<h2>Language data</h2>
<p class="muted">
  Japanese and Korean split text into words with a dictionary that is not built into the app. Download it once; it is
  also shared between your paired devices.
</p>
{#each langdata.packages.filter((p) => !p.words) as p (p.id)}
  <h2>{p.label}</h2>
  <LangData id={p.id} />
{/each}
{#each languages.filter((l) => l.formWordings.length > 1) as l (l.id)}
  <h2>{l.name}</h2>
  <label>
    Describe word forms in
    <select value={l.formWording} onchange={(e) => setWording(l.id, e.currentTarget.value)}>
      {#each l.formWordings as [id, name] (id)}<option value={id}>{name}</option>{/each}
    </select>
  </label>
  <p class="muted">How the word window explains a conjugated word, such as “third-person plural preterite”.</p>
{/each}
{#if error}<p class="error" role="alert">{error}</p>{/if}
