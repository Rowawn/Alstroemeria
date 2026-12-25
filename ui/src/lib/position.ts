// Saving where the learner is (SPEC §4.6): how often, and what counts as having moved.
import type { Place } from "./api";

export type Saver = {
  /** The learner is here now. Saved once they pause, or every `most` ms while they keep moving. */
  note(place: Place): void;
  /** Save what is waiting now: the reader is closing or going to the background. */
  flush(): void;
  /** Forget what is waiting and save nothing more. */
  stop(): void;
};

export function createSaver(save: (place: Place) => Promise<unknown>, { pause = 1000, most = 15000 } = {}): Saver {
  let waiting: Place | null = null;
  let last = "";
  let since = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;

  function flush() {
    clearTimeout(timer);
    timer = undefined;
    const place = waiting;
    waiting = null;
    if (!place) return;
    const now = JSON.stringify(place);
    if (now === last) return;
    last = now;
    // The next move tries again; a place is not worth interrupting reading for.
    save(place).catch(() => (last = ""));
  }

  return {
    note(place) {
      if (stopped) return;
      if (!waiting) since = Date.now();
      waiting = place;
      clearTimeout(timer);
      timer = setTimeout(flush, Math.max(0, Math.min(pause, since + most - Date.now())));
    },
    flush,
    stop() {
      stopped = true;
      waiting = null;
      clearTimeout(timer);
    },
  };
}

/** The first of `count` boxes, laid out from top to bottom, that reaches below `top`; -1 if none does. */
export function firstBelow(count: number, bottomOf: (i: number) => number, top: number): number {
  let lo = 0;
  let hi = count;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (bottomOf(mid) > top) hi = mid;
    else lo = mid + 1;
  }
  return lo < count ? lo : -1;
}
