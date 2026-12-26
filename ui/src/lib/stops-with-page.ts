/** An action for an `<audio>` or `<video>`: when its page goes, it stops, and a start that was still loading comes to nothing. */
export function stopsWithPage(el: HTMLMediaElement) {
  let gone = false;
  const late = () => {
    if (gone) el.pause();
  };
  el.addEventListener("play", late);
  el.addEventListener("playing", late);
  return {
    destroy() {
      gone = true;
      el.pause();
    },
  };
}
