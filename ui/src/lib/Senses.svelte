<script lang="ts">
  import type { DictResult, Language, ScanResult, TermView } from "./api";
  import DictEntry from "./DictEntry.svelte";
  import { byDictionary } from "./words";

  /** What the dictionaries say: for each form the first dictionary open, the others collapsed under their names. */
  let { tv, scan, language, onUse }: { tv: TermView; scan: ScanResult[]; language: Language; onUse: (sense: string) => void } = $props();
</script>

{#if scan.length}
  {#each scan as r, i (i)}
    <section>
      {#if r.reasons.length || scan.length > 1}
        <p class="muted" lang={language.id}>
          {r.matched}{#if r.reasons.length} ← {r.lemma} ({r.reasons.join(", ")}){/if}
        </p>
      {/if}
      {@render own(r.entries, r.matched)}
    </section>
  {/each}
{:else}
  {#if tv.headword}<section>{@render own(tv.entries, tv.text)}</section>{/if}
  {#each tv.forms as f (f.term)}
    <section>
      {#if tv.headword || tv.forms.length > 1}<p class="muted" lang={language.formWording}>{f.description}</p>{/if}
      {@render own(f.entries, f.term)}
      {#if !f.entries.length}<p class="muted">No definition of <span lang={language.id}>{f.term}</span> in your dictionaries.</p>{/if}
    </section>
  {/each}
  {#if !tv.headword && tv.entries.length}<section>{@render own(tv.entries, tv.text)}</section>{/if}
  {#if !tv.entries.length && !tv.forms.length}<p class="muted">Not in your dictionaries.</p>{/if}
{/if}

{#snippet own(entries: DictResult[], word: string)}
  {#each byDictionary(entries) as d, i (d.title)}
    {#if i === 0}
      <h4>{d.title}</h4>
      {@render list(d.entries, word)}
    {:else}
      <details>
        <summary>{d.title}</summary>
        {@render list(d.entries, word)}
      </details>
    {/if}
  {/each}
{/snippet}

{#snippet list(entries: DictResult[], word: string)}
  {#each entries as e, i (i)}
    <DictEntry entry={e} language={language.id} named={!!e.reading || entries.length > 1 || e.term !== word} {onUse} />
  {/each}
{/snippet}

<style>
  section + section {
    margin-top: var(--sp-4);
  }
  p {
    margin: 0;
  }
  h4 {
    margin: 0;
    line-height: 1.45;
    font-weight: 650;
    color: var(--muted);
  }
  summary {
    cursor: pointer;
    padding: var(--sp-1) 0;
    color: var(--muted);
  }
  details[open] > summary {
    font-weight: 650;
  }
</style>
