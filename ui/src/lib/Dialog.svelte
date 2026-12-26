<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import { openDialog } from "./route.svelte";

  /** A window over the page with a title and a close button. Esc and a click beside it close it too. */
  let { title, language, width = "28rem", onClose, back, children }: {
    title: string;
    /** Of the title, when it is the learner's text. */
    language?: string;
    width?: string;
    onClose: () => void;
    /** Shows an arrow before the title. The system's Back does this too, instead of closing. */
    back?: () => void;
    children: Snippet<[() => void]>;
  } = $props();

  let el: HTMLDialogElement;
  const id = $props.id();
  const show = (d: HTMLDialogElement) => {
    el = d;
    d.showModal();
    // Not the button that closes it.
    d.querySelector<HTMLElement>(".body :is(button, input, textarea)")?.focus();
    return openDialog(() => (back ? back() : d.close()));
  };
  const close = () => el.close();
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog {@attach show} aria-labelledby={id} onclose={onClose} onclick={(e) => e.target === el && close()} style:--w={width}>
  <div class="head">
    {#if back}<button class="quiet icon" aria-label="Back" onclick={back}><Icon name="back" /></button>{/if}
    <h2 {id} lang={language}>{title}</h2>
    <button class="quiet icon" aria-label="Close" onclick={close}><Icon name="close" /></button>
  </div>
  <div class="body">{@render children(close)}</div>
</dialog>

<style>
  dialog {
    width: min(var(--w), calc(100vw - 2 * var(--sp-4)));
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    padding: var(--sp-2) var(--sp-2) var(--sp-2) var(--sp-4);
    background: var(--panel);
  }
  .head:has(> button:first-child) {
    padding-left: var(--sp-2);
  }
  h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: var(--t-m);
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  .body {
    padding: 0 var(--sp-4) var(--sp-4);
  }
</style>
