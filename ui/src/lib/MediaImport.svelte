<script lang="ts">
  import { Import } from "./adding.svelte";
  import { api } from "./api";

  let { language, onDone }: { language: string; onDone: () => void } = $props();

  let title = $state("");
  let media = $state<File | null>(null);
  let subtitle = $state<File | null>(null);
  const job = new Import();
  let progress = $state(0);

  function submit(event: Event) {
    event.preventDefault();
    progress = 0;
    void job.run(() => api.importMedia(language, title, media!, subtitle, (f) => (progress = f)), onDone);
  }
</script>

<form class="form" onsubmit={submit}>
  <label>Title (optional) <input bind:value={title} /></label>
  <label>
    Audio or video
    <input type="file" accept="audio/*,video/*,.mp3,.m4a,.aac,.ogg,.opus,.wav,.flac,.mp4,.m4v,.webm,.mov" required onchange={(e) => (media = e.currentTarget.files?.[0] ?? null)} />
  </label>
  <label>
    Subtitles or lyrics (.srt, .vtt, .lrc), optional
    <input type="file" accept=".srt,.vtt,.lrc,text/vtt,text/plain" onchange={(e) => (subtitle = e.currentTarget.files?.[0] ?? null)} />
  </label>
  {#if !subtitle}
    <p class="muted small">Without subtitles the file is added as audio only; an installed transcriber (such as Whisper) can write the text later.</p>
  {/if}
  {#if job.error}<p class="error" role="alert">{job.error}</p>{/if}
  <button class="primary" type="submit" disabled={job.busy}>
    {job.busy ? (progress < 1 ? `Uploading ${Math.round(progress * 100)}%` : "Importing…") : "Add"}
  </button>
</form>
