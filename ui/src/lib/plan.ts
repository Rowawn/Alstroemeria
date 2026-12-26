// Today's plan on Home (SPEC §3.2): what it is made of, when a step is done, and what its lines say. No DOM, store or clock
// in here: everything comes from the overview the core gives.
import type { HomeOverview, HomeWork } from "./api";

export const LENGTHS = [5, 15, 30] as const;
export type Length = (typeof LENGTHS)[number];

export type StepKind = "review" | "read" | "listen" | "shadow" | "meanings";
export type Step = {
  kind: StepKind;
  /** The work to read, listen to or shadow; empty for the others. */
  work: string;
  /** What the step was planned as, before Change or a missing kind made it something else. */
  slot: StepKind;
  minutes: number;
  /** How much to do: cards, words to read, seconds to listen, lines, meanings. */
  goal: number;
  /** The same counter when the step was planned; the difference is what was done for it. */
  from: number;
  done: boolean;
  /** The title when it was planned, for a step done with a work that is gone since. */
  title: string;
};
export type Plan = {
  day: number;
  minutes: Length;
  steps: Step[];
  /** Works the learner chose with Change; they come first when the plan is made again. */
  picks: string[];
};
/** Which steps can be offered: Review and Practice are extensions that may be turned off. */
export type Can = { review: boolean; practice: boolean; quiet: boolean };

export const stepKey = (s: Pick<Step, "kind" | "work">) => `${s.kind}:${s.work}`;

/** Practice doesn't say how long a line takes with listening to it again, so this is a round guess. */
const LINES = 5;
const MINUTES_PER_LINE = 1;
const SECONDS_PER_MEANING = 20;
/** Short items fill the time, but not with more steps than this (shadowing or meanings aside). */
const MOST_STEPS = 6;
/** This share of a goal counts as done: the numbers behind it are estimates. */
const ENOUGH = 0.8;

const isStarted = (w: HomeWork) => w.readAt !== null && !w.finished;
const isNew = (w: HomeWork) => w.readAt === null;
const canRead = (w: HomeWork) => w.words > 0;
const canListen = (w: HomeWork) => w.media;

/** What can be gone on with, last read first, then what was never opened, newest first. */
export function pool(o: HomeOverview): HomeWork[] {
  const started = o.works.filter(isStarted).sort((a, b) => b.readAt! - a.readAt!);
  return [...started, ...o.works.filter((w) => isNew(w) && (canRead(w) || canListen(w))).sort((a, b) => b.createdAt - a.createdAt)];
}

/** The work of the Continue card: the one read last, else the shortest one there is to start with. */
export function front(o: HomeOverview): HomeWork | null {
  const all = pool(o);
  if (all[0] && isStarted(all[0])) return all[0];
  return all.filter(canRead).reduce<HomeWork | null>((a, b) => (a && a.words <= b.words ? a : b), null) ?? all[0] ?? null;
}

export function shelves(o: HomeOverview, steps: Step[]): { started: HomeWork[]; waiting: HomeWork[] } {
  const named = new Set([front(o)?.id, ...steps.filter((s) => !s.done).map((s) => s.work)]);
  const rest = pool(o).filter((w) => !named.has(w.id));
  return { started: rest.filter(isStarted).slice(0, 5), waiting: rest.filter(isNew).slice(0, 5) };
}

// ---- making the plan --------------------------------------------------------------------------------

type Mode = "read" | "listen";

/** How to take up a work, or null when Quiet leaves no way. Text of a recording is read only then. */
function modeOf(w: HomeWork, quiet: boolean): Mode | null {
  if (canListen(w) && !quiet) return "listen";
  return canRead(w) ? "read" : null;
}

