<script lang="ts">
  import { api, type Work, type WorkDeletion } from "./api";
  import { whatGoes } from "./deletion";
  import { toast } from "./notify.svelte";
  import { openDialog } from "./route.svelte";

  let { work, action, onDone, onClose }: {
    work: Pick<Work, "id" | "title">;
    action: "rename" | "delete";
    /** The library has changed. */
    onDone: () => void;
    onClose: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let title = $state(work.title);
  let info = $state<WorkDeletion | null>(null);
  let busy = $state(false);
  let error = $state("");
  let el: HTMLDialogElement;

  const show = (d: HTMLDialogElement) => {
    el = d;
    d.showModal();
    d.querySelector("input")?.select();
    if (action === "delete") api.workDeletion(work.id).then((i) => (info = i)).catch((e) => (error = String(e)));
    return openDialog(() => d.close());
  };

  async function run(change: () => Promise<void>, said: string) {
    busy = true;
    error = "";
    try {
      await change();
      toast(said);
      onDone();
      el.close();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function rename(e: Event) {
    e.preventDefault();
    if (title.trim()) void run(() => api.renameWork(work.id, title), "Renamed");
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog {@attach show} aria-labelledby="work-dialog" onclose={onClose} onclick={(e) => e.target === e.currentTarget && el.close()}>
  <div class="body">
    {#if action === "rename"}
      <form onsubmit={rename}>
        <h3 id="work-dialog">Rename</h3>
        <input aria-label="Title" bind:value={title} required />
        {#if error}<p class="error">{error}</p>{/if}
        <div class="row end">
          <button type="button" onclick={() => el.close()}>Cancel</button>
          <button class="primary" type="submit" disabled={busy || !title.trim()}>Rename</button>
        </div>
      </form>
    {:else}
      <h3 id="work-dialog">Delete “{work.title}”?</h3>
      {#if info}
        {@const { goes, stays } = whatGoes(info)}
        <p><strong>Goes, on all your devices:</strong> {goes}. This can't be undone.</p>
        <p><strong>Stays:</strong> {stays}.</p>
      {/if}
      {#if error}<p class="error">{error}</p>{/if}
      <div class="row end">
        <button onclick={() => el.close()}>Cancel</button>
        <button class="danger" disabled={busy || !info} onclick={() => run(() => api.deleteWork(work.id), `Deleted “${work.title}”`)}>Delete</button>
      </div>
    {/if}
  </div>
</dialog>

<style>
  .body {
    padding: 1rem;
    overflow-wrap: anywhere;
  }
  h3 {
    margin: 0 0 0.6rem;
  }
  input {
    width: 100%;
    box-sizing: border-box;
  }
  .end {
    margin-top: 0.8rem;
  }
</style>
