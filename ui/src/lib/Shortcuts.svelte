<script lang="ts">
  import { SHORTCUTS } from "./reader-keys";

  let { onClose }: { onClose: () => void } = $props();
  // The native dialog keeps the focus inside, gives it back afterwards, and closes on Esc.
  const show = (d: HTMLDialogElement) => d.showModal();
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog {@attach show} aria-label="Keyboard shortcuts" onclose={onClose} onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="box">
    <div class="row head">
      <h3>Keyboard shortcuts</h3>
      <button onclick={onClose} aria-label="Close">✕</button>
    </div>
    <dl>
      {#each SHORTCUTS as s (s.does)}
        <dt>{#each s.keys as k (k)}{#if k === "–"}–{:else}<kbd>{k}</kbd>{/if}{/each}</dt>
        <dd>{s.does}</dd>
      {/each}
    </dl>
  </div>
</dialog>

<style>
  dialog {
    padding: 0;
    width: min(32rem, calc(100vw - 2rem));
    max-height: calc(100vh - 4rem);
    overflow: auto;
    color: inherit;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 0.4);
  }
  .box {
    padding: 1rem;
  }
  .head {
    justify-content: space-between;
  }
  h3 {
    margin: 0;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.5rem 1rem;
    align-items: baseline;
    margin: 0.8rem 0 0;
  }
  dt {
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
  }
  dd {
    margin: 0;
  }
  kbd {
    font: inherit;
    font-size: 0.85rem;
    padding: 0.05rem 0.45rem;
    white-space: nowrap;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 5px;
  }
</style>
