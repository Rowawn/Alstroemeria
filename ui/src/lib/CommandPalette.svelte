<script lang="ts">
  import { api } from "./api";
  import { extHost, readerBridge } from "./ext";
  import type { ExtInfo } from "./ext/types";
  import { palette } from "./palette.svelte";
  import { PLACES, route } from "./route.svelte";
  import { tick, untrack } from "svelte";

  // Ctrl/Cmd+K: the app's places, and commands contributed by the extensions active for the language (SPEC §6.9.7). `reader`
  // commands appear only while a part is open; `global` ones always. They run in the extension's worker (30 s limit).
  let { language }: { language: string } = $props();

  type Item = { key: string; title: string; from: string; run: () => unknown };
  const places: Item[] = PLACES.map((p) => ({ key: p.id, title: `Go to ${p.title}`, from: "", run: () => route.open(p.id) }));

  let query = $state("");
  let commands = $state<Item[]>([]);
  let cursor = $state(0);
  let input: HTMLInputElement | undefined = $state();
  let busy = $state(false);

  const shown = $derived(
    [...commands, ...places].filter((i) => `${i.title} ${i.from}`.toLowerCase().includes(query.trim().toLowerCase())),
  );

  $effect(() => {
    if (palette.open) untrack(() => void show());
  });

  async function show() {
    query = "";
    cursor = 0;
    commands = [];
    const before = document.activeElement as HTMLElement | null;
    void tick().then(() => input?.focus());
    returnTo = before;
    const reader = readerBridge.current;
    const lang = reader?.language ?? language;
    try {
      commands = (await api.resolveExtensions(lang)).active.flatMap((ext) =>
        ext.contributes.commands
          .filter((c) => (c.context ?? "global") === "global" || (c.context === "reader" && reader))
          .map((c) => ({
            key: `${ext.id}/${c.id}`,
            title: c.title,
            from: c.context === "reader" ? `${ext.name} · reader` : ext.name,
            run: () => command(ext, lang, c.id, c.context === "reader"),
          })),
      );
    } catch (e) {
      console.warn("command list failed", e);
    }
  }

  async function command(ext: ExtInfo, lang: string, id: string, forReader: boolean) {
    busy = true;
    const reader = readerBridge.current;
    const args = forReader && reader ? { language: reader.language, partId: reader.partId, workId: reader.workId } : { language: lang };
    await extHost.runCommand(ext, lang, id, args);
    busy = false;
  }

  let returnTo: HTMLElement | null = null;
  function close() {
    palette.open = false;
    returnTo?.focus?.();
  }
  function run(item: Item) {
    close();
    void item.run();
  }

  function onKey(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      if (palette.open) close();
      else palette.open = true;
      return;
    }
    if (!palette.open) return;
    if (e.key === "Escape") (e.preventDefault(), close());
    else if (e.key === "ArrowDown") (e.preventDefault(), (cursor = Math.min(cursor + 1, shown.length - 1)));
    else if (e.key === "ArrowUp") (e.preventDefault(), (cursor = Math.max(cursor - 1, 0)));
    else if (e.key === "Enter" && shown[cursor]) (e.preventDefault(), run(shown[cursor]));
  }
</script>

<svelte:window onkeydown={onKey} />

{#if route.now.reading}
  <!-- On a phone the reader has no menu to hold this button. -->
  <button class="fab" title="Commands (Ctrl/Cmd+K)" aria-label="Commands" disabled={busy} onclick={() => palette.toggle()}>⌘</button>
{/if}

{#if palette.open}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="backdrop" onclick={close}>
    <div class="palette" onclick={(e) => e.stopPropagation()} role="dialog" tabindex="-1" aria-label="Command palette">
      <input bind:this={input} bind:value={query} aria-label="Command" placeholder="Type a command…" oninput={() => (cursor = 0)} />
      {#if shown.length === 0}
        <p class="muted pad">No match.</p>
      {/if}
      {#each shown as item, i (item.key)}
        <button class="item" class:cur={i === cursor} onclick={() => run(item)} onmousemove={() => (cursor = i)}>
          <span>{item.title}</span>
          <span class="muted">{item.from}</span>
        </button>
      {/each}
    </div>
  </div>
{/if}

<style>
  .fab {
    display: none;
    position: fixed;
    right: 0.8rem;
    bottom: 0.8rem;
    z-index: 4; /* under the word window */
    border-radius: 50%;
    width: 2.4rem;
    height: 2.4rem;
    padding: 0;
    opacity: 0.8;
  }
  @media (max-width: 760px), (max-height: 500px) and (pointer: coarse) {
    .fab {
      display: block;
    }
  }
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--shade);
    z-index: 40;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 12vh;
  }
  .palette {
    width: min(34rem, calc(100vw - 2rem));
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.5rem;
    box-shadow: var(--shadow);
    max-height: 60vh;
    overflow: auto;
  }
  input {
    width: 100%;
    margin-bottom: 0.4rem;
  }
  .item {
    display: flex;
    justify-content: space-between;
    width: 100%;
    gap: 1rem;
    border: none;
    text-align: left;
    background: transparent;
  }
  .item.cur {
    background: var(--raised);
    outline: 1px solid var(--accent);
  }
  .pad {
    padding: 0.5rem;
  }
</style>
