/** Whether the command palette is open: the menu and Ctrl/Cmd+K open it, CommandPalette.svelte shows it. */
class Palette {
  open = $state(false);
  toggle() {
    this.open = !this.open;
  }
}
export const palette = new Palette();
