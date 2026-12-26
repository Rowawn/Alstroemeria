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
  /** How many of the last steps are open dialogs, which Back closes first. */
  dialogs?: number;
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
    if (now.reading || now.overlay) replace({ ...now, reading, overlay: false });
    else push({ ...now, reading });
  },
  overlay() {
    if (!route.now.overlay) push({ ...route.now, overlay: true });
  },
  /** From a section of Settings to the list. */
  list() {
    const { now } = route;
    if (now.fromList) history.go(-1 - (now.dialogs ?? 0));
    else replace({ ...now, section: null });
  },
  /** One step back, or Home when there is none. */
  back() {
    if (route.now.depth > 0) history.go(-1 - (route.now.dialogs ?? 0));
    else replace(START);
  },
  /** Something in the history changed: if that took a dialog's step away, close the dialog. For the page, on every change. */
  moved() {
    const have = route.now.dialogs ?? 0;
    if (have < shown) for (const back of dialogs.slice(have).reverse()) back();
    shown = have;
    settle();
  },
};

function push(next: Omit<Route, "depth">) {
  const { depth, dialogs } = route.now;
  // An open dialog's step becomes the new place; were it left in between, Back would stop there for nothing.
  if (dialogs) replace({ ...next, depth: depth + 1 });
  else pushState("", { route: { ...next, depth: depth + 1 } });
}
function replace(next: Route) {
  replaceState("", { route: { ...next, dialogs: 0 } });
  shown = 0;
  settle();
}

// Dialogs have a step in the history of their own, so that the system's Back closes them and not the place behind them. The
// steps follow the open dialogs a moment later: one often opens as another closes, or closes as the place changes.
const dialogs: (() => void)[] = [];
/** Dialog steps in the history when it was last looked at. */
let shown = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

/** For a dialog that has opened: `back` is what Back does there. Call the result when it is gone. */
export function openDialog(back: () => void): () => void {
  dialogs.push(back);
  settle();
  return () => {
    const i = dialogs.lastIndexOf(back);
    if (i >= 0) dialogs.splice(i, 1);
    settle();
  };
}
function settle() {
  clearTimeout(timer);
  timer = setTimeout(() => {
    const { now } = route;
    const have = now.dialogs ?? 0;
    if (dialogs.length < have) history.go(dialogs.length - have);
    for (let n = have + 1; n <= dialogs.length; n++) pushState("", { route: { ...now, dialogs: n } });
    shown = dialogs.length;
  });
}
