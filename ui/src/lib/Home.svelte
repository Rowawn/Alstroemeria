<script lang="ts">
  import { api, type Language, type ReadingPosition, type Work } from "./api";
  import Cover from "./Cover.svelte";
  import { due } from "./due.svelte";
  import { route } from "./route.svelte";
  import { sync } from "./sync.svelte";

  let { language, onOpen }: { language: Language; onOpen: (partId: string) => void } = $props();

  let works = $state<Work[] | null>(null);
  let positions = $state<ReadingPosition[]>([]);
  let error = $state("");

  // Another device may have read on or added something.
  $effect(() => {
    void (sync.tick + sync.moved);
    void load();
  });
  async function load() {
    try {
      [works, positions] = await Promise.all([api.works(), api.positions()]);
      error = "";
    } catch (e) {
      error = String(e);
    }
  }

  const mine = $derived((works ?? []).filter((w) => w.language === language.id));
  const next = $derived.by(() => {
    for (const p of positions) {
      const work = p.finished ? undefined : mine.find((w) => w.id === p.workId);
      if (work) return { p, work };
    }
    return null;
  });
  const where = (p: ReadingPosition) => {
    const part = p.partCount > 1 ? (p.partTitle ?? `Part ${p.partIndex + 1} of ${p.partCount}`) : "";
    return [part, `${Math.round(p.progress * 100)}% read`].filter(Boolean).join(" · ");
  };
</script>

{#if error}
  <p class="error" role="alert">{error}</p>
{:else if works}
  {#if next}
    <h1>Continue where you left off</h1>
    <section class="continue">
      <Cover title={next.work.title} kind={next.work.kind} language={language.id} />
      <div>
        <h2 lang={language.id}>{next.work.title}</h2>
        <p class="muted small">{where(next.p)}</p>
        <button class="primary big" onclick={() => onOpen(next.p.partId)}>Continue</button>
      </div>
    </section>
  {:else}
    <h1>Read or listen</h1>
    <section class="box row">
      {#if mine.length}
        <p class="grow">Nothing is open in {language.name}. Pick something from your library.</p>
        <button class="primary" onclick={() => route.open("library")}>Open Library</button>
      {:else}
        <p class="grow">There is nothing in {language.name} yet. Add a text, a book, an article, or audio or video with subtitles.</p>
        <button class="primary" onclick={() => route.open("library")}>Add something</button>
      {/if}
    </section>
  {/if}

  {#if due.count !== null}
    <section class="box row review" aria-label="Review">
      <p class="grow">
        {#if due.count}<strong>{due.count} {due.count === 1 ? "card" : "cards"} to review</strong>{:else}<span class="muted">No reviews due.</span>{/if}
      </p>
      {#if due.count}<button onclick={() => route.open("review")}>Review now</button>{/if}
    </section>
  {/if}
{/if}

<style>
  h1 {
    font-size: var(--t-m);
    font-weight: 500;
    letter-spacing: 0;
    color: var(--muted);
    margin-bottom: var(--sp-3);
  }
  .continue {
    display: grid;
    grid-template-columns: 138px minmax(0, 1fr);
    gap: var(--sp-5);
    align-items: center;
  }
  .continue h2 {
    font: 650 28px/1.18 var(--read);
    margin: 0;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
  }
  .continue p {
    margin: var(--sp-2) 0 var(--sp-4);
  }
  .box p {
    margin: 0;
    min-width: 12rem;
  }
  .review {
    margin-top: var(--sp-5);
  }
  @media (max-width: 760px) {
    .continue {
      grid-template-columns: 112px minmax(0, 1fr);
      gap: var(--sp-4);
    }
    .continue h2 {
      font-size: 21px;
    }
    .continue button {
      width: 100%;
    }
  }
</style>