/** Works in the order they are offered: the one of the Continue card, then by `pool`. In Quiet, texts before transcripts. */
function offered(o: HomeOverview, quiet: boolean, picks: string[] = []): { w: HomeWork; mode: Mode }[] {
  const top = front(o);
  const all = [...(top ? [top] : []), ...pool(o).filter((w) => w !== top)].flatMap((w) => {
    const mode = modeOf(w, quiet);
    return mode ? [{ w, mode }] : [];
  });
  const rank = (x: { w: HomeWork }) => (quiet && x.w.media ? 2 : picks.includes(x.w.id) ? 0 : 1);
  return all.sort((a, b) => rank(a) - rank(b));
}

/** Minutes left in a work, or Infinity when that isn't known. */
function minutesLeft(o: HomeOverview, w: HomeWork, mode: Mode): number {
  if (mode === "read") return (w.words - w.wordsBefore) / o.wordsPerMinute.value;
  return w.mediaLeftMs === null || w.partIndex + 1 < w.partCount ? Infinity : w.mediaLeftMs / 60_000;
}

function workStep(o: HomeOverview, w: HomeWork, mode: Mode, slot: StepKind, budget: number): Step {
  const minutes = Math.max(1, Math.round(Math.min(budget, minutesLeft(o, w, mode))));
  const words = Math.min(minutes * o.wordsPerMinute.value, w.words - w.wordsBefore);
  return {
    kind: mode,
    work: w.id,
    slot,
    minutes,
    goal: Math.max(1, Math.round(mode === "read" ? words : minutes * 60)),
    from: mode === "read" ? w.wordsBefore : (o.listened[w.id] ?? 0),
    done: false,
    title: w.title,
  };
}

function shadowStep(o: HomeOverview, w: HomeWork): Step {
  return { kind: "shadow", work: w.id, slot: "shadow", minutes: LINES * MINUTES_PER_LINE, goal: LINES, from: o.shadowed, done: false, title: w.title };
}

/** Steps for `minutes`, taking the finished ones of an earlier plan of today as part of them. `due` is what Review asks now. */
export function makePlan(o: HomeOverview, due: number, minutes: Length, can: Can, before?: Pick<Plan, "steps" | "picks">): Plan {
  const picks = before?.picks ?? [];
  const steps = before?.steps.filter((s) => s.done) ?? [];
  let left = minutes - steps.reduce((n, s) => n + s.minutes, 0);
  const has = (...kinds: StepKind[]) => steps.some((s) => kinds.includes(s.kind));
  const used = new Set(steps.map((s) => s.work));
  const works = offered(o, can.quiet, picks).filter((x) => !used.has(x.w.id));

  if (can.review && due > 0 && left >= 1 && !has("review")) {
    const perCard = o.secondsPerCard.value / 60;
    const most = works.length ? Math.max(1, Math.min(left, Math.ceil(minutes / 3))) : left;
    const goal = Math.max(1, Math.min(due, Math.floor(most / perCard)));
    const time = Math.max(1, Math.round(goal * perCard));
    steps.push({ kind: "review", work: "", slot: "review", minutes: time, goal, from: o.reviews, done: false, title: "" });
    left -= time;
  }

  let last: Step | null = null;
  if (minutes === 30 && left >= 1 && !has("shadow", "meanings")) {
    const lines = pool(o).filter((w) => w.timed).sort((a, b) => Number(picks.includes(b.id)) - Number(picks.includes(a.id)))[0];
    if (can.quiet && can.review && o.held > 0) {
      const time = Math.max(1, Math.min(8, left, Math.round((o.held * SECONDS_PER_MEANING) / 60)));
      const goal = Math.min(o.held, Math.floor((time * 60) / SECONDS_PER_MEANING));
      last = { kind: "meanings", work: "", slot: "meanings", minutes: time, goal, from: o.held, done: false, title: "" };
    } else if (!can.quiet && can.practice && lines && left >= LINES * MINUTES_PER_LINE) {
      last = shadowStep(o, lines);
    }
    left -= last?.minutes ?? 0;
  }

  const media = steps.filter((s) => s.kind === "read" || s.kind === "listen");
  let slots = Math.max(0, (minutes === 5 ? 1 : 2) - media.length);
  let kind = media.at(-1)?.kind;
  // Time a short item leaves over goes to a longer one.
  const stretch = () =>
    steps.forEach((s, i) => {
      if (left < 1 || s.done || (s.kind !== "read" && s.kind !== "listen")) return;
      const longer = workStep(o, o.works.find((w) => w.id === s.work)!, s.kind, s.slot, s.minutes + left);
      left -= longer.minutes - s.minutes;
      steps[i] = longer;
    });
  while (left >= 1 && works.length) {
    if (slots < 1) {
      stretch();
      // All of them are short: another item, unless hardly any time is left or it gets to be many.
      if (left < Math.max(1, minutes / 10) || steps.length >= MOST_STEPS) break;
    }
    // Reading and listening take turns when there is something for both.
    const i = Math.max(0, works.findIndex((x) => kind !== undefined && x.mode !== kind));
    const [{ w, mode }] = works.splice(i, 1);
    const share = slots > 1 && works.length && left >= 4 ? Math.ceil(left / 2) : left;
    const step = workStep(o, w, mode, mode, share);
    steps.push(step);
    left -= step.minutes;
    kind = mode;
    slots--;
  }
  stretch();
  // Nothing else to read or listen to: more of the waiting cards.
  const review = steps.find((s) => s.kind === "review" && !s.done);
  if (review && left >= 1) {
    const perCard = o.secondsPerCard.value / 60;
    review.goal = Math.min(due, Math.floor((review.minutes + left) / perCard));
    review.minutes = Math.max(1, Math.round(review.goal * perCard));
  }
  if (last) steps.push(last);
  return { day: o.day, minutes, steps, picks };
}

