<script lang="ts">
  import { onMount } from "svelte";
  import { extHost, extUrl } from "./ext";
  import { frameSound } from "./ext/frame-sound";
  import { themeVariables } from "./ext/render";
  import type { ExtInfo } from "./ext/types";

  // Sandboxed iframe for a panel (SPEC §6.9.7). The frame has an opaque origin and no network; it talks to this
  // host with postMessage, and the host relays to the extension's worker or to permitted `alst.*` calls.
  let { ext, panelId, language, refresh, onClose }: {
    ext: ExtInfo;
    panelId: string;
    language: string;
    refresh: number;
    onClose: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  const sound = frameSound(ext.id);
  let frame: HTMLIFrameElement | undefined = $state();
  const panel = $derived(ext.contributes.panels.find((p) => p.id === panelId));
  const src = $derived(panel ? extUrl(ext.id, panel.entry) : "");

  // Hidden until its page is there: browsers paint an empty frame white, whatever the theme.
  let shown = $state(false);
  const post = (msg: unknown) => frame?.contentWindow?.postMessage(msg, "*");

  const sendTheme = () => post({ type: "alst-theme", cssVariables: themeVariables() });

  async function onMessage(e: MessageEvent) {
    // Only this iframe: its origin is opaque, so identify it by window, never by origin.
    if (!frame || e.source !== frame.contentWindow) return;
    const m = e.data as { type?: string; id?: number; method?: string; params?: unknown };
    if (!m || typeof m !== "object") return;
    if (m.type === "alst-ready") {
      sendTheme();
      shown = true;
      return;
    }
    if (m.type !== "alst-call" || typeof m.id !== "number" || typeof m.method !== "string") return;
    try {
      sound.check(m.method);
      const result =
        m.method === "panel.message"
          ? await extHost.panelMessage(ext, language, panelId, m.params)
          : await extHost.serveApi(ext, `alst.${m.method}`, m.params);
      post({ type: "alst-result", id: m.id, result: result ?? null });
    } catch (err) {
      post({ type: "alst-result", id: m.id, error: { message: err instanceof Error ? err.message : String(err) } });
    }
  }

  onMount(() => {
    const dark = matchMedia("(prefers-color-scheme: dark)");
    window.addEventListener("message", onMessage);
    dark.addEventListener("change", sendTheme);
    return () => {
      sound.show(false);
      window.removeEventListener("message", onMessage);
      dark.removeEventListener("change", sendTheme);
    };
  });

  // Tell the panel when the reader's data changed so it can re-ask the extension.
  $effect(() => {
    void refresh;
    post({ type: "alst-event", name: "refresh" });
  });
</script>

<div class="host">
  <div class="head row">
    <strong>{panel?.title ?? panelId}</strong>
    <span class="muted grow">{ext.name}</span>
    <button onclick={onClose} aria-label="Close panel">✕</button>
  </div>
  {#if panel}
    <div class="frame"><iframe bind:this={frame} title={panel.title} {src} class:shown onload={() => (shown = true)} sandbox="allow-scripts"></iframe></div>
  {:else}
    <p class="error">Panel '{panelId}' not found.</p>
  {/if}
</div>

<style>
  .host {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .head {
    flex-wrap: nowrap;
    margin-bottom: var(--sp-2);
  }
  .frame {
    display: grid;
    flex: 1;
    min-height: 0;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--panel);
    overflow: hidden;
  }
  iframe {
    display: block;
    width: 100%;
    height: 100%;
    border: none;
    visibility: hidden;
  }
  iframe.shown {
    visibility: visible;
  }
</style>
