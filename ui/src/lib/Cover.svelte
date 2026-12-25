<script module lang="ts">
  const wave = [3, 8, 5, 14, 22, 10, 16, 7, 18, 11, 4, 9, 15, 6];
  /** A hint of what is inside, along the bottom. */
  const ART: Record<string, string> = {
    article: '<path d="M0 4h100M0 11h100M0 18h64"/>',
    book: '<path d="M0 11h62M0 18h100"/>',
    podcast: `<path d="${wave.map((h, i) => `M${4 + i * 7} ${12 - h / 2}v${h}`).join("")}"/>`,
    video: '<path d="M1 2h26v20H1zM37 2h26v20H37zM73 2h26v20H73z"/>',
  };
</script>

<script lang="ts">
  import Icon from "./Icon.svelte";
  import { kindOf } from "./kinds";

  /** A drawn cover: works have no pictures of their own. Its width is the container's. */
  let { title, kind, language }: { title: string; kind: string; language: string } = $props();
  const k = $derived(kindOf(kind));
</script>

<span class="cover" class:book={kind === "epub"} style="background: var(--c-{k.colour})">
  <span class="kind"><Icon name={k.icon} />{k.name}</span>
  <b lang={language}>{title}</b>
  <svg viewBox="0 0 100 24" aria-hidden="true">{@html ART[k.icon] ?? ART.article}</svg>
</span>

<style>
  .cover {
    display: flex;
    flex-direction: column;
    width: 100%;
    aspect-ratio: 3 / 4;
    padding: var(--sp-3);
    color: #fff;
    border-radius: 6px;
    text-align: left;
    overflow: hidden;
  }
  .book {
    border-left: 7px solid rgba(0, 0, 0, 0.28);
  }
  .kind {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--t-xs);
  }
  .kind :global(svg) {
    width: 16px;
    height: 16px;
  }
  svg {
    flex: none;
    width: 100%;
    margin-top: auto;
    padding-top: var(--sp-2);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.2;
    opacity: 0.6;
  }
  b {
    min-height: 0;
    font: 650 16px/1.22 var(--read);
    margin-top: 10px;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
</style>