// ---- during the day ---------------------------------------------------------------------------------

function isDone(s: Step, o: HomeOverview, due: number): boolean {
  const w = o.works.find((x) => x.id === s.work);
  switch (s.kind) {
    case "review":
      return o.reviews - s.from >= s.goal || (due === 0 && o.reviews > s.from);
    case "read":
      return !!w && (w.finished || w.wordsBefore - s.from >= s.goal * ENOUGH);
    case "listen":
      return !!w && (w.finished || (o.listened[w.id] ?? 0) - s.from >= s.goal * ENOUGH);
    case "shadow":
      return o.shadowed - s.from >= s.goal;
    case "meanings":
      return s.from - o.held >= s.goal;
  }
}

/** Whether a step can still be taken: its work may be gone, or Review have nothing left. */
function stands(s: Step, o: HomeOverview, due: number, can: Can): boolean {
  if (s.kind === "review") return can.review && due > 0;
  if (s.kind === "meanings") return can.review && can.quiet && o.held > 0;
  const w = o.works.find((x) => x.id === s.work);
  if (!w) return false;
  if (s.kind === "shadow") return can.practice && !can.quiet && w.timed;
  return s.kind === modeOf(w, can.quiet);
}

/** The plan as things are now: steps that happened are marked, and it is made again when a step fell away or the day is over. */
export function follow(plan: Plan | null, o: HomeOverview, due: number, can: Can, minutes: Length = 15): Plan {
  if (!plan || plan.day !== o.day) return makePlan(o, due, plan?.minutes ?? minutes, can);
  const steps = plan.steps.map((s) => (!s.done && isDone(s, o, due) ? { ...s, done: true } : s));
  if (steps.some((s) => !s.done && !stands(s, o, due, can))) return makePlan(o, due, plan.minutes, can, { steps, picks: plan.picks });
  // Nothing could be planned before, but something was added or fell due since.
  if (!steps.length) return makePlan(o, due, plan.minutes, can, plan);
  return { ...plan, steps };
}

