// The setup of known words (SPEC §3.4): a quick check, a sweep through pages of words, or a pasted list, then a preview. Nothing is
// saved before `save`. What was answered stays here while the window is closed, until the app is.
import { api, type SetupState, type WordAnswer, type WordEstimate, type WordPage, type WordPick, type WordPreview } from "./api";
import { catchUp, type SyncPeer } from "./sync.svelte";

export type Stage = "start" | "check" | "estimate" | "sweep" | "paste" | "preview";
/** Home offers the setup while a language has fewer words with a status than this. */
export const FEW_WORDS = 200;
/** The core makes no estimate from fewer answers to real words. */
const ENOUGH = 12;

export type Question = { text: string; rank: number | null; yes?: boolean };

export class Setup {
  stage = $state<Stage>("start");
  about = $state.raw<SetupState | null>(null);
  /** Words in the frequency list; null before it was read or without one. */
  total = $state<number | null>(null);
  questions = $state<Question[]>([]);
  at = $state(0);
  estimate = $state.raw<WordEstimate | null>(null);
  pages = $state.raw<WordPage[]>([]);
  page = $state(0);
  unknown = $state.raw<ReadonlySet<string>>(new Set());
  text = $state("");
  preview = $state.raw<WordPreview | null>(null);
  /** Paired devices whose words this one may not have yet, as of the preview. */
  behind = $state.raw<SyncPeer[]>([]);
  /** Waiting for the paired devices. */
  syncing = $state(false);
  /** What the last save or undo did. */
  done = $state("");
  error = $state("");
  busy = $state(false);
  /** The list is being read, which takes a moment the first time. */
  reading = $state(false);
  private seed = 0;
  private second = false;

  constructor(readonly language: string) {}

  /** Run one step; a second one doesn't start before it is over. */
  private async step(run: () => Promise<void>) {
    if (this.busy) return;
    [this.busy, this.error] = [true, ""];
    try {
      await run();
    } catch (e) {
      this.error = String(e);
    } finally {
      this.busy = this.reading = this.syncing = false;
    }
  }

  get hasList() {
    return !!this.about && (this.about.ownList !== null || !!this.about.package?.installed);
  }
  private async look() {
    this.about = await api.setupState(this.language);
  }
  refresh = () => this.step(() => this.look());

  useList = (file: File) =>
    this.step(async () => {
      await api.setupKeepList(this.language, file);
      this.reset();
      await this.look();
      this.total = (await api.setupList(this.language)).words;
    });
  forgetList = () =>
    this.step(async () => {
      await api.setupForgetList(this.language);
      this.reset();
      await this.look();
    });
  private reset() {
    Object.assign(this, { questions: [], at: 0, estimate: null, pages: [], page: 0, unknown: new Set(), total: null, preview: null, second: false });
  }

  // ---- the quick check

  get answers(): WordAnswer[] {
    return this.questions.flatMap(({ rank, yes }) => (yes === undefined ? [] : [{ rank, yes }]));
  }
  get canStop() {
    return this.answers.filter((a) => a.rank !== null).length >= ENOUGH;
  }
  /** Answers given in a check that has no estimate yet. */
  get underway() {
    return !this.estimate && this.answers.length > 0;
  }
  start = () =>
    this.step(async () => {
      this.reset();
      [this.done, this.reading] = ["", true];
      this.total = (await api.setupList(this.language)).words;
      this.seed = crypto.getRandomValues(new Uint32Array(1))[0];
      this.questions = await api.setupQuestions(this.language, this.seed, [], []);
      this.stage = "check";
    });
  answer = (yes: boolean) =>
    this.step(async () => {
      if (this.stage !== "check" || !this.questions[this.at]) return;
      this.questions[this.at].yes = yes;
      if (this.at + 1 === this.questions.length && !this.second) {
        const more = await api.setupQuestions(this.language, this.seed, this.answers, this.questions.map((q) => q.text));
        this.second = true;
        this.questions.push(...more);
      }
      if (this.at + 1 < this.questions.length) this.at++;
      else await this.judge();
    });
  /** To the word before. */
  back = () => {
    if (!this.busy && this.stage === "check" && this.at > 0) this.at--;
  };
  /** Make do with the answers so far. */
  stop = () => this.step(() => this.judge());
  private async judge() {
    this.estimate = await api.setupEstimate(this.language, this.answers);
    if (!this.estimate) throw new Error("There are too few answers for an estimate.");
    Object.assign(this, { pages: [], page: 0, unknown: new Set(), stage: "estimate" });
  }

