// The learner's choices for this device (SPEC §3.1). Not synced: a phone and a computer differ.

const SPEC = {
  /** Where the menu sits in a wide window; a phone always has the tab bar. */
  menu: { key: "option.menu", values: ["top", "side"], initial: "top" },
  /** How the Library shows its items. */
  libraryView: { key: "option.libraryView", values: ["list", "covers"], initial: "list" },
  librarySort: { key: "option.librarySort", values: ["opened", "added", "title", "short"], initial: "opened" },
  /** No sound or microphone: Home plans without them and Review is muted (`quiet.ts`). It lasts until switched off. */
  quiet: { key: "option.quiet", values: ["off", "on"], initial: "off" },
} as const;

export type Options = { -readonly [K in keyof typeof SPEC]: (typeof SPEC)[K]["values"][number] };

const LANGUAGE = "option.language";

function read<K extends keyof Options>(name: K): Options[K] {
  const { key, values, initial } = SPEC[name];
  const saved = localStorage.getItem(key);
  return ((values as readonly string[]).includes(saved ?? "") ? saved : initial) as Options[K];
}

class OptionStore {
  menu = $state(read("menu"));
  libraryView = $state(read("libraryView"));
  librarySort = $state(read("librarySort"));
  quiet = $state(read("quiet"));
  /** The language the learner picked, or null if they never did. The one in use is `activeLanguage`. */
  language = $state<string | null>(localStorage.getItem(LANGUAGE));

  set<K extends keyof Options>(name: K, value: Options[K]) {
    (this as Options)[name] = value;
    localStorage.setItem(SPEC[name].key, value);
  }
  setLanguage(id: string) {
    this.language = id;
    localStorage.setItem(LANGUAGE, id);
  }
}

export const options = new OptionStore();

/** The language that applies everywhere: the one picked, else the one last read, else the one of the newest item. */
export function activeLanguage(picked: string | null, installed: string[], lastRead: string | null, newest: string | null): string {
  return [picked, lastRead, newest].find((l) => l !== null && installed.includes(l)) ?? installed[0] ?? "";
}
