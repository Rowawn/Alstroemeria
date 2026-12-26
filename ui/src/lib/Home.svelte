<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { untrack } from "svelte";
  import { api, type HomeOverview, type HomeWork, type Language } from "./api";
  import { adding } from "./adding.svelte";
  import Cover from "./Cover.svelte";
  import { due } from "./due.svelte";
  import type { ScreenPlaces } from "./ext/places";
  import { openPlace } from "./ext/screens.svelte";
  import Icon from "./Icon.svelte";
  import KnownWords from "./KnownWords.svelte";
  import { kindOf } from "./kinds";
  import { caption, share, size, where } from "./library";
  import { options } from "./options.svelte";
  import * as plans from "./plan";
  import { applyQuiet, readMuted, type Muted } from "./quiet";
  import { route } from "./route.svelte";
  import { sync } from "./sync.svelte";
  import { FEW_WORDS } from "./setup.svelte";
  import Tile from "./Tile.svelte";
  import Week from "./Week.svelte";

  let { language, places, onOpen }: { language: Language; places: ScreenPlaces | null; onOpen: (partId: string) => void } = $props();

  let o = $state.raw<HomeOverview | null>(null);
  let plan = $state.raw<plans.Plan | null>(null);
  let error = $state("");
  const id = $derived(language.id);
  const review = $derived(places?.review?.ext.id);
  const can = $derived<plans.Can>({ review: !!places?.review, practice: !!places?.practice, quiet: options.quiet === "on" });
  const cards = $derived(o?.due ?? 0);

  // The plan of the day, per language on this device (`localStorage`).
  const key = (language: string) => `home.plan.${language}`;
  function saved(language: string): plans.Plan | null {
    try {
      const p = JSON.parse(localStorage.getItem(key(language)) ?? "null");
      return p && Array.isArray(p.steps) && Array.isArray(p.picks) && plans.LENGTHS.includes(p.minutes) ? p : null;
    } catch {
      return null;
    }
  }
  function keep(next: plans.Plan) {
    plan = next;
    localStorage.setItem(key(id), JSON.stringify(next));
  }

  // Another device may have read on or added something, and what the learner does is recorded in events.
  let changed = $state(0);
  let loading = 0;
  $effect(() => {
    void [sync.tick, sync.moved, due.count, changed];
    const language = id;
    const mine = ++loading;
    api.home(language).then(
      (now) => {
        if (mine !== loading) return;
        [o, error] = [now, ""];
      },
      (e) => mine === loading && (error = String(e)),
    );
  });
  $effect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const again = () => {
      clearTimeout(timer);
      timer = setTimeout(() => changed++, 300);
    };
    const seen = () => document.hidden || again();
    const stop = listen("alst:event", again);
    document.addEventListener("visibilitychange", seen);
    const day = setInterval(seen, 300_000); // a new day may have begun
    return () => {
      clearTimeout(timer);
      clearInterval(day);
      void stop.then((f) => f());
      document.removeEventListener("visibilitychange", seen);
    };
  });
  $effect(() => {
    if (!o || !places) return;
    const [now, n, how] = [o, cards, can];
    untrack(() => keep(plans.follow(plan ?? saved(id), now, n, how)));
  });

  const top = $derived(o && plans.front(o));
  const fresh = $derived(top?.readAt === null);
  const steps = $derived(plan?.steps ?? []);
  const next = $derived(steps.find((s) => !s.done));
  const minutes = (done: boolean) => steps.reduce((n, s) => n + (s.done === done ? s.minutes : 0), 0);
  const rows = $derived.by(() => {
    if (!o || !plan) return [];
    const { started, waiting } = plans.shelves(o, plan.steps);
    return [
      { title: "Also started", works: started },
      { title: "Waiting on the shelf", works: waiting },
    ].filter((r) => r.works.length);
  });
  // The lines the learner stopped at and the new words of the part take a look into the text, so they come after the rest.
  let glance = $state.raw<{ part: string; text: string; newWords: number } | null>(null);
  $effect(() => {
    if (!top?.words) return;
    const { partId, offset } = top;
    api.glance(partId, offset).then((g) => partId === top?.partId && (glance = { part: partId, ...g })).catch(() => {});
  });
  const lines = $derived(glance?.part === top?.partId ? glance : null);

  function start(s: plans.Step) {
    const w = o?.works.find((x) => x.id === s.work);
    if (s.kind === "review" || s.kind === "meanings") openPlace("review", { view: s.kind });
    else if (!w) changed++;
    else if (s.kind === "shadow") openPlace("practice", { mode: "shadow", language: id, workId: w.id, partId: w.partId, cue: { start: w.mediaMs ?? 0 } });
    else onOpen(w.partId);
  }
  function doNow(s: plans.Step) {
    keep(plans.takeFirst(plan!, s));
    start(s);
  }
  const setLength = (n: plans.Length) => n !== plan!.minutes && keep(plans.makePlan(o!, cards, n, can, plan!));

  // The setup of known words, offered while the language has few words with a status, until the learner says no.
  let few = $state(false);
  let setup = $state(false);
  const declined = (language: string) => `home.setup.${language}`;
  $effect(() => {
    void [sync.tick, changed];
    const language = id;
    if (localStorage.getItem(declined(language))) return;
    api.setupState(language).then((a) => language === id && (few = a.marked < FEW_WORDS)).catch(() => {});
  });
  function decline() {
    localStorage.setItem(declined(id), "1");
    few = false;
  }

  // Quiet and the sound of Review.
  let muted = $state<Muted | null>(null);
  $effect(() => {
    const ext = review;
    if (!ext) return;
    const quiet = untrack(() => options.quiet === "on");
    readMuted(ext)
      .then(async (now) => {
        // The learner turned Review's sound on again there: then it isn't quiet any more.
        if (quiet && now === false) setQuiet(false);
        else muted = quiet ? await applyQuiet(ext, true) : now;
      })
      .catch(() => {});
  });
  function setQuiet(on: boolean) {
    options.set("quiet", on ? "on" : "off");
    if (o && plan) keep(plans.makePlan(o, cards, plan.minutes, can, plan));
    if (review) applyQuiet(review, on).then((m) => (muted = m)).catch((e) => (error = `Review's sound could not be switched: ${e}`));
  }
  const soundNote = $derived.by(() => {
    if (options.quiet === "off") return "";
    const off = "No listening or speaking in the plan. Audio you start yourself in a text still plays.";
    if (!review || muted === null) return off;
    return muted === "quiet"
      ? `${off} Review makes no sound on this device until you turn Quiet off.`
      : `${off} You had already muted Review on this device, and it stays muted when you turn Quiet off.`;
  });
