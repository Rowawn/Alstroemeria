<script lang="ts">
  import { onMount } from "svelte";
  import { extHost, extUrl } from "./ext";
  import { frameSound } from "./ext/frame-sound";
  import { themeVariables } from "./ext/render";
  import type { ExtInfo } from "./ext/types";
  import { mediaUrl } from "./api";
  import { options } from "./options.svelte";

  // Full-size sandboxed iframe for an extension screen (SPEC §11.1), same protocol as panels (§6.9.7): opaque origin, no
  // network, calls relayed by this host. `payload` is sent when the frame is ready and again when it changes (`open` event).
  // The screen also learns the active language and whether it can be seen: one that stays loaded must fall silent when not.
  // Its frame fills the height left in a column; `inline` ones are as tall as their page, among the app's own controls.
  let { ext, screenId, language, visible = true, inline = false, payload = null, nonce = 0 }: {
    ext: ExtInfo;
    screenId: string;
    language: string;
    visible?: boolean;
    inline?: boolean;
    payload?: unknown;
    nonce?: number;
  } = $props();

  // svelte-ignore state_referenced_locally
  const sound = frameSound(ext.id);
  $effect(() => sound.show(visible));
  let frame: HTMLIFrameElement | undefined = $state();
  let ready = $state(false);
  let height = $state(0);
  const screen = $derived(ext.contributes.screens.find((s) => s.id === screenId));
  const src = $derived(screen ? extUrl(ext.id, screen.entry) : "");

  // Hidden until its page is there: browsers paint an empty frame white, whatever the theme.
  let shown = $state(false);
  const post = (msg: unknown) => frame?.contentWindow?.postMessage(msg, "*");
  // A snapshot: state proxies can't be sent to a frame.
  const sendOpen = () => post({ type: "alst-event", name: "open", payload: $state.snapshot(payload) });

  const sendTheme = () => post({ type: "alst-theme", cssVariables: themeVariables(), mediaBase: mediaUrl("").replace(/\/$/, "") });

  async function onMessage(e: MessageEvent) {
    if (!frame || e.source !== frame.contentWindow) return;
    const m = e.data as { type?: string; id?: number; method?: string; params?: unknown };
    if (!m || typeof m !== "object") return;
    if (m.type === "alst-ready") {
      sendTheme();
      ready = true;
      shown = true;
      return;
    }
    if (m.type === "alst-size") {
      const h = (m as { height?: unknown }).height;
      if (typeof h === "number" && h > 0) height = Math.min(h, 20_000);
      return;
    }
    if (m.type !== "alst-call" || typeof m.id !== "number" || typeof m.method !== "string") return;
    try {
      sound.check(m.method);
      const result =
        m.method === "panel.message"
          ? await extHost.panelMessage(ext, language, screenId, m.params)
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

  // In this order, so that a screen knows its language and whether it may make sound before it is asked to open something.
  $effect(() => {
    if (ready) post({ type: "alst-event", name: "quiet", payload: options.quiet === "on" });
  });
  $effect(() => {
    if (ready) post({ type: "alst-event", name: "language", payload: language });
  });
  $effect(() => {
    if (ready) post({ type: "alst-event", name: "visible", payload: visible });
  });
  $effect(() => {
    void nonce;
    if (ready && payload != null) sendOpen();
  });
</script>

{#if screen}
  <div class="frame" class:inline style:height={inline && height ? `${height + 2}px` : undefined}><iframe bind:this={frame} title={screen.title} {src} class:shown onload={() => (shown = true)} sandbox="allow-scripts" allow="autoplay"></iframe></div>
{:else}
  <p class="error">Screen '{screenId}' not found.</p>
{/if}

<style>
  .frame {
    display: grid;
    flex: 1;
    min-height: 24rem;
    background: var(--bg);
    overflow: hidden;
  }
  .inline {
    flex: none;
    height: 40rem;
    min-height: 0;
    border: 1px solid var(--border);
    border-radius: var(--r-box);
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
