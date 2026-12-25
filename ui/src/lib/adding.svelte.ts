import { errorText } from "./langdata-state.svelte";
import { toast } from "./notify.svelte";

/** Whether the Library's Add window is open. Home opens it too. */
class Adding {
  open = $state(false);
}
export const adding = new Adding();

/** One import at a time in a form of the Add window. It goes on when the window is closed, and then a message says how it ended. */
export class Import {
  busy = $state(false);
  error = $state("");
  /** The error as it came, for what can be put right (`needsLangData`). */
  cause = $state.raw<unknown>(null);
  #gone = false;

  constructor() {
    $effect(() => () => void (this.#gone = true));
  }
  /** `done` gets the title of what was added. */
  async run(add: () => Promise<{ title: string }>, done: (title: string) => void) {
    this.error = "";
    this.cause = null;
    this.busy = true;
    try {
      const { title } = await add();
      toast(`Added “${title}”`);
      done(title);
    } catch (e) {
      this.fail(e);
    } finally {
      this.busy = false;
    }
  }
  fail(e: unknown) {
    this.cause = e;
    this.error = errorText(e);
    if (this.#gone) toast(`Not added: ${this.error}`, "error");
  }
}
