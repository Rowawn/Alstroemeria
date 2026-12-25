<script lang="ts">
  import Dialog from "./Dialog.svelte";
  import { SHORTCUTS } from "./reader-keys";

  let { onClose }: { onClose: () => void } = $props();
</script>

<Dialog title="Keyboard shortcuts" width="32rem" {onClose}>
  {#snippet children()}
    <dl>
      {#each SHORTCUTS as s (s.does)}
        <dt>{#each s.keys as k (k)}{#if k === "–"}–{:else}<kbd>{k}</kbd>{/if}{/each}</dt>
        <dd>{s.does}</dd>
      {/each}
    </dl>
  {/snippet}
</Dialog>

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.5rem 1rem;
    align-items: baseline;
    margin: 0;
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
