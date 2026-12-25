// Practice module (SPEC §18.7). Everything goes through the public host API. The worker opens the screen at a cue (the
// reader's cue actions) and reads the minimal-pair data that language extensions contribute (a screen has no network).

const open = (mode) => async (a) => {
  await alst.ui.openScreen("practice", { mode, workId: a.workId, partId: a.partId, language: a.language, cue: a.cue });
};

export const commands = {
  "shadow-cue": open("shadow"),
  "dictation-cue": open("dictation"),
};

/** `{sets: [{id, title, description, needsAudio, items, extensionId, baseUrl}]}` for one language. */
async function pairSets(language) {
  const contribs = await alst.extensions.contributions("minimalPairs", { language });
  const sets = [];
  for (const c of contribs) {
    try {
      const r = await fetch(c.baseUrl + c.item.file);
      if (!r.ok) continue;
      const data = await r.json();
      for (const s of data.sets ?? []) sets.push({ ...s, extensionId: c.extensionId, baseUrl: c.baseUrl });
    } catch {
      // A broken data file only hides its own sets.
    }
  }
  return sets;
}

export async function onPanelMessage(_panel, msg) {
  if (msg?.type === "pairs") return { sets: await pairSets(String(msg.language ?? "")) };
  throw new Error(`unknown message ${msg?.type}`);
}