  // ---- the sweep

  sweep = () =>
    this.step(async () => {
      if (!this.pages.length) {
        const first = await api.setupPage(this.language, this.estimate!.start, false);
        // Every word from here on has a status: show the last ones that don't.
        this.pages = first.words.length ? [first] : [await api.setupPage(this.language, this.estimate!.start, true)];
        this.page = 0;
      }
      this.stage = "sweep";
    });
  get isLastPage() {
    return this.page === this.pages.length - 1 && this.pages[this.page].end >= (this.total ?? 0);
  }
  next = () =>
    this.step(async () => {
      if (this.page + 1 === this.pages.length) {
        const more = await api.setupPage(this.language, this.pages[this.page].end, false);
        if (!more.words.length) return;
        this.pages = [...this.pages, more];
      }
      this.page++;
    });
  /** The page before, which may be one with more common words than the sweep began with. */
  before = () =>
    this.step(async () => {
      if (this.page > 0) return void this.page--;
      const more = await api.setupPage(this.language, this.pages[0].start, true);
      if (more.words.length) this.pages = [more, ...this.pages];
    });
  toggle(key: string) {
    const unknown = new Set(this.unknown);
    if (!unknown.delete(key)) unknown.add(key);
    this.unknown = unknown;
  }

  // ---- preview, save, undo

  /** Every page that was on screen counts, also when the learner went back to easier words after it. */
  private get pick(): WordPick {
    if (this.from === "paste") return { from: "pasted", text: this.text };
    return {
      from: "sweep",
      total: this.total ?? 0,
      answers: this.answers,
      start: this.pages[0].start,
      end: this.pages.at(-1)!.end,
      unknown: [...this.unknown],
    };
  }
  from = $state<"sweep" | "paste">("sweep");
  review = (from: "sweep" | "paste") =>
    this.step(async () => {
      this.from = from;
      // First what the other devices have, so that the numbers are right.
      this.syncing = true;
      this.behind = await catchUp();
      this.syncing = false;
      this.preview = await api.setupPreview(this.language, this.pick);
      this.stage = "preview";
    });
  save = () =>
    this.step(async () => {
      const { marked } = await api.setupSave(this.language, this.pick);
      this.done = `${count(marked, "word is", "words are")} now marked as known.`;
      if (this.from === "paste") this.text = "";
      else this.reset();
      this.stage = "start";
      await this.look();
    });
  undo = (batch: string) =>
    this.step(async () => {
      const n = await api.setupUndo(batch);
      this.done = `Undone: ${count(n, "word is", "words are")} new again. Words you changed since were left alone.`;
      await this.look();
    });
}

export const count = (n: number, one: string, many: string) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

/** Advice on a page of the sweep, by how many of its words the learner tapped. */
export function advice(page: WordPage, unknown: ReadonlySet<string>, first: boolean): "easier" | "finish" | null {
  const n = page.words.filter((w) => unknown.has(w.key)).length;
  if (first && page.start > 0 && n * 5 > page.words.length) return "easier";
  return n * 2 > page.words.length ? "finish" : null;
}

const setups = new Map<string, Setup>();
export function setupFor(language: string): Setup {
  if (!setups.has(language)) setups.set(language, new Setup(language));
  return setups.get(language)!;
}
