<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { api, type Language } from "$lib/api";
  import CommandPalette from "$lib/CommandPalette.svelte";
  import { due } from "$lib/due.svelte";
  import { extHost } from "$lib/ext";
  import { fitDialogsToKeyboard } from "$lib/on-screen-keyboard";
  import { placeScreens, screenKey, type ScreenPlaces } from "$lib/ext/places";
  import { stop as stopSpeech } from "$lib/ext/tts";
  import { closeScreen, screens } from "$lib/ext/screens.svelte";
  import type { CoreEvent, ExtInfo } from "$lib/ext/types";
  import FilePrompt from "$lib/FilePrompt.svelte";
  import Home from "$lib/Home.svelte";
  import Library from "$lib/Library.svelte";
  import Nav from "$lib/Nav.svelte";
  import { activeLanguage, options } from "$lib/options.svelte";
  import { packInbox } from "$lib/pack-inbox.svelte";
  import Reader from "$lib/Reader.svelte";
  import RecordOverlay from "$lib/RecordOverlay.svelte";
  import ReimportNotice from "$lib/ReimportNotice.svelte";
  import { PLACES, route } from "$lib/route.svelte";
  import ScreenHost from "$lib/ScreenHost.svelte";
  import Settings from "$lib/Settings.svelte";
  import { sync } from "$lib/sync.svelte";
  import Toasts from "$lib/Toasts.svelte";
  import UpdateBanner from "$lib/UpdateBanner.svelte";

  let languages = $state<Language[] | null>(null);
  let error = $state("");

  // The active language: what the learner picked, or what they last read, or added last.
  let lastRead = $state<string | null>(null);
  let newest = $state<string | null>(null);
  const active = $derived(activeLanguage(options.language, (languages ?? []).map((l) => l.id), lastRead, newest));
  const language = $derived(languages?.find((l) => l.id === active) ?? null);

  // Screens contributed by enabled extensions (SPEC §11.1). An install or enable changes them: refreshed on every move too.
  let extensions = $state.raw<ExtInfo[]>([]);
  let places = $state.raw<ScreenPlaces | null>(null);
  async function loadScreens() {
    try {
      const list = await api.extensions();
      extensions = list.extensions;
      places = placeScreens(list);
    } catch (e) {
      console.warn("extension list failed", e);
    }
  }

  const now = $derived(route.now);
  $effect(() => {
    void now;
    untrack(route.moved);
    // Speech belongs to the place it was started in, also when an extension's worker started it.
    stopSpeech();
  });
  const place = $derived(now.place);
  $effect(() => {
    void [now, sync.tick];
    void loadScreens();
  });
  $effect(() => {
    void [now, sync.tick];
    due.refresh(active);
  });

  // Review and Practice stay loaded once they were opened, so a card or an exercise is still there on return.
  let opened = $state({ review: false, practice: false });
  $effect(() => {
    if (place === "review" || place === "practice") opened[place] = true;
  });

  // Screens start at their top; the reader finds its own place.
  const spot = $derived(now.reading ? null : `${now.place} ${now.section}`);
  $effect(() => {
    if (spot) scrollTo(0, 0);
  });

  $effect(() => {
    document.documentElement.dataset.menu = options.menu;
  });
  $effect(() => {
    document.documentElement.toggleAttribute("data-reading", !!now.reading);
  });

  // An extension's screen goes when Back or a part it opened takes its step away.
  $effect(() => {
    if (!now.overlay) untrack(() => (screens.overlay = null));
  });
  const overlay = $derived.by(() => {
    const o = screens.overlay;
    const ext = o && extensions.find((e) => e.id === o.extId);
    return o && ext ? { ...o, ext, title: ext.contributes.screens.find((s) => s.id === o.screenId)?.title ?? ext.name } : null;
  });

  async function findLanguage() {
    if (options.language) return;
    const [works, positions] = await Promise.all([api.works(), api.positions()]);
    lastRead = works.find((w) => w.id === positions[0]?.workId)?.language ?? null;
    newest = works.reduce<(typeof works)[number] | null>((a, b) => (a && a.createdAt >= b.createdAt ? a : b), null)?.language ?? null;
  }

  onMount(fitDialogsToKeyboard);
  onMount(() => {
    // Core and extension events reach running extensions that may see them (SPEC §6.9.4).
    sync.start();
    const unlisten = listen<CoreEvent>("alst:event", (e) => extHost.deliverEvent(e.payload));
    const stopDue = due.watch();
    // A double-clicked `.alpack` (file association): show the Library, which opens the review screen.
    const openPack = (path: string) => {
      route.open("library");
      packInbox.path = path;
    };
    // Progress of native calls and downloads goes back to the worker that started them (SPEC §18.1).
    const unlistenProgress = listen<{ extId: string; job: number; fraction: number; message: string }>("ext:progress", (e) =>
      extHost.deliverProgress(e.payload.extId, e.payload.job, e.payload.fraction, e.payload.message),
    );
    const unlistenPack = listen<string>("alst:open-pack", (e) => openPack(e.payload));
    api.takePendingPack().then((p) => p && openPack(p)).catch(() => {});
    Promise.all([api.languages(), findLanguage().catch(() => {})])
      .then(async ([l]) => {
        languages = l;
        // Developer-only: on-device verification of the extension host (see selftest.ts).
        const selftest = await invoke<string | null>("selftest_enabled").catch(() => null);
        const openPart = (id: string) => route.read(id);
        const closePart = () => route.back();
        if (selftest?.startsWith("cjk")) {
          (await import("$lib/selftest-cjk")).run(l, selftest, { openPart, closePart });
        } else if (selftest?.startsWith("media")) {
          (await import("$lib/selftest-media")).run(l, selftest, { openPart, closePart });
        } else if (selftest !== null) {
          (await import("$lib/ext/selftest")).run(l, selftest, { openPart, showExtensions: () => route.open("settings", "extensions") });
        }
      })
      .catch((e) => (error = String(e)));
    return () => {
      stopDue();
      for (const u of [unlisten, unlistenPack, unlistenProgress]) void u.then((fn) => fn());
    };
  });
