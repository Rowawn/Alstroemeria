<script lang="ts">
  // The menu: a bar on top, a slim rail on the left, or the tab bar of the phone layout (SPEC §3.1). One set of buttons in
  // one order; only the CSS differs. The space it takes is in `--frame-*` (app.css).
  import type { Language } from "./api";
  import { due } from "./due.svelte";
  import Icon from "./Icon.svelte";
  import { options } from "./options.svelte";
  import { palette } from "./palette.svelte";
  import { PLACES, route } from "./route.svelte";
  import { sync } from "./sync.svelte";

  let { languages, language }: { languages: Language[]; language: string } = $props();

  const status = $derived(sync.available && sync.overview && sync.overview.peers.length > 0 ? sync.overview.status : null);
  const syncText = $derived(status?.state === "syncing" ? "Syncing…" : status?.state === "error" ? "Sync error" : "Synced");
</script>

<header class="frame-menu" class:reading={!!route.now.reading}>
  <div class="brand"><Icon name="flower" /><span>Alstroemeria</span></div>
  <nav aria-label="Main">
    {#each PLACES as p (p.id)}
      <button aria-current={route.now.place === p.id ? "page" : undefined} onclick={() => route.open(p.id)}>
        <Icon name={p.id} />
        <span class="title" data-title={p.title}>{p.title}</span>
        {#if p.id === "review" && due.count}
          <span class="count" aria-label="{due.count} to review">{due.count > 999 ? "999+" : due.count}</span>
        {/if}
      </button>
    {/each}
  </nav>
  <div class="tools">
    <select aria-label="Language you are learning" value={language} onchange={(e) => options.setLanguage(e.currentTarget.value)}>
      {#each languages as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
    </select>
    {#if status}
      <button class="quiet sync {status.state}" title={status.message ?? syncText} aria-label="Devices: {syncText}" onclick={() => route.open("settings", "devices")}>
        <span class="dot"></span><span class="text">{syncText}</span>
      </button>
    {/if}
    <button class="quiet commands" title="Commands (Ctrl/Cmd+K)" aria-label="Commands" onclick={() => palette.toggle()}>⌘</button>
  </div>
</header>

<style>
  header {
    position: sticky;
    top: 0;
    z-index: 10;
    height: var(--menu-top);
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: var(--sp-2);
    padding: env(safe-area-inset-top, 0px) var(--sp-5) 0;
    background: var(--bg);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-weight: 700;
    letter-spacing: -0.01em;
  }
  .brand :global(svg) {
    width: 24px;
    height: 24px;
    color: var(--accent);
  }
  nav {
    display: flex;
    gap: var(--sp-1);
  }
  nav button {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    min-height: 40px;
    border: 0;
    background: none;
    color: var(--muted);
  }
  @media (hover: hover) {
    nav button:hover:not(:disabled) {
      color: var(--fg);
    }
  }
  nav button[aria-current],
  nav button[aria-current]:hover {
    background: var(--soft);
    color: var(--fg);
    font-weight: 600;
  }
  nav button[aria-current] :global(svg) {
    color: var(--accent);
  }
  /* Room for the bold title, so that the others don't move when one is chosen. */
  .title::after {
    content: attr(data-title);
    display: block;
    height: 0;
    overflow: hidden;
    visibility: hidden;
    font-weight: 600;
  }
  .count {
    display: inline-grid;
    place-items: center;
    min-width: 20px;
    height: 20px;
    padding: 0 5px;
    border-radius: 10px;
    background: var(--accent);
    color: var(--on-accent);
    font-size: var(--t-xs);
    font-weight: 700;
  }
  .tools {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--sp-1);
    min-width: 0;
  }
  select {
    border-color: transparent;
    background-color: var(--raised);
  }
  .sync {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
    white-space: nowrap;
    font-size: var(--t-s);
    color: var(--muted);
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--ok);
  }
  .sync.syncing .dot {
    background: var(--accent);
    animation: pulse 1s infinite;
  }
  .sync.error .dot {
    background: var(--warn);
  }
  .commands {
    min-width: var(--ctl-h);
    color: var(--muted);
  }
  @keyframes pulse {
    50% {
      opacity: 0.3;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .sync.syncing .dot {
      animation: none;
    }
  }
  /* Narrow, but not a phone. */
  @media (max-width: 1000px) {
    .brand span,
    .sync .text {
      display: none;
    }
    header {
      grid-template-columns: auto 1fr auto;
      padding-left: var(--sp-4);
      padding-right: var(--sp-4);
    }
    nav {
      justify-content: center;
    }
    nav button {
      padding: 0 var(--sp-2);
    }
  }

  :global(:root[data-menu="side"]) header {
    position: fixed;
    inset: 0 auto 0 0;
    width: var(--menu-side);
    height: auto;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    padding: calc(var(--sp-4) + env(safe-area-inset-top, 0px)) var(--sp-2) var(--sp-3);
    background: var(--panel);
    border-right: 1px solid var(--border);
    overflow-y: auto;
  }
  :global(:root[data-menu="side"]) .brand {
    justify-content: center;
    margin-bottom: var(--sp-3);
  }
  :global(:root[data-menu="side"]) :is(.brand span, .sync .text) {
    display: none;
  }
  :global(:root[data-menu="side"]) nav {
    flex-direction: column;
    flex: 1 0 auto;
  }
  :global(:root[data-menu="side"]) nav button {
    flex-direction: column;
    justify-content: center;
    gap: 2px;
    min-height: 56px;
    padding: 0;
    font-size: var(--t-xs);
  }
  :global(:root[data-menu="side"]) .count {
    position: absolute;
    top: 4px;
    left: calc(50% + 4px);
  }
  :global(:root[data-menu="side"]) .tools {
    flex-direction: column;
    align-items: stretch;
  }
  :global(:root[data-menu="side"]) .tools select {
    padding: 0 16px 0 var(--sp-1);
    background-position: right 3px center;
    font-size: var(--t-xs);
  }
  :global(:root[data-menu="side"]) .sync {
    justify-content: center;
  }

  /* The phone layout, whichever menu is chosen (same condition as in app.css). */
  @media (max-width: 760px), (max-height: 500px) and (pointer: coarse) {
    :global(:root[data-menu]) header {
      position: static;
      width: auto;
      height: calc(52px + env(safe-area-inset-top, 0px));
      display: flex;
      flex-direction: row;
      align-items: center;
      justify-content: space-between;
      padding: env(safe-area-inset-top, 0px) var(--sp-3) 0 var(--sp-4);
      background: none;
      border: 0;
      overflow: visible;
    }
    :global(:root[data-menu]) header.reading {
      display: none;
    }
    :global(:root[data-menu]) .brand {
      margin: 0;
    }
    :global(:root[data-menu]) header .brand span {
      display: inline;
    }
    :global(:root[data-menu]) header .sync .text {
      display: none;
    }
    :global(:root[data-menu]) nav {
      position: fixed;
      z-index: 10;
      inset: auto 0 0;
      height: var(--menu-tabs);
      flex-direction: row;
      gap: 0;
      padding: var(--sp-1) var(--sp-1) calc(var(--sp-1) + env(safe-area-inset-bottom, 0px));
      background: var(--panel);
      border-top: 1px solid var(--border);
    }
    :global(:root[data-menu]) nav button {
      flex: 1 1 0;
      min-width: 0;
      min-height: 50px;
      flex-direction: column;
      justify-content: center;
      gap: 2px;
      padding: 0;
      font-size: var(--t-xs);
    }
    :global(:root[data-menu]) .count {
      position: absolute;
      top: 0;
      left: calc(50% + 6px);
    }
    :global(:root[data-menu]) .tools {
      flex-direction: row;
      align-items: center;
    }
    :global(:root[data-menu]) .tools select {
      font-size: inherit;
      padding: 0 calc(var(--sp-3) + 16px) 0 var(--sp-3);
      background-position: right var(--sp-2) center;
    }
  }
</style>
