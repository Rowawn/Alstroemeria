// When Review may make sound (SPEC §11.9). Sounds that start by themselves are announced: before the first one of a
// session there is a countdown, long enough to mute. Muting silences everything. No DOM and no `Audio` here, so it can
// be tested without making any.

export const COUNTDOWN_SECONDS = 3;

/**
 * Whether Review is silent. It is, unless it is known that it may make sound: the app has said that Quiet is off, and the mute kept on this
 * device could be read and is off. Pressing the speaker overrides both, during Quiet until the learner leaves the screen.
 *
 * Kept is `true` or `false` from a press, "quiet" from the app's Quiet switch, which takes back only that, and "unquiet" from a press that
 * turned the sound on during Quiet; the app then ends Quiet. `load()` and `save(value)` return promises; `onChange(silent)` is told each time.
 */
export function createMute({ load, save, onChange = () => {} }) {
  let quiet = null; // null: not told yet
  let kept = null; // null: not known, or could not be read
  let pressed = false;
  let turn = 0;

  const isSilent = () => !pressed && (quiet !== false || (kept !== false && kept !== "unquiet"));
  const changed = () => onChange(isSilent());

  return {
    get silent() {
      return isSilent();
    },
    /** The app's Quiet switch. */
    setQuiet(on) {
      if (on && quiet !== true) pressed = false;
      quiet = on;
      changed();
    },
    /** Read the kept mute; silent until that is done. */
    async read() {
      const mine = ++turn;
      kept = null;
      changed();
      const value = await load().then((v) => v ?? false, () => null);
      if (mine !== turn) return; // read again, or the speaker was pressed
      kept = value;
      changed();
    },
    /** The learner went elsewhere. */
    leave() {
      pressed = false;
      turn++;
      kept = null;
      changed();
    },
    /** The speaker was pressed. */
    press() {
      turn++;
      const on = isSilent();
      pressed = on && quiet !== false;
      kept = on ? (quiet ? "unquiet" : false) : quiet ? "quiet" : true;
      changed();
      return save(kept);
    },
  };
}

/**
 * `start(source)` begins playback and returns a function that stops it. `mayPlay()` says whether the screen is in front. `onChange({ muted, countdown })` is called
 * whenever either changes; `countdown` is the seconds left, 0 when none is running.
 */
export function createReviewAudio({ start, mayPlay = () => true, onChange = () => {} }) {
  let muted = true; // until told otherwise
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
    if (!mayPlay()) return;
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
      if (!source || muted || !mayPlay()) return;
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

/**
 * Runs inside a card's own page, before the card. A template can hold `<audio autoplay>` or a script that plays or speaks: that would sound
 * whatever the speaker button says. Nothing sounds there unless sound is `on` and the learner has just pressed something in the card.
 * The review screen sends `{type: "alst-sound", on}` when that changes. Self-contained: it is put into the page as text.
 */
export function guardCard(w, on) {
  let pressed = -Infinity;
  const allowed = () => on && Date.now() - pressed < 1000;
  const playing = new Set();
  for (const name of ["pointerdown", "pointerup", "keydown"]) w.addEventListener(name, (e) => { if (e.isTrusted) pressed = Date.now(); }, true);
  const media = w.HTMLMediaElement.prototype;
  const play = media.play;
  media.play = function () {
    if (!allowed()) return Promise.reject(new w.DOMException("sound is off", "NotAllowedError"));
    playing.add(this);
    return play.call(this);
  };
  // The element's own controls and `autoplay` don't go through `play()`.
  w.document.addEventListener("play", (e) => { allowed() ? playing.add(e.target) : e.target.pause(); }, true);
  const speech = w.speechSynthesis;
  if (speech) {
    const speak = speech.speak;
    w.SpeechSynthesis.prototype.speak = function (u) { if (allowed()) speak.call(this, u); };
  }
  w.AudioContext = w.webkitAudioContext = undefined;
  w.addEventListener("message", (e) => {
    if (e.source !== w.parent || e.data?.type !== "alst-sound") return;
    on = e.data.on === true;
    if (on) return;
    for (const m of playing) m.pause();
    playing.clear();
    speech?.cancel();
  });
}