</script>

{#if languages && language}
  <Nav {languages} language={active} />
{/if}
<main class:reading={!!now.reading} class:wide={place === "library" && !now.reading && options.libraryView === "covers"} class:full={!now.reading && (place === "review" || place === "practice")}>
  <UpdateBanner />
  {#if error}
    <p class="error" role="alert">{error}</p>
  {:else if languages && language}
    {#if now.reading}
      {#key `${now.reading.partId} ${now.reading.asked}`}
        <Reader
          partId={now.reading.partId}
          start={now.reading.start}
          {languages}
          from={PLACES.find((p) => p.id === place)!.title}
          onOpen={(id) => route.read(id)}
          onBack={() => route.back()}
        />
      {/key}
    {:else}
      <ReimportNotice onOpen={() => route.open("settings", "dictionaries")} />
      {#if place === "home"}
        {#key active}
          <Home {language} {places} onOpen={(id) => route.read(id)} />
        {/key}
      {:else if place === "library"}
        <Library {languages} language={active} onOpen={(id) => route.read(id)} />
      {:else if place === "settings"}
        <Settings
          {languages}
          {language}
          transcription={places?.transcription ?? []}
          others={places?.others ?? []}
          onLanguagesChanged={async () => void (languages = await api.languages())}
          onExtensionsChanged={loadScreens}
        />
      {/if}
    {/if}
    {#each ["review", "practice"] as const as p (p)}
      {@const here = place === p && !now.reading}
      {@const screen = places?.[p]}
      {#if opened[p] && screen}
        {#key screenKey(screen)}
          <div class="place" hidden={!here}>
            <ScreenHost ext={screen.ext} screenId={screen.id} language={active} visible={here && !now.overlay} payload={screens.asked[p]?.payload} nonce={screens.asked[p]?.nonce} />
          </div>
        {/key}
      {:else if here && places}
        <h1>{PLACES.find((x) => x.id === p)!.title}</h1>
        <div class="box row">
          <p class="grow">This part of the app is an extension, and it is turned off or not installed.</p>
          <button class="primary" onclick={() => route.open("settings", "extensions")}>Open Extensions</button>
        </div>
      {/if}
    {/each}
  {/if}
</main>

<RecordOverlay />

{#if overlay}
  <div class="overlay" role="dialog" aria-modal="true" aria-label={overlay.title}>
    <div class="row overlay-bar">
      <strong class="grow">{overlay.title}</strong>
      <button onclick={closeScreen}>Close</button>
    </div>
    {#key overlay.nonce}
      <ScreenHost ext={overlay.ext} screenId={overlay.screenId} language={active} payload={overlay.payload} nonce={overlay.nonce} />
    {/key}
  </div>
{/if}
<FilePrompt />
<Toasts />
{#if language}<CommandPalette language={active} />{/if}

<style>
  /* A column as tall as the window, so that an extension's screen can take the height that is left. */
  main {
    display: flex;
    flex-direction: column;
    --width: 860px;
    width: min(100%, calc(var(--width) + 2 * var(--sp-5)));
    min-height: calc(100dvh - var(--frame-top) - var(--frame-bottom));
    margin: 0 auto;
    padding: var(--sp-5) var(--sp-5) var(--sp-6);
  }
  main.reading {
    --width: 920px;
  }
  main.wide {
    --width: 1080px;
  }
  main.full {
    padding-top: var(--sp-2);
    padding-bottom: var(--sp-2);
  }
  .place {
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .place[hidden] {
    display: none;
  }
  .box p {
    margin: 0;
  }
  :global(:root[data-menu="side"]) main {
    /* Centred in what the rail leaves. */
    margin-left: max(var(--menu-side), calc((100% + var(--menu-side) - var(--width) - 2 * var(--sp-5)) / 2));
    width: min(100% - var(--menu-side), calc(var(--width) + 2 * var(--sp-5)));
    padding-top: max(var(--sp-5), env(safe-area-inset-top, 0px));
  }
  @media (max-width: 760px), (max-height: 500px) and (pointer: coarse) {
    :global(:root[data-menu]) main {
      width: 100%;
      margin: 0;
      padding: var(--sp-2) var(--sp-4) var(--sp-5);
      margin-bottom: var(--frame-bottom);
      min-height: calc(100dvh - 52px - env(safe-area-inset-top, 0px) - var(--frame-bottom));
    }
    :global(:root[data-menu]) main.full {
      padding: 0 var(--sp-2);
    }
    :global(:root[data-menu]) main.reading {
      padding-top: max(var(--sp-2), env(safe-area-inset-top, 0px));
      min-height: 100dvh;
    }
  }
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 30;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    padding: max(var(--sp-2), env(safe-area-inset-top, 0px)) max(var(--sp-4), calc((100% - 860px) / 2)) max(var(--sp-2), env(safe-area-inset-bottom, 0px));
    overflow: auto;
  }
  .overlay-bar {
    margin-bottom: var(--sp-2);
  }
</style>
