<script lang="ts">
  import { Import } from "./adding.svelte";
  import { api, type Feed } from "./api";

  let { language, onDone }: { language: string; onDone: () => void } = $props();

  let url = $state("");
  let feed = $state<Feed | null>(null);
  let feedUrl = "";
  let loading = $state(false);
  /** The episode being added, and those added since the window opened. */
  let importing = $state<string | null>(null);
  let added = $state<string[]>([]);
  const job = new Import();

  async function load(event: Event) {
    event.preventDefault();
    job.error = "";
    loading = true;
    try {
      feed = await api.podcastFeed(url.trim());
      feedUrl = url.trim();
    } catch (e) {
      job.fail(e);
    } finally {
      loading = false;
    }
  }

  async function add(guid: string) {
    importing = guid;
    await job.run(() => api.podcastImport(language, feedUrl, guid), () => {
      added.push(guid);
      onDone();
    });
    importing = null;
  }

  const hasTranscript = (e: Feed["episodes"][number]) => e.transcripts.length > 0 && !!e.audioUrl;
</script>

<form class="form" onsubmit={load}>
  <label>Address of the feed (RSS) <input type="url" placeholder="https://…" bind:value={url} required /></label>
  <button class="primary" type="submit" disabled={loading || job.busy}>{loading ? "Loading…" : "Load episodes"}</button>
</form>
{#if job.error}<p class="error" role="alert">{job.error}</p>{/if}
{#if feed}
  <h3>{feed.title}</h3>
  <p class="muted small">
    An episode with a transcript in the feed comes with its text. The others are added as audio only; an installed transcriber (such as Whisper) can write
    the text later.
  </p>
  <ul>
    {#each feed.episodes.slice(0, 100) as e (e.guid)}
      <li>
        <span class="grow">
          {e.title}
          <span class="muted small">{[e.duration, hasTranscript(e) ? "with transcript" : e.audioUrl ? "audio only" : "no audio"].filter(Boolean).join(" · ")}</span>
        </span>
        {#if added.includes(e.guid)}
          <span class="muted small">Added</span>
        {:else if e.audioUrl}
          <button aria-label="Add {e.title}" disabled={job.busy} onclick={() => add(e.guid)}>{importing === e.guid ? "Downloading…" : "Add"}</button>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-height: 44px;
    padding: var(--sp-2) 0;
  }
  li + li {
    border-top: 1px solid var(--border);
  }
  .grow {
    overflow-wrap: anywhere;
  }
  .grow > span {
    display: block;
  }
</style>
