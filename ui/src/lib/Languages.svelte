<script lang="ts">
  import { onMount } from "svelte";
  import LangData from "./LangData.svelte";
  import { api, type Language } from "./api";
  import { langdata } from "./langdata-state.svelte";

  let { languages, onChanged }: { languages: Language[]; onChanged: () => Promise<void> } = $props();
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
<p class="muted">
  Japanese and Korean split text into words with a dictionary that is not built into the app. Download it once; it is
  also shared between your paired devices.
</p>
{#each langdata.packages as p (p.id)}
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
