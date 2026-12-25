// When Review may make sound (SPEC §11.9). Sounds that start by themselves are announced: before the first one of a
// session there is a countdown, long enough to mute. Muting silences everything. No DOM and no `Audio` here, so it can
// be tested without making any.

export const COUNTDOWN_SECONDS = 3;

/**
 * `start(source)` begins playback and returns a function that stops it. `onChange({ muted, countdown })` is called
 * whenever either changes; `countdown` is the seconds left, 0 when none is running.
 */
export function createReviewAudio({ start, onChange = () => {} }) {
  let muted = false;
  let heard = false; // a sound has played this session
  let countdown = 0;
  let timer = null;
  let stopPlaying = null;

  const changed = () => onChange({ muted, countdown });

  function cancelCountdown() {
    if (timer === null) return;
    clearInterval(timer);
    timer = null;
    countdown = 0;
    changed();
  }

  function stop() {
    cancelCountdown();
    stopPlaying?.();
    stopPlaying = null;
  }

  function begin(source) {
    stop();
    heard = true;
    stopPlaying = start(source);
  }

  return {
    get muted() {
      return muted;
    },
    setMuted(value) {
      muted = value;
      if (muted) stop();
      changed();
    },
    /** A new review session: its first sound is announced again. */
    newSession() {
      stop();
      heard = false;
    },
    /** A card side came up. A countdown for the side before it is dropped; `source` may be null (nothing to play). */
    autoplay(source) {
      cancelCountdown();
      if (!source || muted) return;
      if (heard) return begin(source);
      stop();
      countdown = COUNTDOWN_SECONDS;
      timer = setInterval(() => {
        countdown--;
        if (countdown > 0) changed();
        else begin(source);
      }, 1000);
      changed();
    },
    /** The user pressed play. Returns false when muted. */
    play(source) {
      if (muted) return false;
      begin(source);
      return true;
    },
    stop,
  };
}
