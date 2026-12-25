<script lang="ts">
  import { api, type HomeWork, type PartInfo } from "./api";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  /** The parts of a work, the learner's place marked, to open any of them. */
  let { work, language, place, parts: given, onOpen, onClose }: {
    work: { id: string; title: string };
    language: string;
    place: Pick<HomeWork, "partId" | "finished" | "readAt"> | null;
    /** When they are known already. */
    parts?: PartInfo[];
    onOpen: (partId: string) => void;
    onClose: () => void;
  } = $props();

  let loaded = $state.raw<PartInfo[] | null>(null);
  let error = $state("");
  const parts = $derived(given ?? loaded);
  $effect(() => {
    if (!given) api.parts(work.id).then((p) => (loaded = p), (e) => (error = String(e)));
  });
  const here = $derived(place && place.readAt !== null && !place.finished ? place.partId : null);
  const words = (n: number) => (n ? `${n.toLocaleString("en")} ${n === 1 ? "word" : "words"}` : "No text yet");
  const reveal = (li: HTMLElement) => {
    li.scrollIntoView({ block: "center" });
    li.querySelector("button")?.focus({ preventScroll: true });
  };
</script>

<Dialog title={work.title} {language} width="32rem" {onClose}>
  {#snippet children(close)}
    {#if error}<p class="error">{error}</p>{/if}
    {#if parts}
      <p class="muted small count">{parts.length} parts{place?.finished ? ", finished" : ""}</p>
      <ol>
        {#each parts as p, i (p.id)}
          <li {@attach p.id === here ? reveal : undefined}>
            <button class="quiet" aria-current={p.id === here ? "true" : undefined} onclick={() => { close(); onOpen(p.id); }}>
              <span class="n muted small">{i + 1}</span>
              <span class="name" lang={p.title ? language : undefined}>{p.title?.trim() || `Part ${i + 1}`}</span>
              <span class="muted small">{#if p.id === here}<span class="here"><Icon name="book" />You are here</span>{:else}{words(p.wordCount)}{/if}</span>
            </button>
          </li>
        {/each}
      </ol>
    {/if}
  {/snippet}
</Dialog>

<style>
  .count {
    margin: 0 0 var(--sp-2);
  }
  ol {
    list-style: none;
    margin: 0 calc(-1 * var(--sp-2));
    padding: 0;
  }
  li + li {
    border-top: 1px solid var(--border);
  }
  li button {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: 100%;
    min-height: 44px;
    padding: var(--sp-1) var(--sp-2);
    text-align: left;
    content-visibility: auto;
    contain-intrinsic-size: auto 44px;
  }
  .n {
    flex: none;
    min-width: 1.6em;
    text-align: right;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  button[aria-current] {
    background: var(--soft);
    font-weight: 600;
  }
  .here {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
    color: var(--accent);
  }
  .here :global(svg) {
    width: 16px;
    height: 16px;
  }
</style>
