<script lang="ts">
  import type { DictNote, DictResult } from "./api";

  /** One dictionary entry: each sense on its own line with a button to use it, and the rest collapsed. */
  let { entry, language, onUse }: { entry: DictResult; language: string; onUse: (sense: string) => void } = $props();

  const LABELS: Record<DictNote["kind"], string> = {
    grammar: "Grammar",
    etymology: "Etymology",
    examples: "Examples",
    synonyms: "Synonyms",
    antonyms: "Antonyms",
  };
  const groups = $derived(
    (Object.keys(LABELS) as DictNote["kind"][])
      .map((kind) => ({ kind, texts: (entry.notes ?? []).filter((n) => n.kind === kind).map((n) => n.text) }))
      .filter((g) => g.texts.length),
  );
</script>

<div class="muted small">{entry.dictTitle}</div>
<strong lang={language}>{entry.term}</strong>{#if entry.reading} <span class="muted" lang={language}>{entry.reading}</span>{/if}
{#each entry.glossary as sense, i (i)}
  <div class="gloss">
    <button class="use" onclick={() => onUse(sense)} title="Add to translation" aria-label={`Add to translation: ${sense.split("\n")[0]}`}>＋</button>
    <span>{#if entry.senseLabels?.[i]}<span class="muted labels">{entry.senseLabels[i]}</span>{/if}{sense}</span>
  </div>
{/each}
{#if groups.length}
  <details>
    <summary class="muted">{groups.map((g) => LABELS[g.kind]).join(" · ")}</summary>
    {#each groups as g (g.kind)}
      <div class="note">
        <span class="muted">{LABELS[g.kind]}</span>
        {#each g.texts as t, i (i)}<div>{t}</div>{/each}
      </div>
    {/each}
  </details>
{/if}

<style>
  .small {
    font-size: 0.8rem;
    margin: 0.2rem 0 0;
  }
  .gloss {
    display: flex;
    align-items: baseline;
    gap: 0.2rem;
    white-space: pre-line;
    font-size: 0.9rem;
  }
  .gloss > span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .labels {
    margin-right: 0.35rem;
    font-size: 0.8rem;
    font-style: italic;
  }
  .use {
    border: none;
    padding: 0.1rem 0.4rem;
    background: transparent;
  }
  details {
    margin: 0.2rem 0 0 0.3rem;
    font-size: 0.8rem;
  }
  summary {
    cursor: pointer;
  }
  .note {
    margin: 0.3rem 0 0 0.8rem;
    white-space: pre-line;
    overflow-wrap: anywhere;
  }
</style>
