export type Keyboard = {
  /** How tall it is, in px: what is left of the window is `page - height`. */
  height: number;
  /** How much of the bottom of the page it covers. Less than its height where the browser moved the page up to show a field. */
  cover: number;
  /** How much of the top of the page went out of sight by that. */
  above: number;
};

/**
 * The on-screen keyboard over the page. Where the system makes the page shorter instead, nothing is covered. Zooming in with
 * two fingers also shows less of the page, but covers nothing.
 */
export function onScreenKeyboard(page: number, visible: { height: number; offsetTop: number; scale: number } | null): Keyboard {
  const height = visible && Math.abs(visible.scale - 1) <= 0.01 ? Math.round(page - visible.height) : 0;
  if (height <= 80) return { height: 0, cover: 0, above: 0 }; // a browser's own bars come and go by less
  const above = Math.min(height, Math.max(0, Math.round(visible!.offsetTop)));
  return { height, cover: height - above, above };
}

/**
 * Keeps `--kb-cover` and `--kb-above` of the page up to date, so that a dialog fits in what the keyboard leaves (app.css). For
 * the page's life; the reader's sheets measure for themselves.
 */
export function fitDialogsToKeyboard(): () => void {
  const measure = () => {
    const { cover, above } = onScreenKeyboard(innerHeight, visualViewport);
    const { style } = document.documentElement;
    style.setProperty("--kb-cover", `${cover}px`);
    style.setProperty("--kb-above", `${above}px`);
  };
  const resized = () => {
    measure();
    const field = document.activeElement;
    if (field?.matches("dialog :is(input, textarea)")) field.scrollIntoView({ block: "nearest" });
  };
  visualViewport?.addEventListener("resize", resized);
  visualViewport?.addEventListener("scroll", measure);
  return () => {
    visualViewport?.removeEventListener("resize", resized);
    visualViewport?.removeEventListener("scroll", measure);
  };
}
