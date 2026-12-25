// Where the learner is (SPEC §3.1). It lives in the browser history, so the system's Back (Android) goes one step back
// instead of closing the app.
import { pushState, replaceState } from "$app/navigation";
import { page } from "$app/state";

export type Place = "home" | "library" | "review" | "practice" | "settings";
export const PLACES: { id: Place; title: string }[] = [
  { id: "home", title: "Home" },
  { id: "library", title: "Library" },
  { id: "review", title: "Review" },
  { id: "practice", title: "Practice" },
  { id: "settings", title: "Settings" },
];

/** A part open in the reader. `start`: opened at a sentence to look something up, rather than to read on. */
type Reading = { partId: string; start?: number; asked: number };
export type Route = {
  place: Place;
  /** The open section of Settings; null is the list of them. */
  section: string | null;
  reading: Reading | null;
  /** An extension's screen lies over the place. Which one is in `screens.overlay`. */
  overlay: boolean;
  /** This section was opened from the list of them, one step back. */
  fromList: boolean;
  /** How many steps back stay in the app. */
  depth: number;
};

const START: Route = { place: "home", section: null, reading: null, overlay: false, fromList: false, depth: 0 };
let asked = 0;

export const route = {
  get now(): Route {
    return page.state.route ?? START;
  },
  /** Go to a place, closing whatever is open there. Going where you already are does nothing. */
  open(place: Place, section: string | null = null) {
    const { now } = route;
    if (now.place === place && now.section === section && !now.reading && !now.overlay) return;
    push({ place, section, reading: null, overlay: false, fromList: place === "settings" && now.place === place && !now.section && !now.reading });
  },
  /** Open a part in the reader. From one part to another is not a step: Back leaves the reader. */
  read(partId: string, start?: number) {
    const { now } = route;
    const reading = { partId, start, asked: ++asked };
    if (now.reading || now.overlay) replaceState("", { route: { ...now, reading, overlay: false } });
    else push({ ...now, reading });
  },
  overlay() {
    if (!route.now.overlay) push({ ...route.now, overlay: true });
  },
  /** From a section of Settings to the list. */
  list() {
    const { now } = route;
    if (now.fromList) history.back();
    else replaceState("", { route: { ...now, section: null } });
  },
  /** One step back, or Home when there is none. */
  back() {
    if (route.now.depth > 0) history.back();
    else replaceState("", { route: START });
  },
};

function push(next: Omit<Route, "depth">) {
  pushState("", { route: { ...next, depth: route.now.depth + 1 } });
}
