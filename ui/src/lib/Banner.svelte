<script lang="ts">
  import type { Snippet } from "svelte";
  /** A message across the top of the window, with its buttons at the end. */
  let { children, actions }: { children: Snippet; actions: Snippet } = $props();
</script>

<div class="banner" role="status">
  <div>{@render children()}</div>
  <div class="row">{@render actions()}</div>
</div>

<style>
  .banner {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    align-items: flex-start;
    border: 1px solid var(--border, #8886);
    border-radius: 8px;
    padding: 0.5rem 0.75rem;
    margin-bottom: 0.75rem;
  }
  .banner > :first-child {
    flex: 1 1 18rem;
  }
</style>
