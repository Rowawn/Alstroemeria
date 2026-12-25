/**
 * How much of the bottom of the page the on-screen keyboard covers, in px. Where the system makes the page shorter instead,
 * nothing is covered. Zooming in with two fingers also shows less of the page, but covers nothing.
 */
export function keyboardCover(page: number, visible: { height: number; offsetTop: number; scale: number } | null): number {
  if (!visible || Math.abs(visible.scale - 1) > 0.01) return 0;
  const cover = page - visible.height - visible.offsetTop;
  return cover > 80 ? Math.round(cover) : 0; // a browser's own bars come and go by less
}
