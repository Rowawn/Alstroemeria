<script module lang="ts">
  // Line drawings on a 24 x 24 grid, in the colour of the text beside them.
  const paths = {
    home: '<path d="M4 11l8-7 8 7v9h-5v-6H9v6H4z"/>',
    library: '<path d="M5 4v16M10 4v16M14.5 4.5l4.5 15"/>',
    review: '<rect x="4" y="7" width="13" height="13" rx="2"/><path d="M8 4h10a2 2 0 012 2v10"/>',
    practice: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0014 0M12 18v3"/>',
    settings: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
    back: '<path d="M15 5l-7 7 7 7"/>',
    flower: '<path d="M12 12C8 8 9 3 12 3s4 5 0 9zM12 12c5-3 9 0 8 3s-6 2-8-3zM12 12c-5-3-9 0-8 3s6 2 8-3zM12 12v9"/>',
    globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c5 5 5 13 0 18M12 3c-5 5-5 13 0 18"/>',
    puzzle: '<path d="M4 8h5a2.5 2.5 0 115 0h5v5a2.5 2.5 0 100 5v3H4z"/>',
    sync: '<path d="M20 11a8 8 0 00-14-4L4 9M4 13a8 8 0 0014 4l2-2M4 4v5h5M20 20v-5h-5"/>',
    out: '<path d="M12 15V4M8 8l4-4 4 4M5 14v6h14v-6"/>',
    info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>',
    check: '<path d="M5 12l5 5 9-10"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    close: '<path d="M6 6l12 12M18 6L6 18"/>',
    article: '<path d="M6 3h12v18H6zM9 8h6M9 12h6M9 16h4"/>',
    book: '<path d="M5 4h12a2 2 0 012 2v14H7a2 2 0 01-2-2zM5 18a2 2 0 012-2h12"/>',
    text: '<path d="M4 6h16M4 11h16M4 16h9"/>',
    more: '<path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="2.6"/>',
    list: '<path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01"/>',
    grid: '<rect x="4" y="4" width="6.5" height="7"/><rect x="13.5" y="4" width="6.5" height="7"/><rect x="4" y="14" width="6.5" height="6"/><rect x="13.5" y="14" width="6.5" height="6"/>',
    box: '<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9"/>',
    play: '<path d="M7 4.5l12 7.5-12 7.5z"/>',
    pause: '<path d="M8 5v14M16 5v14" stroke-width="3"/>',
    previous: '<path d="M18 5.5v13L8.5 12zM6 5v14"/>',
    next: '<path d="M6 5.5v13l9.5-6.5zM18 5v14"/>',
    repeat: '<path d="M5 11V9a3 3 0 013-3h11M16 3l3 3-3 3M19 13v2a3 3 0 01-3 3H5M8 21l-3-3 3-3"/>',
    podcast: '<path d="M4 13a8 8 0 0116 0"/><rect x="3" y="13" width="4" height="7" rx="1.5"/><rect x="17" y="13" width="4" height="7" rx="1.5"/>',
    video: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M10 9l5 3-5 3z"/>',
  };
  export type IconName = keyof typeof paths;
</script>

<script lang="ts">
  let { name }: { name: IconName } = $props();
</script>

<svg viewBox="0 0 24 24" aria-hidden="true">{@html paths[name]}</svg>

<style>
  svg {
    width: 20px;
    height: 20px;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
