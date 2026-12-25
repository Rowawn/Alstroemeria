<script lang="ts">
  import type { Snippet } from "svelte";
  import Cover from "./Cover.svelte";
  import Progress from "./Progress.svelte";

  /** A cover to open, with lines about it below, and a bar when `share` (percent) is known. */
  let { title, kind, language, lines, share = null, disabled = false, onOpen, more }: {
    title: string;
    kind: string;
    language: string;
    lines: string[];
    share?: number | null;
    disabled?: boolean;
    onOpen: () => void;
    /** A button beside the lines. */
    more?: Snippet;
  } = $props();
</script>

<div class="tile" class:has-more={more}>
  <button {title} {disabled} onclick={onOpen}>
    <Cover {title} {kind} {language} />
    <span class="lines small">
      {#each lines as line, i (i)}<span class:muted={i || lines.length === 1}>{line || "\u00a0"}</span>{/each}
    </span>
  </button>
  {#if more}<div class="more" style:--lines={lines.length}>{@render more()}</div>{/if}
  {#if share !== null}<Progress {share} />{/if}
</div>

<style>
  .tile {
    position: relative;
    min-width: 0;
  }
  button {
    display: block;
    width: 100%;
    height: auto;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    text-align: left;
  }
  button:hover:not(:disabled) {
    background: none;
    opacity: 0.9;
  }
  .lines {
    display: block;
    margin: var(--sp-2) 0 var(--sp-1);
  }
  .lines span {
    display: block;
    line-height: 20px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .has-more .lines {
    padding-right: var(--ctl-h);
  }
  .more {
    position: absolute;
    right: calc(-1 * var(--sp-2));
    bottom: var(--sp-1);
  }
</style>