</script>

{#if error}<p class="error" role="alert">{error}</p>{/if}
{#if o}
  {#if top}
    <h1>{fresh ? "Start with something short" : "Continue where you left off"}</h1>
    <section class="continue" aria-label={top.title}>
      <Cover title={top.title} kind={top.kind} language={id} />
      <div>
        <h2 lang={id} title={top.title}>{top.title}</h2>
        <p class="muted small">
          {[fresh ? [kindOf(top.kind).name, size(top)].filter(Boolean).join(" · ") : where(top), lines ? `${lines.newWords.toLocaleString("en")} new ${lines.newWords === 1 ? "word" : "words"}` : ""].filter(Boolean).join(" · ")}
        </p>
        {#if top.words}<blockquote lang={id}>{lines?.text ?? ""}</blockquote>{/if}
        <button class="primary big" onclick={() => onOpen(top.partId)}>{fresh ? "Open" : "Continue"}</button>
      </div>
    </section>
  {:else}
    <h1>{o.works.length ? "Everything here is finished" : "Read or listen"}</h1>
    <section class="box row">
      {#if o.works.length}
        <p class="grow">Add something new in {language.name}, or open a finished one again.</p>
        <button class="primary" onclick={() => route.open("library")}>Open Library</button>
      {:else}
        <p class="grow">There is nothing in {language.name} yet. Add a text, a book, an article, or audio or video with subtitles.</p>
        <button class="primary" onclick={() => { route.open("library"); adding.open = true; }}>Add something</button>
      {/if}
    </section>
  {/if}

  {#if few}
    <section class="box row offer" aria-labelledby="offer">
      <div class="grow">
        <h2 id="offer">Do you know some {language.name} already?</h2>
        <p class="small muted">Then don’t meet every word as new. A quick check marks the ones you know. It is also in Settings, under Languages.</p>
      </div>
      <button onclick={() => (setup = true)}>Set up known words</button>
      <button class="quiet" onclick={decline}>Not now</button>
    </section>
  {/if}

  {#if plan && (steps.length || top)}
    <section class="box today" aria-labelledby="today">
      <div class="head">
        <h2 id="today">Today</h2>
        <div class="when">
          <span class="small muted" id="have">I have</span>
          <div class="seg" role="group" aria-labelledby="have">
            {#each plans.LENGTHS as n (n)}
              <button aria-pressed={plan.minutes === n} onclick={() => setLength(n)}>{n} min</button>
            {/each}
          </div>
        </div>
        <label class="quiet-switch">
          <span>Quiet<span class="muted small wide">: only silent steps, Review muted</span></span>
          <input type="checkbox" role="switch" aria-label="Quiet: only silent steps, Review muted" checked={can.quiet} onchange={(e) => setQuiet(e.currentTarget.checked)} />
        </label>
      </div>
      {#if soundNote}<p class="small muted note" role="status">{soundNote}</p>{/if}
      {#if steps.length}
        <ol>
          {#each steps as s, i (plans.stepKey(s))}
            {@const d = plans.describe(s, o, cards)}
            <li class:done={s.done}>
              <span class="n">{#if s.done}<Icon name="check" />{:else}{i + 1}{/if}</span>
              <div class="what">
                <strong lang={d.foreign ? id : undefined} title={d.title}>{d.title}</strong>
                <span class="small muted">{s.done ? plans.DONE[s.kind] : d.detail}</span>
              </div>
              {#if !s.done}
                <div class="go">
                  {#if plans.canChange(plan, s, o, can)}
                    <button class="quiet" aria-label="Change: {d.title}" onclick={() => keep(plans.change(plan!, s, o!, can))}>Change</button>
                  {/if}
                  {#if s !== next}<button class="quiet" aria-label="Do this now: {d.title}" onclick={() => doNow(s)}>Do this now</button>{/if}
                </div>
              {/if}
            </li>
          {/each}
        </ol>
      {/if}
      <div class="row foot">
        {#if next}
          <button onclick={() => start(next)}>{next === steps[0] ? "Start" : "Next step"}</button>
          <span class="small muted" role="status">About {minutes(false)} min{steps.some((s) => s.done) ? " left" : ""}{can.review && !cards && !steps.some((s) => s.kind === "review") ? ", no reviews due" : ""}</span>
        {:else}
          <p class="grow" role="status">
            {#if steps.length}Plan finished, about {minutes(true)} minutes.{:else if can.quiet}Nothing to read without sound here.{:else}Nothing planned right now.{/if}
          </p>
          {#if steps.length && plan.minutes < 30}
            <button onclick={() => setLength(plan!.minutes === 5 ? 15 : 30)}>Add a little more</button>
          {/if}
        {/if}
      </div>
    </section>
  {/if}

  {#each rows as row (row.title)}
    <section class="shelf">
      <h2>{row.title}</h2>
      <ul>
        {#each row.works as w (w.id)}
          <li>
            <Tile title={w.title} kind={w.kind} language={id} lines={[caption(w)]} share={w.readAt !== null && w.words ? share(w) : null} onOpen={() => onOpen(w.partId)} />
          </li>
        {/each}
      </ul>
    </section>
  {/each}

  {#if plan}<Week seconds={o.week} day={o.day} />{/if}
{/if}
{#if setup}<KnownWords {language} onClose={() => (setup = false)} />{/if}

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
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  .continue p {
    margin: var(--sp-2) 0 0;
  }
  .continue button {
    margin-top: var(--sp-3);
  }
  /* Two lines whether or not the text is there yet. */
  blockquote {
    margin: var(--sp-2) 0 0;
    max-width: 34em;
    height: calc(2 * 1.5em);
    font: 17px/1.5 var(--read);
    color: var(--muted);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .box p {
    margin: 0;
    min-width: 12rem;
  }
  .offer {
    margin-top: var(--sp-5);
  }
  .offer .grow {
    min-width: min(100%, 20rem);
  }
  .offer h2 {
    margin: 0;
    font-size: var(--t-m);
  }
  .today {
    margin-top: var(--sp-5);
  }
  .head,
  .when {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-3);
  }
  .head h2 {
    margin: 0 var(--sp-3) 0 0;
    font-size: var(--t-m);
  }
  .quiet-switch {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-height: var(--ctl-h);
    margin-left: auto;
    cursor: pointer;
  }
  .quiet-switch input {
    appearance: none;
    position: relative;
    flex: none;
    width: 42px;
    height: 24px;
    min-height: 0;
    margin: 0;
    padding: 0;
    border: 1px solid var(--ctl-line);
    border-radius: 12px;
    background: var(--raised);
    cursor: pointer;
  }
  .quiet-switch input::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--muted);
  }
  .quiet-switch input:checked {
    background: var(--accent);
    border-color: var(--accent);
  }
  .quiet-switch input:checked::after {
    left: 21px;
    background: var(--on-accent);
  }
  .box .note {
    margin-top: var(--sp-2);
  }
  ol,
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  ol {
    margin: var(--sp-3) 0;
  }
  ol li {
    display: grid;
    grid-template-columns: 24px minmax(0, 1fr) auto;
    gap: var(--sp-3);
    align-items: center;
    min-height: 56px;
    padding: var(--sp-2) 0;
  }
  ol li + li {
    border-top: 1px solid var(--border);
  }
  .n {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border: 1px solid var(--ctl-line);
    border-radius: 50%;
    font-size: var(--t-xs);
  }
  .n :global(svg) {
    width: 14px;
    height: 14px;
  }
  .what strong {
    display: block;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .what span {
    display: block;
  }
  .done strong {
    color: var(--muted);
  }
  .done .n {
    color: var(--ok);
    border-color: var(--ok);
  }
  .go {
    display: flex;
  }
  .shelf {
    margin-top: var(--sp-5);
  }
  .shelf h2 {
    margin: 0 0 var(--sp-3);
    font-size: var(--t-m);
  }
  .shelf ul {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
    gap: var(--sp-4);
  }
  @media (max-width: 760px) {
    .continue {
      grid-template-columns: 112px minmax(0, 1fr);
      gap: var(--sp-4);
      align-items: start;
    }
    .continue h2 {
      font-size: 21px;
    }
    .continue button {
      width: 100%;
    }
    blockquote {
      font-size: var(--t-m);
    }
    .wide {
      display: none;
    }
    .head h2 {
      margin: 0;
    }
    .when {
      order: 1;
      flex: 1 0 100%;
      flex-wrap: nowrap;
    }
    .when > span {
      flex: none;
    }
    .seg {
      flex: 1;
    }
    .seg button {
      flex: 1;
      padding: 0 var(--sp-1);
    }
    ol li {
      grid-template-columns: 24px minmax(0, 1fr);
      row-gap: 0;
    }
    .go {
      grid-column: 2;
      margin-left: calc(-1 * var(--sp-3));
    }
    .go:empty {
      display: none;
    }
    .what strong {
      white-space: normal;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      line-clamp: 2;
    }
    /* The row scrolls sideways, to the edges of the screen. */
    .shelf ul {
      display: flex;
      gap: var(--sp-3);
      margin: 0 calc(-1 * var(--sp-4));
      padding: 0 var(--sp-4) var(--sp-2);
      overflow-x: auto;
      scroll-padding: 0 var(--sp-4);
      scroll-snap-type: x proximity;
    }
    .shelf li {
      flex: 0 0 132px;
      min-width: 0;
      scroll-snap-align: start;
    }
  }
</style>
