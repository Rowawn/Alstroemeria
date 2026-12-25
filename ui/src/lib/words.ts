/** Whether two spellings are the same term: case doesn't count, nor how accents are encoded (GLOSSARY: Term). */
export const sameTerm = (a: string, b: string) => fold(a) === fold(b);
const fold = (s: string) => s.normalize("NFC").trim().replace(/\s+/g, " ").toLowerCase();

/** `parents` with `text` added, unless it is empty or already there. */
export function withParent(parents: string[], text: string): string[] {
  const p = text.trim();
  return !p || parents.some((x) => sameTerm(x, p)) ? parents : [...parents, p];
}

/** `translation` with a sense added after "; ", unless it is already one of its parts. */
export function withSense(translation: string, sense: string): string {
  const s = sense.split("\n")[0].trim();
  const t = translation.trim();
  if (!t) return s;
  return !s || `; ${t}; `.includes(`; ${s}; `) ? translation : `${t}; ${s}`;
}

/** Entries by the dictionary they come from, both in the order they came. */
export function byDictionary<E extends { dictTitle: string }>(entries: E[]): { title: string; entries: E[] }[] {
  const all = new Map<string, E[]>();
  for (const e of entries) all.set(e.dictTitle, [...(all.get(e.dictTitle) ?? []), e]);
  return [...all].map(([title, entries]) => ({ title, entries }));
}
