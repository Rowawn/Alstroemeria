// The only way Practice makes sound (SPEC §18.7). Every sound is a request; a new one, or `stop()`, ends the one before. A request sounds
// only while it is the current one and `mayPlay()` says that the screen is in front, checked again whenever something loaded or finished:
// a file whose data arrives after the learner left stays silent. No DOM here, so that it can be tested without making any sound.

/**
 * `media` is the `<audio>` element, `speak({text, language, rate})` a promise that settles when it was spoken, `hush()` ends speech.
 * `run(steps)` resolves with true when all steps finished, false when it was ended or not allowed. A step is a stretch of a file
 * `{url, from?, to?, rate?}` (ms), a word `{text, language, rate?}`, or a pause `{wait}` (ms).
 */
export function createPlayer({ media, speak, hush, mayPlay }) {
  let current = null; // the request that may sound: `{end}` settles the step it is at
  let speaking = false;

  const live = (request) => request === current && mayPlay();

  function stop() {
    const request = current;
    current = null;
    request?.end?.(false); // first: pausing makes the element report the time once more
    media.pause();
    // Without a file there is nothing left that could start.
    if (media.getAttribute("src") !== null) {
      media.removeAttribute("src");
      media.load();
    }
    if (speaking) hush();
    speaking = false;
  }

  // Whatever makes the element start: no request, no sound.
  for (const name of ["play", "playing"]) media.addEventListener(name, () => { if (!current || !mayPlay()) stop(); });

  /** One step; `set(end)` hands out what settles it. */
  const step = (request, start) => new Promise((resolve, reject) => {
    const undo = [];
    const settle = (fn, value) => {
      request.end = null;
      for (const f of undo.splice(0)) f();
      fn(value);
    };
    request.end = (finished) => settle(resolve, finished);
    const on = (name, fn) => {
      media.addEventListener(name, fn);
      undo.push(() => media.removeEventListener(name, fn));
    };
    start({ on, undo: (f) => undo.push(f), end: (finished) => request.end?.(finished), fail: (e) => request.end && settle(reject, e) });
  });

  const playFile = (request, { url, from = 0, to = null, rate = 1 }) => step(request, ({ on, end }) => {
    let started = false; // events of the file before this one can still arrive
    on("loadedmetadata", () => {
      if (started) return;
      if (!live(request)) return stop();
      started = true;
      media.currentTime = from / 1000;
      media.playbackRate = rate;
      media.play().catch(() => end(false));
    });
    on("timeupdate", () => {
      if (!started) return;
      if (!live(request)) return stop();
      if (to !== null && media.currentTime * 1000 >= to) {
        end(true);
        media.pause();
      }
    });
    on("ended", () => started && end(true));
    on("error", () => end(false));
    media.pause();
    media.src = url;
    media.load();
  });

  const say = (request, { text, language, rate = 1 }) => step(request, ({ end, fail }) => {
    speaking = true;
    const over = (then) => { if (request === current) speaking = false; then(); };
    speak({ text, language, rate }).then(() => over(() => end(true)), (e) => over(() => fail(e)));
  });

  const pause = (request, { wait }) => step(request, ({ end, undo }) => {
    const timer = setTimeout(() => end(true), wait);
    undo(() => clearTimeout(timer));
  });

  async function run(steps) {
    stop();
    if (!mayPlay()) return false;
    const request = (current = { end: null });
    try {
      for (const s of steps) {
        const finished = await ("url" in s ? playFile : "text" in s ? say : pause)(request, s);
        // Leaving pauses the element, which looks like the end of a stretch: only a request that is still wanted goes on.
        if (!finished || !live(request)) return false;
      }
      return true;
    } finally {
      if (request === current) current = null;
    }
  }

  return { run, stop };
}
