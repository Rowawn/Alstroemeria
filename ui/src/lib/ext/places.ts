// Where the screens of extensions appear (SPEC §11.1). An extension names the place in its manifest; the app doesn't know
// which extension is behind Review or Practice.
import type { ExtInfo, ExtensionList } from "./types";

export type ExtScreen = { ext: ExtInfo; id: string; title: string };
export type ScreenPlaces = {
  /** The screen that fills each fixed place: the first enabled one that asks for it. */
  review: ExtScreen | null;
  practice: ExtScreen | null;
  /** Screens of extensions that write transcripts: Settings → Transcription. */
  transcription: ExtScreen[];
  /** All the others, listed in Settings. */
  others: ExtScreen[];
};

export function placeScreens(list: Pick<ExtensionList, "extensions" | "platform">): ScreenPlaces {
  const out: ScreenPlaces = { review: null, practice: null, transcription: [], others: [] };
  for (const ext of list.extensions) {
    if (!ext.enabled || ext.blocked || (ext.platforms && !ext.platforms.includes(list.platform))) continue;
    for (const s of ext.contributes.screens ?? []) {
      const screen = { ext, id: s.id, title: s.title };
      if (s.place && s.place in { review: 1, practice: 1 } && !out[s.place]) out[s.place] = screen;
      else if (ext.contributes.transcribers?.length) out.transcription.push(screen);
      else out.others.push(screen);
    }
  }
  return out;
}

export const screenKey = (s: ExtScreen) => `${s.ext.id}:${s.id}:${s.ext.version}`;
