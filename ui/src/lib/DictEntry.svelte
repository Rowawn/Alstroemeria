<script lang="ts">
  import type { DictNote, DictResult } from "./api";
  import Icon from "./Icon.svelte";

  /** One dictionary entry: each sense on its own line with a button to use it, and the rest collapsed. `named`: say the word it is for. */
  let { entry, language, named, onUse }: { entry: DictResult; language: string; named: boolean; onUse: (sense: string) => void } = $props();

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

{#if named}<p><strong lang={language}>{entry.term}</strong>{#if entry.reading}<span class="muted reading" lang={language}>{entry.reading}</span>{/if}</p>{/if}
{#each entry.glossary as sense, i (i)}
  <div class="gloss">
    <button class="quiet" onclick={() => onUse(sense)} title="Add to translation" aria-label={`Add to translation: ${sense.split("\n")[0]}`}><Icon name="plus" /></button>
    <span>{#if entry.senseLabels?.[i]}<span class="muted labels">{entry.senseLabels[i]}</span>{/if}{sense}</span>
  </div>
{/each}
{#each groups as g (g.kind)}
  <details>
    <summary>{LABELS[g.kind]}</summary>
    {#each g.texts as t, i (i)}<div class="note">{t}</div>{/each}
  </details>
{/each}

<style>
  p {
    margin: var(--sp-1) 0 0;
  }
  .reading {
    margin-left: var(--sp-2);
  }
  .gloss {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-2);
    white-space: pre-line;
    font-size: var(--t-m);
    line-height: 1.4;
  }
  .gloss > span {
    min-width: 0;
    /* In the middle of the button, which is as tall as a control. */
    padding-top: calc((var(--ctl-h) - 1.4em) / 2);
    overflow-wrap: anywhere;
  }
  .labels {
    margin-right: var(--sp-1);
    font-size: var(--t-s);
    font-style: italic;
  }
  .gloss button {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--ctl-h);
    padding: 0;
  }
  summary {
    cursor: pointer;
    padding: var(--sp-1) 0;
    color: var(--muted);
  }
  .note {
    margin: 0 0 var(--sp-2) var(--sp-4);
    white-space: pre-line;
    overflow-wrap: anywhere;
  }
</style>
