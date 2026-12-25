// How many cards Review would ask right now in the active language: the number on the menu and on Home.
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";

class Due {
  count = $state<number | null>(null);
  #language = "";
  #timer: ReturnType<typeof setTimeout> | undefined;

  /** Count again soon. Several reasons at once count once. */
  refresh(language = this.#language) {
    if (language !== this.#language) this.count = null;
    this.#language = language;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(async () => {
      const n = language ? await api.reviewDue(language).catch(() => null) : null;
      if (language === this.#language) this.count = n;
    }, 300);
  }

  /** Reviews, new cards, and time passing change the number. Returns a function that stops watching. */
  watch(): () => void {
    const again = () => this.refresh();
    // A word marked known takes its cards out of review.
    const event = (e: { payload: { type: string } }) => /^(review|term\.status)/.test(e.payload.type) && again();
    const seen = () => document.hidden || again();
    const stops = [listen<{ type: string }>("alst:event", event), listen("alst:terms-changed", again)];
    const timer = setInterval(seen, 60_000);
    document.addEventListener("visibilitychange", seen);
    return () => {
      for (const s of stops) void s.then((stop) => stop());
      clearInterval(timer);
      document.removeEventListener("visibilitychange", seen);
    };
  }
}

export const due = new Due();
