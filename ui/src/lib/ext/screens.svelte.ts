import { route } from "../route.svelte";

// UI state for extension screens (SPEC §11.1): the overlay opened by `alst.ui.openScreen` and the file prompt.

export const screens = $state<{
  /** A screen shown over whatever is open, with the payload it was opened with. */
  overlay: { extId: string; screenId: string; payload: unknown; nonce: number } | null;
  /** A pending request for a file from an extension. */
  filePrompt: { extId: string; accept: string; resolve: (v: { uploadId: string; name: string } | null) => void } | null;
  /** What Home asked the screen of a place to open (its `open` event). */
  asked: Partial<Record<"review" | "practice", { payload: unknown; nonce: number }>>;
}>({ overlay: null, filePrompt: null, asked: {} });

let nonce = 0;

/** A part the extension asked the reader to open. */
export function openPart(partId: string, start?: number) {
  if (partId) route.read(partId, start);
}

export function openScreen(extId: string, screenId: string, payload: unknown) {
  screens.overlay = { extId, screenId, payload, nonce: ++nonce };
  route.overlay();
}

/** Go to Review or Practice and have its screen open something there. */
export function openPlace(place: "review" | "practice", payload: unknown) {
  screens.asked[place] = { payload, nonce: ++nonce };
  route.open(place);
}

export function closeScreen() {
  if (route.now.overlay) route.back();
}

export function pickFile(extId: string, accept: string): Promise<{ uploadId: string; name: string } | null> {
  screens.filePrompt?.resolve(null);
  return new Promise((resolve) => {
    screens.filePrompt = { extId, accept, resolve };
  });
}
