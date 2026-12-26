<script module lang="ts">
  export type MenuItem = { label: string; run: () => void; danger?: boolean; detail?: string; checked?: boolean };
</script>

<script lang="ts">
  import { openDialog } from "./route.svelte";

  /** A small menu at the button that opened it. Arrows move in it; Esc, a click beside it or scrolling closes it. */
  let { anchor, label, items, onClose }: { anchor: HTMLElement; label: string; items: MenuItem[]; onClose: () => void } = $props();

  let el: HTMLDialogElement;
  function show(d: HTMLDialogElement) {
    el = d;
    d.showModal();
    const at = anchor.getBoundingClientRect();
    const { width, height } = d.getBoundingClientRect();
    const [w, h] = [document.documentElement.clientWidth, innerHeight];
    d.style.left = `${Math.max(8, Math.min(at.right - width, w - width - 8))}px`;
    d.style.top = `${at.bottom + 4 + height > h - 8 ? Math.max(8, at.top - 4 - height) : at.bottom + 4}px`;
    const shut = () => d.close();
    addEventListener("scroll", shut);
    addEventListener("resize", shut);
    const gone = openDialog(shut);
    return () => {
      gone();
      removeEventListener("scroll", shut);
      removeEventListener("resize", shut);
    };
  }
  function key(e: KeyboardEvent) {
    const all = [...el.querySelectorAll("button")];
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: (at + 1) % all.length, ArrowUp: (at - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }[e.key];
    if (e.key === "Tab") el.close();
    else if (to !== undefined) all[to].focus();
    else return;
    e.preventDefault();
  }
  function choose(i: MenuItem) {
    el.close(); // The button has the focus again, so a dialog that opens now gives it back there.
    i.run();
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog {@attach show} aria-label={label} onclose={onClose} onclick={(e) => e.target === el && el.close()} onkeydown={key}>
  <div role="menu" aria-label={label}>
    {#each items as i (i.label)}
      <button class="quiet" role={i.checked === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={i.checked} class:danger-text={i.danger} onclick={() => choose(i)}>
        <span>{i.checked ? "✓ " : ""}{i.label}</span>
        {#if i.detail}<span class="small muted">{i.detail}</span>{/if}
      </button>
    {/each}
  </div>
</dialog>

<style>
  dialog {
    position: fixed;
    margin: 0;
    width: max-content;
    min-width: 11rem;
    max-width: calc(100vw - 16px);
  }
  dialog::backdrop {
    background: transparent;
  }
  div {
    display: grid;
    padding: var(--sp-1);
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-4);
    text-align: left;
    min-height: 44px;
  }
  button:focus-visible {
    outline-offset: -2px;
  }
  .danger-text {
    color: var(--danger);
  }
</style>
