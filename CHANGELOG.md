# Changelog

All notable changes to the app are listed here (format: [Keep a Changelog](https://keepachangelog.com/)). Each
release's notes are its section of this file. The version is the app's (`scripts/bump-version.mjs`); crates keep
their own versions.

## [Unreleased]

## [0.3.0] - 2026-12-26

**Update all your devices.** This version changes how data is stored, so a device on 0.2.0 or older can't sync with an updated one until it is
updated too. Your library is carried over the first time the app opens. This can't be undone, so sync your devices before updating.

Good to know: the Whisper add-on and the ready-made list of common Spanish words are not available for download yet. The app says so where it
matters, and both can be added from a file.

### Added
- Practice: shadowing (repeat after a sentence, or speak along, and compare your melody and timing with the original), dictation, and minimal pairs
  for Spanish, Japanese and Korean, with statistics. Recordings stay on the device you made them on.
- Transcription: podcasts, audio and video without a text can be added, and turned into one on your own device by the Whisper add-on.
- Extensions can carry native libraries. The app warns about these, and each device asks you before it runs one.
- A new frame for the app: Home, Library, Review, Practice and Settings, in a bar on top or a slim sidebar (Settings → Appearance; remembered
  on each device), and a tab bar along the bottom on phones. Review shows how many cards are waiting.
- Home: continue where you left off, with a plan for the 5, 15 or 30 minutes you have: reviews, reading, listening, shadowing. Each step says
  what it is, how much and about how long, starts with one click, can be swapped (Change) or taken first (Do this now), and is ticked off
  when you have done it. Below are covers of what you started or haven't opened yet, and your last seven days.
- The Library shows your items as a list or as covers (also in Settings → Appearance), with search by title and author, filters by type and
  progress, and sorting. Books and other works in parts list their parts and mark where you are. All ways to add something are behind one Add button.
- The reader's header is one slim strip: back, title and chapter, "3 of 24" with arrows (press it for all parts), and a menu for the rest. On a phone the
  player is much smaller and each sentence has the whole width, so several lines of text stay in sight beside an open word.
- On phones, buttons and checkboxes everywhere are large enough to press, and a review card fits with its answer buttons, on the smallest too.
  Undo in a review is no longer under the speaker on wider phones, and Home shows its two lines of text whole with Android's smaller or larger text.
- Known words: tell the app which words you already know, on Home while a language is new, and in Settings → Languages. A quick check of about 40
  words, some of them invented, estimates how many you know; then you look through pages of 50 words around that level and tap the ones
  you don't know. Or paste or open a list of your own. You see how many words it is before anything is saved, words that have a status
  are never changed, and all of it can be undone later. A list typed in capitals is saved in small letters. The check needs a list of words by how common they are, which for now is a file you choose: words with
  counts, shares or ranks, also as a table. If the app can't tell which words are the most common, it says so. With a dictionary
  installed, the check asks for no names or curse words, and at most about a tenth of the words marked without being shown are in doubt. Lists of words exported with notes over several lines work too.
- Fix timing: when the text of a podcast, video or audiobook doesn't match its sound, press "Fix timing" at the player (on a phone, on the sentence
  being played), listen, and press "Starts now" on a sentence when you hear it begin. It and everything after it move along; what comes
  before stays. It can be undone, step by step, and reaches your other devices.
- Marking many words at once (the quick check, a list, or finishing a text) no longer changes words you had given a status on a device that
  had not synced yet, and undoing it no longer deletes them there. Before counting, the app syncs, and names a device it can't reach.
- Saving a translation or a parent for a word that is still new on one device no longer takes away the status it has on another.
- Quiet, on Home: a plan without listening or speaking, and Review without sound on this device. Audio you start yourself in a text still plays.
  Review stays silent while it can't tell whether sound is allowed. In Practice, words of a round are then said only when you press Play.
- Practice, Review, speech and the reader's player stop when you leave them, also when the sound was still loading and would have started later. A
  recording in progress ends too. Imported cards with sound of their own in their template follow the speaker button.
- One language is active at a time, chosen in the menu. Library, Review, Practice and Settings all follow it, and it is remembered.
- Review and Practice keep what you were doing when you go elsewhere and come back, silently.
- On Android, Back goes one step back instead of closing the app, and closes an open dialog, menu or word first.
- The app remembers where you are in each text, recording and video, and opens it there again, on your other devices too. The library shows how far
  you are. Playback never starts by itself.
- Library items can be renamed and deleted, on all your devices. Before deleting, the app says what goes (the text, and the audio or video
  if nothing else uses it) and what stays (your words, cards, reviews and history).
- Keyboard shortcuts in the reader: arrows move between words and, with Shift, select a phrase; N and L go to the next new word or word
  being learned; 1-5, K and X set the status; E edits the translation; Space plays and pauses; Esc closes the word. Press ? or
  "Shortcuts" for the list.
- Forms of a word share one review card: adding *hablaron* and *hablé* gives one card for *hablar*, with example sentences
  using either. When you add, change or remove a word's parent, its card and review history go along.
- "Add to review" fills in an empty translation with the first sense of your first dictionary, and says which. It never changes
  one you wrote.
- Words without a meaning are held back from review instead of showing the same word on both sides. The Review screen lists them with a
  field for the meaning, and a suggestion from the dictionary where there is one.
- A conjugated word shows the definition of its dictionary form and how it relates to it, such as "third-person plural
  preterite of hablar", and proposes that form as parent, saved when you pick a status. Words with several possible forms
  (casas: casa, casar) offer each and choose none. Settings → Languages has a choice between English and Spanish wording.
- Dictionaries can be put in order (arrows in Settings → Dictionaries); results in the word window follow it, and it syncs.
- Review has a speaker button that mutes and unmutes sound on this device. Before the first sound of a session it counts
  down, "Audio in 3…", so there is time to mute.
- The word window says "Saved" when a word was saved, and says so if it was not.
- Extensions: `alst.storage.local`, a key/value store that stays on the device.

### Changed
- The word window lies along the bottom of the reader, in three columns, and the text no longer moves over for it. The word you clicked stays in sight.
  On phones it is a sheet that leaves the word visible, above the on-screen keyboard. Notes, and dictionaries after the first, are folded away.
- Texts are set in a reading font with shorter lines.
- The panel of an extension stays beside the text while a word is open; in a small window it and the word window take turns.
- A new look, light and dark.
- Dictionaries, languages, transcription, devices, extensions, export and updates are now all in Settings.
- Transcription is one screen: Whisper's models and options are part of it.
- When a sync breaks off, the app tries again by itself, up to three times. If that doesn't work, or can't, Devices says in one sentence what
  happened and what to do, for example which of the two devices needs an update. A device that is just asleep or away is no longer shown as an
  error, and "Sync now" always gives an answer.
- Dictionary results list each meaning on its own line with its own ＋; several are joined with "; ". Grammar, etymology,
  examples and synonyms are collapsed. Dictionaries whose file the app has kept are converted by themselves after the
  update; for older ones it asks once to import the file again, which now replaces the old copy.
- Importing a large dictionary uses about half the memory, and words can be saved while it runs.
- On Android, large files (dictionaries, books, word lists, extensions) are handed over in pieces. A 22 MB dictionary took 1.8 GB of memory and
  stopped the app for 13 seconds; now it needs about 120 MB and never stops it for longer than a quarter of a second.
- "Finish part" takes one click and opens the next part. "Mark remaining new words as known" now sits beside the button, starts
  unticked and is remembered on each device; a message says how many words were marked and offers Undo.

### Fixed
- On Android, leaving the app with Back no longer ends it, so an import goes on when you come back. Dialogs and the word window fit above the on-screen keyboard, text no
  longer shows through behind the clock, and what you touched last no longer looks chosen.
- Opening a word in a long text is faster.
- While a dictionary was being imported, the window could stop for up to about half a second when you opened or saved a word.
- On a Mac, selection lists have the same height as the fields and buttons beside them.
- While a recording plays, its current sentence no longer slips under the player or the word window.
- A text opened where you left off no longer has that line hidden behind the menu.
- The menu's items no longer overlap the language in a small window.
- When two devices had different versions of the app, one of them named the wrong device to update.
- Setting a word's status no longer wipes a translation or parent that a new review card or another device filled in while the word was open. The
  open word now shows such changes by itself, without touching what you are typing.
- When a word was put in review on one device while another saved its parent, its card stayed behind with its history, and was never shown. It now
  joins the parent's card with every answer. Cards already left behind are repaired at start.
- Some words listed as needing a meaning stayed there after one was typed.
- Adding a second dictionary while one was being imported could freeze the app until the second was done. The Dictionaries screen now keeps showing
  the import when you leave it and come back.
- Deleting a large dictionary no longer blocks the app: it disappears at once and is cleared away in the background.
- The dictionary form of a word is found in the next dictionary when the first one lists the word only under an idiom.
- "Mark remaining new words as known" also marks words that are saved but still New, such as a dictionary form that was only saved as a parent;
  before, they stayed New for ever. Undo makes them New again.
- Undoing a review also gives the word's forms back the status each had, instead of one level for all.
- "Open in reader" on a review card goes to the sentence instead of the beginning of the text.
- A status picked just after extending a selection could be saved for the shorter one.
- Review cards show example sentences from your library; until now only mined ones appeared.
- A review no longer lowers a word you had marked higher than its card, and marking one form of a word as known no longer stops
  the review of its other forms.
- "Casa" and "casa" no longer make two parents.
- Home, Review and the number of waiting cards no longer take seconds with many words and cards, up to half a minute when thousands of words had no
  meaning. The app is also much faster after a sync and when adding all learning words to review.
- Clicking a word no longer pauses for about half a second with large dictionaries installed, and never freezes the window.
- No more white flash when opening Review, Practice or Whisper, or flipping a card, in dark mode.

## [0.2.0] - 2026-11-07

### Added
- Content packs (`.alpack`): import a ready-made set of texts with a review screen before anything is added; the library
  can filter by pack.
- Spaced-repetition reviews (the SRS module) with the FSRS-6 scheduler: decks, review, browse, stats and deck options.
- Concept cards for words, each review showing a different example sentence from your reading; mine a sentence from the
  reader in one tap. Reviews can update a word's status, or the other way round (a setting).
- Anki import and export of `.apkg` files exported with "Support older Anki versions", including review history.
- Reviews sync between devices and are merged when two devices reviewed offline.

## [0.1.1] - 2026-10-28

### Changed
- When a video or audio file will not play, the message now includes the browser's error code and the position it stopped at,
  so the cause can be found.

## [0.1.0] - 2026-10-27

First public release.

### Added
- Reader for texts, EPUBs and web pages with term statuses, multi-word terms and Yomitan-format dictionaries.
- Audio and video with subtitle-synced reading, podcast and YouTube import.
- Extensions (languages, add-ons, panels) with a permission model; first-party Spanish, Japanese and Korean
  language extensions, furigana, pitch accent, hanja and grammar-colour add-ons.
- Japanese and Korean word grouping with deinflection.
- Peer-to-peer sync over the local network: pairing by code or QR, automatic discovery, media and dictionary sharing.
- Japanese and Korean language data as a download (about 10 and 20 MB), or import from a file, or from a paired device.
- Updates: the desktop app offers new versions from GitHub Releases; the Android app shows when one is available.

### Notes
- macOS and Windows builds are not code-signed; see the README for the first-run steps.
