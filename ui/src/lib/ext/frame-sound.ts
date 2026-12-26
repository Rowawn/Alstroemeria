// What an extension's page may start in the app itself, speech and recording, ends with the page (SPEC §11.1): sound inside its frame
// goes away with the frame, these would not.
import { cancelRecording } from "./record.svelte";
import * as tts from "./tts";

const LOUD = new Set(["tts.speak", "ui.record"]);

export function frameSound(extId: string) {
  let front = true;
  let used = false;
  return {
    /** Call before serving `method`; throws when the page can't be seen. */
    check(method: string) {
      if (!LOUD.has(method)) return;
      if (!front) throw new Error("this page is not in front");
      used = true;
    },
    /** The page came into view or went out of it, for good if it closed. */
    show(yes: boolean) {
      front = yes;
      if (yes || !used) return;
      used = false;
      tts.stop();
      cancelRecording(extId);
    },
  };
}
