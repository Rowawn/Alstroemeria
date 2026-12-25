<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { api, type Language } from "./api";
  import { extHost } from "./ext";
  import { openScreen } from "./ext/screens.svelte";
  import type { ExtInfo } from "./ext/types";
  import { errorText } from "./langdata-state.svelte";
  import { toast } from "./notify.svelte";

  let { languages, onOpenExtensions, onChanged }: { languages: Language[]; onOpenExtensions: () => void; onChanged: () => void } = $props();

  type Pin = Awaited<ReturnType<typeof api.nativePins>>[number];
  let pins = $state<Pin[]>([]);
  let transcribers = $state<{ ext: ExtInfo; title: string; languages: string[] }[]>([]);
  let sure = $state(false);
  let busy = $state("");
  let progress = $state<{ done: number; total: number } | null>(null);
  let error = $state("");

  const mb = (b: number) => `${Math.round(b / 1048576)} MB`;

  async function refresh() {
    try {
      pins = await api.nativePins();
      const list = await api.extensions();
      transcribers = list.extensions
        .filter((e) => e.enabled && !e.blocked)
        .flatMap((ext) => (ext.contributes.transcribers ?? []).map((t) => ({ ext, title: t.title, languages: t.languages })));
      onChanged();
    } catch (e) {
      error = errorText(e);
    }
  }

  async function install(p: Pin) {
    busy = p.id;
    error = "";
    progress = null;
    try {
      await api.installPinned(p.id);
      extHost.clearError(p.id);
      toast(`${p.name} installed`);
      sure = false;
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = "";
      progress = null;
      await refresh();
    }
  }

  onMount(() => {
    void refresh();
    const un = listen<{ id: string; done: number; total: number }>("ext:pin-progress", (e) => (progress = { done: e.payload.done, total: e.payload.total }));
    return () => void un.then((f) => f());
  });

  const langName = (id: string) => (id === "*" ? "every language" : (languages.find((l) => l.id === id)?.name ?? id));
</script>

<h2>Transcription</h2>
<p class="muted">
  Turn audio and video with no subtitles into text you can read and click, on this device. A part with audio and no text shows a
  Transcribe button in the reader.
</p>

{#if error}<p class="error">{error}</p>{/if}

<div class="card">
  <h3>Installed transcribers</h3>
  {#each transcribers as t (t.ext.id + t.title)}
    <div class="row">
      <strong>{t.title}</strong>
      <span class="muted">{t.ext.name} · {t.languages.map(langName).join(", ")}</span>
      <span class="grow"></span>
      {#each t.ext.contributes.screens ?? [] as s (s.id)}
        <button onclick={() => openScreen(t.ext.id, s.id, null)}>Models and options…</button>
      {/each}
    </div>
  {:else}
    <p class="muted">None yet.</p>
  {/each}
</div>

{#each pins.filter((p) => !p.installedVersion) as p (p.id)}
  <div class="card">
    <h3>{p.name}</h3>
    {#if !p.availableHere}
      <p class="muted">Not available on this device.</p>
    {:else if !p.published}
      <p class="muted">This version has not been published yet. If you have the <code>.alext</code> file, install it from the Extensions tab.</p>
      <button onclick={onOpenExtensions}>Open Extensions</button>
    {:else}
      <p class="danger">
        <strong>This extension runs native code without a sandbox.</strong> It can read and change your files, use the network and the
        microphone, like Alstroemeria itself. Install only if you trust {p.author}.
      </p>
      <label class="row"><input type="checkbox" bind:checked={sure} /> I trust {p.author} and want to run this native code</label>
      <div class="row">
        <button class="primary" disabled={!sure || busy === p.id} onclick={() => install(p)}>
          {busy === p.id ? "Installing…" : `Install ${p.name.split(" ")[0]} (≈ ${mb(p.size)})`}
        </button>
        {#if progress && busy === p.id}<progress max={progress.total || 1} value={progress.done}></progress>{/if}
      </div>
      <p class="muted small">After installing, open <em>Models and options</em> to download a speech model (about 60-190 MB).</p>
    {/if}
  </div>
{/each}

<style>
  .card {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.7rem 0.9rem;
    margin: 0.6rem 0;
  }
  .grow {
    flex: 1;
  }
  .danger {
    color: #b3261e;
    border: 1px solid #b3261e;
    border-radius: 8px;
    padding: 0.4rem 0.6rem;
  }
  progress {
    flex: 1;
  }
</style>
