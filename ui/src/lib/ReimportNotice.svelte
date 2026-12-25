<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "./api";
  import Banner from "./Banner.svelte";

  /** Asks once, on this device, to import dictionaries again whose file the app never kept (SPEC §7). */
  let { onOpen }: { onOpen: () => void } = $props();

  const SEEN = "dictionaries.reimportNotice";
  let titles = $state<string[]>([]);

  onMount(async () => {
    if (localStorage.getItem(SEEN)) return;
    titles = (await api.dictionaries().catch(() => [])).filter((d) => d.needsReimport).map((d) => d.title);
  });

  function close() {
    localStorage.setItem(SEEN, "1");
    titles = [];
  }
</script>

{#if titles.length}
  <Banner>
    <strong>Please import {titles.length === 1 ? "this dictionary" : "these dictionaries"} again: {titles.join(", ")}</strong>
    <div class="muted">
      The app can now list each meaning separately and find the dictionary form of a conjugated word. For that it needs the
      original {titles.length === 1 ? "file" : "files"} once more, on one device only; paired devices follow.
    </div>
    {#snippet actions()}
      <button class="primary" onclick={() => (close(), onOpen())}>Open Dictionaries</button>
      <button onclick={close}>Not now</button>
    {/snippet}
  </Banner>
{/if}
