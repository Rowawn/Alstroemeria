<script module lang="ts">
  import type { IconName } from "./Icon.svelte";

  /** What a kind of work is called, and its colour and icon. */
  const KINDS: Record<string, { name: string; colour: string; icon: IconName }> = {
    epub: { name: "Book", colour: "teal", icon: "book" },
    text: { name: "Text", colour: "indigo", icon: "article" },
    article: { name: "Article", colour: "indigo", icon: "article" },
    audio: { name: "Audio", colour: "ochre", icon: "podcast" },
    video: { name: "Video", colour: "plum", icon: "video" },
  };
  export const kindOf = (kind: string) => KINDS[kind] ?? KINDS.text;
</script>

<script lang="ts">
  import Icon from "./Icon.svelte";

  /** A drawn cover: works have no pictures of their own. Its width is the container's. */
  let { title, kind, language }: { title: string; kind: string; language: string } = $props();
  const k = $derived(kindOf(kind));
</script>

<span class="cover" class:book={kind === "epub"} style="background: var(--c-{k.colour})">
  <span class="kind"><Icon name={k.icon} />{k.name}</span>
  <b lang={language}>{title}</b>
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
  b {
    font: 650 16px/1.22 var(--read);
    margin-top: 10px;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 6;
    line-clamp: 6;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
</style>
