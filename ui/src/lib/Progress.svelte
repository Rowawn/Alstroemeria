<script lang="ts">
  /** How much of a work is read. The text beside it says the same, so it is not read out. */
  let { share }: { share: number } = $props();
</script>

<span aria-hidden="true"><i style:width="{share}%"></i></span>

<style>
  span {
    display: block;
    height: 3px;
    border-radius: 2px;
    background: var(--border);
  }
  i {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--muted);
  }
</style>
