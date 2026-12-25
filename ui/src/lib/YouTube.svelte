<script lang="ts">
  import { Import } from "./adding.svelte";
  import { api } from "./api";

  let { language, onDone }: { language: string; onDone: () => void } = $props();

  let url = $state("");
  const job = new Import();

  function submit(event: Event) {
    event.preventDefault();
    void job.run(() => api.importYoutube(language, url.trim()), onDone);
  }
</script>

<form class="form" onsubmit={submit}>
  <label>Address of the video <input type="url" placeholder="https://www.youtube.com/watch?v=…" bind:value={url} required /></label>
  <p class="muted small">Imports the video's subtitles as text, using the yt-dlp you installed. Nothing else is downloaded.</p>
  {#if job.error}<p class="error" role="alert">{job.error}</p>{/if}
  <button class="primary" type="submit" disabled={job.busy}>{job.busy ? "Fetching subtitles…" : "Add"}</button>
</form>
