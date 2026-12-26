// `alst.tts.*` (SPEC §18.7): the webview's `speechSynthesis` on desktop, a small Kotlin bridge (`AlstTts`) on Android, where the
// WebView has none.

export type Voice = { name: string; language: string; local: boolean };

type AndroidTts = { voices(language: string): string; speak(text: string, language: string, rate: number): boolean; speaking(): boolean; stop(): void };
const android = (): AndroidTts | null => (globalThis as unknown as { AlstTts?: AndroidTts }).AlstTts ?? null;

const matches = (voiceLang: string, wanted: string) => {
  const a = voiceLang.toLowerCase().replace("_", "-");
  const b = wanted.toLowerCase().replace("_", "-");
  return a === b || a.split("-")[0] === b.split("-")[0];
};

async function webVoices(): Promise<SpeechSynthesisVoice[]> {
  const s = globalThis.speechSynthesis;
  if (!s) return [];
  const now = s.getVoices();
  if (now.length) return now;
  // Voices load asynchronously the first time.
  return new Promise((resolve) => {
    const t = setTimeout(() => resolve(s.getVoices()), 1500);
    s.addEventListener("voiceschanged", () => (clearTimeout(t), resolve(s.getVoices())), { once: true });
  });
}

export async function voices(language: string): Promise<Voice[]> {
  const a = android();
  if (a) {
    try {
      return (JSON.parse(a.voices(language)) as Voice[]).filter((v) => matches(v.language, language));
    } catch {
      return [];
    }
  }
  return (await webVoices()).filter((v) => matches(v.lang, language)).map((v) => ({ name: v.name, language: v.lang, local: v.localService }));
}

// Voices can take a while to load: speech that was stopped or replaced meanwhile must not start.
let turn = 0;

/** Speak `text`; resolves when it has been spoken (or was stopped). Rejects when the language has no voice. */
export async function speak(text: string, language: string, rate = 1): Promise<void> {
  const mine = ++turn;
  const r = Math.min(2, Math.max(0.3, Number(rate) || 1));
  const a = android();
  if (a) {
    if (!a.speak(text, language, r)) throw new Error(`no voice for ${language}`);
    // The bridge starts speech and returns: wait until it ends (or `stop()` ends it).
    await new Promise<void>((resolve) => {
      const t = setInterval(() => {
        if (!a.speaking()) (clearInterval(t), resolve());
      }, 100);
    });
    return;
  }
  const s = globalThis.speechSynthesis;
  if (!s) throw new Error("this device has no text to speech");
  const voice = (await webVoices()).find((v) => matches(v.lang, language));
  if (mine !== turn) return;
  if (!voice) throw new Error(`no voice for ${language}`);
  s.cancel();
  await new Promise<void>((resolve, reject) => {
    const u = new SpeechSynthesisUtterance(text);
    u.voice = voice;
    u.lang = voice.lang;
    u.rate = r;
    u.onend = () => resolve();
    u.onerror = (e) => (e.error === "canceled" || e.error === "interrupted" ? resolve() : reject(new Error(`speech failed: ${e.error}`)));
    s.speak(u);
  });
}

export function stop() {
  turn++;
  android()?.stop();
  globalThis.speechSynthesis?.cancel();
}
