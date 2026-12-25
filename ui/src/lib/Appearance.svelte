<script lang="ts">
  import { options, type Options } from "./options.svelte";

  const menus: { id: Options["menu"]; title: string; text: string }[] = [
    { id: "top", title: "Top bar", text: "Across the top of the window" },
    { id: "side", title: "Sidebar", text: "A slim column on the left" },
  ];
</script>

<h1>Appearance</h1>
<fieldset>
  <legend>Menu position</legend>
  <div class="choices">
    {#each menus as m (m.id)}
      <label class="box" class:chosen={options.menu === m.id}>
        <span class="window {m.id}" aria-hidden="true"><i></i></span>
        <span class="row"><input type="radio" name="menu" value={m.id} checked={options.menu === m.id} onchange={() => options.set("menu", m.id)} /> <strong>{m.title}</strong></span>
        <span class="muted small">{m.text}</span>
      </label>
    {/each}
  </div>
</fieldset>
<p class="muted">
  For this device only. In a narrow window, and on a phone, the menu is always along the bottom. Light or dark follows your system.
</p>

<style>
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
  }
  legend {
    padding: 0;
    margin-bottom: var(--sp-2);
    font-weight: 650;
  }
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(11rem, 1fr));
    gap: var(--sp-3);
    max-width: 30rem;
  }
  label {
    display: grid;
    gap: var(--sp-2);
    cursor: pointer;
  }
  .chosen {
    border-color: var(--accent);
    background: var(--soft);
  }
  .window {
    display: flex;
    height: 64px;
    border: 1px solid var(--ctl-line);
    border-radius: 6px;
    background: var(--bg);
    overflow: hidden;
  }
  .window i {
    background: var(--accent);
    width: 100%;
    height: 10px;
  }
  .side i {
    width: 14px;
    height: 100%;
  }
</style>