/** What Change can put in place of a step, the present one included: the same kind first. Always in the same order. */
function choices(plan: Plan, s: Step, o: HomeOverview, can: Can): { w: HomeWork; mode: Mode }[] {
  const others = new Set(plan.steps.filter((x) => x !== s && x.kind !== "shadow").map((x) => x.work));
  if (s.kind === "shadow") return pool(o).filter((w) => w.timed).map((w) => ({ w, mode: "listen" as const }));
  if (s.kind !== "read" && s.kind !== "listen") return [];
  const all = offered(o, can.quiet).filter((x) => !others.has(x.w.id));
  return [...all.filter((x) => x.mode === s.slot), ...all.filter((x) => x.mode !== s.slot)];
}

export const canChange = (plan: Plan, s: Step, o: HomeOverview, can: Can) =>
  !s.done && choices(plan, s, o, can).some((x) => x.w.id !== s.work);

/** The next item in place of a step's. */
export function change(plan: Plan, s: Step, o: HomeOverview, can: Can): Plan {
  const list = choices(plan, s, o, can);
  const next = list[(list.findIndex((x) => x.w.id === s.work) + 1) % list.length];
  if (!next || next.w.id === s.work) return plan;
  // The time that was meant for the step, not what was left of a short item.
  const free = plan.minutes - plan.steps.reduce((n, x) => n + (x === s ? 0 : x.minutes), 0);
  const step = s.kind === "shadow" ? shadowStep(o, next.w) : workStep(o, next.w, next.mode, s.slot, Math.max(1, free));
  return { ...plan, steps: plan.steps.map((x) => (x === s ? step : x)), picks: [...plan.picks.filter((id) => id !== s.work && id !== next.w.id), next.w.id] };
}

/** Put a step first among those still to do. */
export function takeFirst(plan: Plan, s: Step): Plan {
  const rest = plan.steps.filter((x) => x !== s);
  return { ...plan, steps: [...rest.filter((x) => x.done), s, ...rest.filter((x) => !x.done)] };
}

// ---- words ------------------------------------------------------------------------------------------

const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

/** Two figures at most: these are estimates. */
export function about(n: number): number {
  const unit = n < 100 ? 10 : n < 1000 ? 50 : 10 ** Math.floor(Math.log10(n) - 1);
  return Math.max(unit, Math.round(n / unit) * unit);
}

export function clock(ms: number): string {
  const s = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
}

/** The part a work goes on in; empty when it has only one. */
export const partName = (w: HomeWork) => (w.partCount > 1 ? w.partTitle?.trim() || `Part ${w.partIndex + 1} of ${w.partCount}` : "");

export const DONE: Record<StepKind, string> = { review: "Done", read: "Read, done", listen: "Listened, done", shadow: "Shadowed, done", meanings: "Done" };

/** What a step is: `title` in the learner's language when `foreign`. */
export function describe(s: Step, o: HomeOverview, due: number): { title: string; foreign: boolean; detail: string } {
  const w = o.works.find((x) => x.id === s.work);
  const time = count(s.minutes, "minute");
  const line = (...parts: string[]) => parts.filter(Boolean).join(" · ");
  if (s.kind === "review") {
    const n = s.done ? s.goal : Math.min(s.goal, due);
    return { title: `Review ${due > n && !s.done ? `${n} of ${count(due, "card")}` : count(n, "card")}`, foreign: false, detail: `About ${time}` };
  }
  if (s.kind === "meanings") return { title: `Add ${s.goal === 1 ? "a meaning" : `${s.goal} meanings`}`, foreign: false, detail: `${count(o.held, "saved word")} ${o.held === 1 ? "has" : "have"} none yet · about ${time}` };
  const title = w?.title ?? s.title;
  if (!w) return { title, foreign: true, detail: "" };
  if (s.kind === "shadow") return { title, foreign: true, detail: line(`Shadow ${count(s.goal, "line")}`, partName(w), `about ${time}, uses the microphone`) };
  if (s.kind === "listen") return { title, foreign: true, detail: line(w.mediaMs ? `Listen from ${clock(w.mediaMs)}` : "Listen", partName(w), `about ${time}`) };
  return { title, foreign: true, detail: line(w.media ? "Read the transcript" : "Read", partName(w), `about ${count(about(s.goal), "word")}, ${time}`) };
}
