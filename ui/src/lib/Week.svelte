<script lang="ts">
  /** Time spent on each of the last days, today last, which is learning day `day` (a local date counted from 1970). */
  let { seconds, day }: { seconds: number[]; day: number } = $props();

  const minutes = $derived(seconds.map((s) => (s > 0 ? Math.max(1, Math.round(s / 60)) : 0)));
  const total = $derived(minutes.reduce((a, b) => a + b, 0));
  const active = $derived(minutes.filter(Boolean).length);
  // Not against the longest day alone: one short day would look like a full one.
  const full = $derived(Math.max(30, ...minutes));
  const name = (back: number, style: "short" | "long") =>
    new Date((day - back) * 86_400_000).toLocaleDateString("en", { weekday: style, timeZone: "UTC" });
</script>

{#if total}
  <section aria-labelledby="week">
    <h2 id="week">Last 7 days <span class="muted small">{total} min on {active} {active === 1 ? "day" : "days"}</span></h2>
    <ul>
      {#each minutes as m, i (i)}
        {@const back = minutes.length - 1 - i}
        <li class:now={!back} title="{m} min">
          <i style:--h="{(100 * m) / full}%"></i>
          <span aria-hidden="true">{back ? name(back, "short") : "Today"}</span>
          <span class="only-read">{back ? name(back, "long") : "Today"}: {m} minutes</span>
        </li>
      {/each}
    </ul>
    <p class="muted small">Reviews, listening, practice and parts you finished. Time in a part you haven't finished isn't counted.</p>
  </section>
{/if}

<style>
  section {
    margin-top: var(--sp-6);
    max-width: 400px;
  }
  h2 {
    margin: 0;
    font-size: var(--t-m);
  }
  h2 span {
    font-weight: 400;
    margin-left: var(--sp-2);
  }
  ul {
    display: flex;
    gap: var(--sp-3);
    list-style: none;
    margin: var(--sp-3) 0 0;
    padding: 0;
  }
  li {
    flex: 1;
    min-width: 0;
    position: relative;
    text-align: center;
    font-size: var(--t-xs);
    color: var(--muted);
  }
  i {
    display: flex;
    align-items: flex-end;
    height: 28px;
    margin-bottom: 4px;
    border-bottom: 1px solid var(--ctl-line);
  }
  i::after {
    content: "";
    width: 100%;
    height: var(--h);
    background: var(--accent);
    border-radius: 3px 3px 0 0;
  }
  .now {
    color: var(--fg);
    font-weight: 650;
  }
  .only-read {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
