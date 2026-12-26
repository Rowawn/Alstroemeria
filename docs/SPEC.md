# Alstroemeria — Technical Specification

Status: v0.1 (foundation spec, written before any code). Working name: **Alstroemeria**.
This document is the source of truth for architecture decisions. Change it deliberately, in the
same commit as the code that depends on the change.

Sections are numbered so sessions can reference them (`SPEC §6.3`) and read only what they need.

---

## 1. Purpose and principles

A lightweight, local-first app for language acquisition through immersion (articles, books,
podcasts, video, music with lyrics), with vocabulary tracking, dictionaries and Anki export —
in the tradition of Lute and LingQ — plus:

1. **Cross-platform, one codebase:** Windows, macOS, Linux, Android; iOS/iPadOS later.
2. **Local-first, peer-to-peer sync** over the local network. No server, no account.
3. **Everything is an extension.** Languages, language-specific tools, language-universal tools
   and large features (SRS, shadowing) all plug into one versioned API.
4. **Light:** small installers, fast startup, low memory, works fully offline.
5. **Portable content:** an importable *content pack* format that an AI agent or a person can produce.

Non-goals for v1: cloud accounts, AnkiWeb sync, running Anki add-ons, social features.

## 2. Platforms and stack

| Layer | Choice |
|---|---|
| App shell | Tauri 2 |
| Core logic | Rust (Cargo workspace of small crates) |
| UI | Svelte 5 + TypeScript + Vite |
| Storage | SQLite (`rusqlite`, bundled), one database per device + content-addressed media folder |
| CJK tokenizing | Lindera (ja: UniDic or IPADIC, ko: ko-dic, zh: CC-CEDICT) — added in M5 |
| Scheduler (later) | `fsrs-rs` |

Platform notes:
- **Android:** built with `tauri android`. Sync runs only while the app is in the foreground.
- **iOS/iPadOS (M10):** requires full Xcode and an Apple Developer account. Needs
  `NSLocalNetworkUsageDescription` and `NSBonjourServices` in Info.plist for LAN sync.
  App Store rules forbid downloading native code → see §6.4.
- Video/audio play through the platform webview's `<video>/<audio>`; codec support varies on
  Android (prefer H.264/AAC, MP3, Opus/WebM where available).

## 3. Architecture overview

```
┌──────────────────────── UI (Svelte, webview) ─────────────────────────┐
│ Home · Library · Reader · Review · Practice · Settings (§3.1)         │
│ Extension host: one Web Worker per JS/WASM extension (sandboxed)      │
└───────────────▲──────────────────────────────────▲────────────────────┘
                │ Tauri commands/events (typed)     │ host API (RPC via UI)
┌───────────────┴──────────────── Rust core ───────┴────────────────────┐
│ alst-core   DB, migrations, models, HLC, change capture, event log     │
│ alst-text   tokenizer engines, term matching, EPUB/SRT/VTT/LRC parsing │
│ alst-ext    manifests, registry, capability resolution, native tier    │
│ alst-dict   Yomitan dictionary import + lookup                         │
│ alst-sync   discovery, pairing, change exchange (M6)                   │
│ alst-pack   .alpack import/validation (M8)                             │
└────────────────────────────────────────────────────────────────────────┘
```

Rules:
- `src-tauri` is a **thin shell**: command handlers delegate to crates. No business logic there.
- Crates must not depend on Tauri, so they are testable with plain `cargo test`.
- Heavy work (tokenizing, dictionary search, parsing, audio, later ML) lives in the native core and
  is exposed to extensions as **core services** (§6.6). This is how extensions get native speed
  on every platform, including iOS.

### 3.1 The frame and the look (M12)

**Five places:** Home, Library, Review, Practice, Settings. The menu (`Nav.svelte`) is a bar on top (default) or a slim rail on the
left; the phone layout (760 px or narrower, or a phone on its side) always has a tab bar at the bottom, and none while reading.
The Review button shows how many cards Review would ask right now in the active language (`review_due`, `alst_srs::sched::due_count`:
today's queue with its limits, decks without a language included). Ctrl/Cmd+K also goes to the places.

**One active language**, chosen in the menu, for every place and extension screen (§11.1). Until the learner picks one it is that of the
text last read, else of the newest item, else the first installed. An open text keeps its own language. Importing a pack switches to
the pack's language, so that its items show.

**Options per device** (`options.svelte.ts`, `localStorage`, never synced, since a phone and a computer differ): the active language,
`menu` (`top`, `side`), `libraryView` (`list`, `covers`), `librarySort` (§3.3), `quiet` (`off`, `on`, §3.2).

**Where the learner is** (`route.svelte.ts`) lives in the browser history: place, section of Settings, open part, extension screen on top.
Android's Back goes one step back, and leaves the app only from the first one. It then stays in memory. Android stops an app out of sight
after some seconds to minutes; an import then waits, and goes on when the app is back in front. An open dialog, menu or command list has a step of its
own (`openDialog` in `route.svelte.ts`), so Back closes it, or goes back a step within it, before it leaves the place. Going to the next part is not a step, so Back
from the reader leads to where it was opened. Changing it goes through `route.open/read/list/back`.

**Settings** lists its sections: Dictionaries, Languages, Transcription; Appearance, Devices, Extensions, Export, About and updates; and
the screens of extensions that have no place of their own.

**Look.** All colours, spacing, type sizes and corners are custom properties in `ui/src/theme.css`, light and dark by the system's setting;
shared controls (buttons, fields, dialogs, `.box`, `.row`) are in `ui/src/app.css`; `Dialog.svelte` and `Menu.svelte` are the window and the small menu. Screens use those names and no values of their own, so a new
look does not touch their logic. `--frame-top/left/bottom` say how much of the window the menu covers, for anything sticky or fixed.

| Names | For |
|---|---|
| `--bg`, `--panel`, `--raised`, `--border`, `--ctl-line` | page, boxes, hovered and quiet controls, lines, outlines of controls |
| `--fg`, `--muted`, `--accent`, `--on-accent`, `--soft` | text, lesser text, the main action and text on it, what is chosen |
| `--ok`, `--warn`, `--danger`, `--on-danger`, `--shade`, `--shadow` | states, and what lies behind and under a dialog |
| `--s0`…`--s5`, `--role-*`, `--c-*` | word statuses, render hints (§6.9.6.1), covers |
| `--sp-1`…`--sp-6`, `--t-xs`…`--t-xl`, `--r-ctl`, `--r-box`, `--ctl-h`, `--ui`, `--read` | spacing, type sizes, corners, height of a control, fonts |

**Small windows.** Every screen works from 320 px wide without sideways scrolling. At 760 px or narrower, what can be pressed is 44 px high (`--ctl-h`; a checkbox with
its label; small-looking buttons have a larger invisible area). Only the status buttons are narrower than that, as seven share a row. While a card is asked
on a phone, Review shows no tabs, so that the answer buttons fit. Dialogs fit in what the on-screen keyboard leaves (`on-screen-keyboard.ts`). Looks for "hover" apply only
where there is a pointer, since a touch leaves them behind.

### 3.2 Home and today's plan (M12)

From top to bottom: the Continue card (the only filled button), Today's plan, rows of covers ("Also started", "Waiting on the shelf"; what
the card and the open steps name is left out), and the last seven days. All of it is about the active language.

**Data:** one command, `home_overview` (`alst_srs::today::overview`): the works with the learner's place, time per day, what was done today, paces, due
cards, words without a meaning. It uses the stored `word_count` and never tokenizes. 300 works with 5,000 parts, 5,000 cards and 30,000
events take about 60 ms (release build). The lines at the learner's place and the number of new words come after (`part_glance`), for one part only.
Home asks again on sync, on core events, when the due count changes and when the window comes back.

**The plan** is made in `ui/src/lib/plan.ts`, without DOM, store or clock:
- 5, 15 or 30 minutes: due cards (at most a third of the time if there is something to read), then one or two items, and at 30 minutes shadowing
  5 lines. The first item is that of the Continue card; then reading and listening take turns. Time a short item leaves over goes to the other; if both are
  short, to more items (six steps at most), then to more of the due cards, so that the plan comes close to the time chosen when there is enough to do.
- A recording is listened to; its transcript is read only in Quiet, after other texts. Sound without a text can only be listened to.
- "Change" puts the next item in place of a step's (same kind first, coming round again). "Do this now" puts the step first and starts it.
  Reading and listening open the reader at the learner's place, paused; reviews and meanings open Review, shadowing Practice at the line of that place.
- A step is **done** by what was recorded since it was planned: answers in Review, words the place moved on or seconds listened (80% is enough, as
  the goals are estimates) or a finished work, lines shadowed, meanings added. It stays done. Reading on another device counts once synced.
- The plan is kept per language on this device (`localStorage`, `home.plan.<language>`) for one learning day, which starts when the decks' day
  does (§11.3; the earliest, or 4:00 without decks). A new day makes a new plan of the same length. A step whose work is gone, or that has
  nothing left to do, makes the open steps anew.

**Estimates:** reading speed is the median of the last 30 finished parts without sound (at least 3 of 50 words or more, at 15 to 400 words a
minute; else 80), time per card the mean of the last 200 answers, each at most a minute (at least 20; else 12 s). Shadowing
counts a minute per line and a meaning 20 s: neither is measured. Word counts are rounded to two figures.

**The week** adds up answers (at most a minute each), `media.listen`, finished parts (`part.read`, no longer than 15 words a minute would take), and `ms` of
exercises (§4.3; at most 5 minutes each). A part both read and heard on a day counts once, with the longer time. Time in a part that was not finished is not
recorded, and the chart says so.

**Quiet** lasts until it is switched off, for all languages. It plans no listening or shadowing (adding meanings instead) and silences Review in two ways. Every
screen gets the `quiet` event (§11.1), and the review screen is silent while it is on, whatever is stored. Also `"quiet"` is written to the mute of the extension
behind Review (`storage.local`, key `audio.muted`, §11.9), one switch at a time with the last one winning. Switching it off clears only that value, so a mute
the learner set stays. Turning the sound on in Review during Quiet stores `"unquiet"`, and Home then ends Quiet; `false` alone never does. The reader's
player still plays when pressed.

### 3.3 The Library (M12)

The works of the active language, as a **list** (default; grouped In progress, Not started, Finished) or as **covers**, chosen in the Library or in
Settings → Appearance. Covers and their lines are `Tile.svelte`, which Home uses too. What each `kind` of work (§4.2) is called and its colour and icon are in
`kinds.ts`.

**Data:** `list_works`, and `library_works(language)` with the learner's place in each work (`alst_srs::today::works`, as in §3.2; it never tokenizes). 300 works
with 5,000 parts take about 32 ms (release build). Searching, filtering and sorting happen in the UI (`library.ts`, pure). A work whose parts have not arrived from
another device is shown but can't be opened.

- **Search** looks for every word typed in title and author, without case or accents. **Filters:** type, progress, and pack when there are any (§10.3).
  **Sort:** last opened (default), last added, title, shortest first (no known length goes last). The sort is remembered per device. Search and filters
  last until the language changes, something is added, or the app closes, so that a new start never hides anything; so does the place in the list on return from the reader.
- **Opening** goes to the learner's place. A finished work in several parts shows its parts instead (`Parts.svelte`: all parts, the learner's place marked).
- **"…" on each item:** Parts, Rename, Delete (§4.5). **Add** opens a window with every way to add (§8, §10), into the active language. An
  import goes on when that window is closed, and says when it is done or failed.

### 3.4 Known words (M12)

A window that marks many words as known (status 99) at once: the quick check and the sweep, or a list the learner pastes or opens.
Home offers it while the active language has fewer than 200 words with a status (until "Not now", per language on this device);
Settings → Languages always has it. State: `ui/src/lib/setup.svelte.ts`, kept until the app closes, so closing the window loses
nothing. Commands: `src-tauri/src/setup.rs`. Logic: `alst_text::{vocab, wordlist}`, `Store::mark_new_terms`.

- **Frequency list** (`wordlist::read_frequency`): text lines with a word and a count, in any order, or a table (tabs, semicolons, commas) with
  more columns; without numbers, the order counts. One column decides for the whole file (`table::order`): one named count or frequency, else one the file
  is sorted by from high to low, else the only one there is. Line numbers, ranks and shares that add up are no counts; with nothing but a rank, the lowest is
  the most common. "1.234" is a thousand unless other numbers of its column show that the dot or comma is a decimal mark. If the columns contradict
  each other or could mean either, the list is refused with that reason, since a wrong order would mark rare words as known. It lists forms, not dictionary forms, since each form has its own status
  (ADR 0001). Cleaning keeps entries that are one word by the language's own tokenizer, and drops single letters beyond the 100 most
  common words, three equal letters in a row, words written only with a capital in a list that has both, and repeats by term key
  (counts added up). If the installed dictionaries have at least 70% of the 1,000 most common words, words they lack, or have only
  with a capital (names), are dropped too; where many ordinary words have a capital (German), names stay. The first 50,000 words are
  used; under 500 the list is refused. Rank = index in the result.
- **Where it comes from:** the learner's own file (`<data>/wordlists/<language>.txt`, on this device only) if there is one, else a language
  data package (§17.3). With neither, the window says so, and offers a file or pasting words.
- **Quick check** (`vocab`): two rounds of 14 real and 6 invented words. The first goes evenly over the logarithm of the rank; the second over
  the part where the first leaves doubt. Seeded, so a seed always gives the same words. Not asked are words a dictionary also has
  with a capital (names), and those a dictionary's first entry calls vulgar, with their forms (`alst_dict::fit_to_ask`); they stay
  in the list and the sweep. Without a dictionary, any word of the list may be asked. Invented words come from which letter follows
  which three in the list's words (two, if the list is short); one is refused if the list or a dictionary has it, if a list word begins
  the same way (it may be a form the list lacks), if a list word is one letter or accent away, or if its accents are where real words
  have none. Yes by →, Y or button, no by ←, N or button; Backspace goes back; stopping is possible after 12 real words.
- **Estimate:** Bayesian, over learners who know the word at rank r with the chance `1 / (1 + (r / middle)^(1 / width))` and say yes to
  an unknown word, real or invented, with the same chance `guess`. Shown as "about" with its 80% range, to two digits.
- **Sweep:** pages of 50 New words in order of rank, from the last rank likely known (85%), but between 40% and 80% of the estimate, and never so far that more
  than a tenth of the words before it are in doubt. The learner
  taps the ones they don't know, goes on, or back to easier words. Every New word before the end of the last page shown is
  marked, except those tapped and those answered with no.
- **Own list** (`wordlist::read_words`): one word or short phrase per line, or a table (tab, semicolon, comma) with a word column by its
  heading or else the first; any encoding `cues::decode` knows. Case and repeats don't matter; accents do. If most of the list is in capitals,
  its words are stored in small letters; a few in capitals among others (abbreviations) and names stay as typed.
- **Preview** before saving: how many words, how many of them were never shown (with the rarest and an estimate of how many the learner may
  not know), how many keep the status they have, how many stay New, what was left out. The save works all of this out again itself.
- **Saving** is one transaction and gives a status only to New words (§4.3 `terms.marked`); it makes no cards. The window lists this device's
  batches that can be undone, whenever they were made; undo makes the words New again except those changed since and those with a
  status from another device (§9.10).
  10,000 words on a Mac (release build): save 0.9 s, undo 1 s, sync 2 s in 50 messages of about 330 kB, at most 0.15 s for one.
- **Other devices:** before the preview counts, the app syncs with paired devices that didn't sync within the last minute, for at most 8 s
  (`catchUp`). The preview names those it couldn't reach and when they last synced; the learner can go on. Without paired devices nothing of this shows.

## 4. Data model

### 4.1 Conventions

- IDs: UUIDv7 strings (time-ordered, globally unique across devices). Rows with a natural key use a
  derived id instead, so devices agree on it (§9.1).
- Every **synced table** has: `id TEXT PRIMARY KEY`, `created_at INTEGER` (unix ms),
  `deleted INTEGER NOT NULL DEFAULT 0` (tombstone; rows are never hard-deleted while sync exists).
  Per-column clocks live in `_changes` (§4.4), not on the row.
- All writes to synced tables go through the core's write layer (`alst-core::store`), never
  raw SQL from elsewhere, so change capture can't be bypassed.
- **Local-only** tables (caches, device secrets, imported dictionary data) are prefixed `local_`.
- Schema changes are numbered SQL migrations in `crates/alst-core/migrations/`.
- Any new table that follows these conventions syncs automatically (§9). New modules get sync for free.

### 4.2 Core tables (synced unless noted)

```
works          id, language, title, kind(text|epub|article|audio|video|lyrics|subtitle),
               author, source_url, source_license, pack_id, pack_item (M8), tags(json), archived,
               settings(json)
packs          id, title, language, topic, level, description, created_by, version_at,
               manifest(json)                       -- imported content packs (§10, M8)
parts          id, work_id, idx, title, text, media_hash, timing(json: cue list, see §8), word_count
               -- a chapter, page, episode, or song; reader opens one part at a time
concepts       id, language, kind(lexeme|grammar|phrase), key, meta(json)
               -- the unit of knowledge; terms point to it; future SRS schedules on it (§11)
terms          id, language, text, text_lc, lemma, concept_id, status, translation,
               reading, notes, tags(json), word_count
reading_positions id(=works.id), part_id, pos, media_ms, finished, read_at   -- §4.6 (M12)
term_parents   id, term_id, parent_id                -- many-to-many, as in Lute
media          id(=sha256), mime, size, original_name -- file stored at media/<ab>/<hash>
extension_state id(=extension id), enabled, settings(json), languages(json)
ext_data       id, extension_id, key, value(json)    -- per-extension synced key/value store
settings       id(=key), value(json)                 -- synced user settings
dictionaries   id, title, revision, language, media_hash, enabled   -- source archives (§9.6, M6)
extension_packages id(=extension id), version, media_hash           -- installed .alext (§9.6, M6)
events         see §4.3 (append-only, synced as a union)
local_settings key, value                            -- device-only settings      (local)
local_peers    site_id, name, cert_fingerprint (unused), public_key, addr, port,
               media_policy(json), paired_at, last_seen, last_vector(json)   (local)
local_sync_clock, local_sync_pending  -- sync bookkeeping (§9.2)                (local)
local_dict_*   imported dictionary entries/indexes   (local; large, rebuilt per device)
local_token_cache part_id, ext_fingerprint, tokens(blob)                       (local)
```

**Term status** (compatible with Lute): `0` new/unknown, `1–5` learning stages, `98` ignored,
`99` well-known. `text_lc` uses the language's normalizer (§5.2). Multi-word terms have
`word_count > 1`.

### 4.3 Event log

`events(id, hlc, site_id, type, language, subject_type, subject_id, payload json)`

Append-only, never updated. It records what happened, so future modules (statistics, SRS,
"passive exposure" credit) can replay history that already exists. Initial types:

| type | payload |
|---|---|
| `term.status` | `{from, to}`; undoing "mark remaining new words as known" writes `{from: 99, to: 0}` for each word taken back (M12). "New" is what the reader shows as New: a word without a term or with status 0 (a dictionary form saved as a parent, a word from a pack). Undo returns each to that, except terms changed since |
| `terms.marked` | `{count, to, source: "sweep"\|"list", first}`: many words marked at once (§3.4). Only words that had a term or a card before get a `term.status` too. The batch has a time stamp for every 250 words, so that sync doesn't send it as one message; `first` is the first of them, and the event has the last |
| `terms.unmarked` | `{count, batch}`: that batch undone; `batch` is its last time stamp. Listeners in the app get these two events and only the `term.status` of words with a card |
| `terms.bulk`, `term.marked`, `term.unmarked`, `term.deleted` | bookkeeping for §9.10; not sent to listeners, and in `events.query` only when asked for by name |
| `term.lookup` | `{source: "popup"|"dict", dict_id}` |
| `part.read` | `{words_read, unknown_count, duration_ms}` |
| `media.listen` | `{part_id, seconds}` |
| `review`, `review.undo`, `review.state` | see §11.6 and §11.11 (M9) |
| `exposure` | `{concept_ids, part_id}` (M9, §11.6) |

Extensions may emit events namespaced by their id (`<ext-id>/<type>`). A numeric `ms` in the payload is the time an exercise took and counts in
Home's week; an event of type `<ext-id>/shadow` is one line shadowed (§3.2).

### 4.4 Change capture (for sync)

`_changes(tbl, row_id, col, value, hlc, site_id)` holds the latest clock per (table, row, column).
The write layer upserts here whenever it writes a synced column. Conflicts resolve
**per column, last-writer-wins** by `(hlc, site_id)`. So if one device changes a term's status
and another edits its translation at the same time, both edits survive.

**HLC:** 64-bit value: 48 bits of wall-clock ms + 16-bit logical counter; ties broken by
`site_id` (a random 128-bit id generated on first launch, stored in `local_settings`).

### 4.5 Renaming and deleting a work (M12)

`rename_work` writes `works.title`. `delete_work` tombstones **only the `works` row**; a part is live when its own row and its
work's row are, and every query that reads parts checks both. So a delete is one change that applies as a whole. It wins over
whatever another device did to the work meanwhile (a rename, a transcript, reading): those touch other columns or parts, and none of
them writes `works.deleted`. There is no undo; importing the source again makes a new work.

What merely came from a work stays: terms, cards, notes, reviews, events and recordings. A mined sentence card has its sentence in
its own fields and keeps its audio clip (§8.1), but no longer offers "Open in reader". A sentence from the example pool is
no longer shown once its work is gone; the card picks another. The row and its text stay in the database, as for every tombstone.

The confirmation (`work_deletion`) says which files go and how large they are. An item deleted from a pack is offered again when the pack
is opened, but unticked (`PlanItem.deleted`).

### 4.6 Reading positions (M12, migration `0011_reading_positions.sql`)

One synced row per work: the part, the UTF-16 offset in the part's text of the first word on screen (or of the cue being played), the
playback time in the part's file, whether the work is finished, and when. An offset means the same on every screen size. All columns
are written together with one clock, so **the latest reading wins as a whole**, including reading done on a device that was offline.

- **Saving** (`save_position`, `ui/src/lib/position.ts`): one second after the learner stops moving, every 15 seconds while they keep moving or
  playing, and at once when the reader closes, loses the focus or goes to the background. An unchanged place writes nothing, and a new one
  replaces the row's `_changes` entries, so the log doesn't grow. It is saved only after the learner has done something in the text or stayed 10
  seconds in a part they were not in before. So just opening a text on a device that is behind doesn't undo progress made elsewhere.
- **Opening** a part that holds the place scrolls there and sets the player to the time, paused. Any other part opens at its beginning, and the
  place moves there once the learner reads on. "Open in reader" on a card or in a tool (`openPart` with `start`) goes to that sentence and leaves
  the place alone.
- **Finishing** a part moves the place to the start of the next one; finishing the last part, or playing its recording to the end, marks the work
  finished. Scrolling to the end does not. A finished work opens at the beginning, and reading in it again makes it unfinished.
- **From another device while a text is open:** if the learner has not touched it yet, it follows; if the place is in another part, a
  message offers to go there. Such a change alone doesn't reload the open text (`sync.moved`, not `sync.tick`).
- A place in a part that a transcript replaced moves to the cue at the same playback time. A deleted work has no position.
- `reading_position` and `reading_positions` add the part's title and number and `progress`, the share of the work's words before the place.

## 5. Text pipeline

### 5.1 Flow
`import → work + parts → (tokenize → annotate) → render → user actions → terms/events`

### 5.2 Tokens
A tokenizer produces, per part, a list of sentences, each a list of tokens:

```ts
interface Token {
  i: number;            // index within part
  text: string;         // surface form
  isWord: boolean;      // false for punctuation/whitespace
  norm: string;         // normalized lookup form (lowercase, char substitutions)
  lemma?: string;       // base form, if the language provides `<lang>.lemma`
  start: number; end: number;   // UTF-16 offsets into part text (matches JS strings)
  ann: Record<string, unknown>; // annotations keyed by capability, e.g. "ja.reading": "かんじ"
}
```

### 5.3 Term matching
After tokenizing, the core matches **multi-word terms** greedily (longest match first) over
`norm` sequences, using a per-language trie of `terms.text_lc` where `word_count > 1`.
Languages without spaces (ja, zh) match on token sequences in the same way.
Results are cached in `local_token_cache`, keyed by part + a fingerprint of the active
extensions, so changing extensions invalidates the cache.

Morphological languages (Japanese, Korean) group morphemes into word tokens and key terms by
lemma: see §16.

### 5.4 Rendering
The reader renders each token as a span carrying status and annotation-driven **render
hints** (§6.5). Extensions never get direct DOM access to the reader.

## 6. Extension system

### 6.1 Kinds

| kind | Purpose | Example |
|---|---|---|
| `language` | Defines a language: tokenizer, normalization, base capabilities | `lang.es`, `lang.ja` |
| `addon` | Builds on capabilities; language-specific or universal | `ja.pitch-overlay`, `ko.hanja`, `grammar-colors` |
| `module` | A large feature with its own screens and tables | `srs`, `shadowing` |

All three kinds use the same manifest and API. First-party modules use only the public API,
so if the API can host the SRS module, it can host anything.

### 6.2 Manifest (`extension.json`)

```json
{
  "id": "ja.pitch-overlay",
  "name": "Pitch Accent Overlay",
  "version": "1.0.0",
  "kind": "addon",
  "apiVersion": "^1.0",
  "targets": ["ja"],
  "provides": ["ja.pitch-render"],
  "requires": ["ja.reading", "ja.pitch"],
  "optional": ["*.pos"],
  "runtime": { "type": "js", "entry": "main.js" },
  "platforms": ["windows", "macos", "linux", "android", "ios"],
  "permissions": ["net:www.example-dict.org", "audio"],
  "contributes": {
    "decorators": [{ "id": "pitch", "priority": 50 }],
    "panels": [],
    "commands": [],
    "lookupProviders": [],
    "importers": [],
    "exporters": [],
    "activities": [],
    "settings": { "$schema": "JSON Schema for this extension's settings" }
  }
}
```

- `targets`: language ids, or `"*"` for language-universal. `kind: "language"` uses `"language": "<id>"` instead.
- `platforms`: defaults to all platforms for non-native runtimes; required for `native`.
- JSON Schemas for manifests live in `schemas/` and are validated on install.

### 6.3 Capabilities

Capabilities are named data or services, `<scope>.<name>`. Scope is a language id, `core`, or
`*` in a `requires` (meaning "this capability for whatever language is active").

- Language extensions provide base capabilities: `<lang>.tokenize`, `<lang>.lemma`,
  `<lang>.reading`, `<lang>.pos`, `<lang>.pitch`, `<lang>.hanja`, …
- Add-ons `require` capabilities, not specific extensions. Any extension providing `ja.pitch`
  satisfies a pitch-accent overlay.
- The registry (`alst-ext`) builds a dependency graph per language, orders annotators
  topologically, and disables (with an explanation in the UI) extensions whose requirements
  aren't met.
- Exactly one provider per capability per language is active. If several are installed, the user picks.

### 6.4 Runtimes

| runtime | Where it runs | Platforms | Notes |
|---|---|---|---|
| `declarative` | Core interprets JSON | all | Simple languages need nothing else (see §6.7) |
| `js` | Dedicated Web Worker in the webview | all | Default for add-ons |
| `wasm` | Web Worker, loaded via a JS shim | all | **Rust compiles here.** Recommended for heavy extension logic |
| `native` | Dynamic library loaded by the core (C ABI) | desktop, Android | **Unsandboxed**, labelled as such in the UI. Not on iOS. A JS worker plus a library it calls (M11, §18.1) |

Why JS/WASM run in the webview rather than in a Rust-side WASM engine: iOS forbids JIT
outside WebKit, while the webview JIT-compiles WASM on every platform. Popular native
extensions can be **promoted into the core**, which makes them available on iOS too.

**Sandbox:** workers have no DOM access. The app's CSP sets `connect-src` to IPC only, so
network access goes through `alst.net.fetch`, which the core checks against the manifest's
`net:` permissions.

### 6.5 Extension points

| Point | Kinds | Contract |
|---|---|---|
| tokenizer | language | `text → Sentence[]`, or select a core engine declaratively. One per language |
| normalizer | language | `string → string` for `norm` / `text_lc` |
| annotator | language, addon | `(tokens) → per-token annotations` under capability keys it `provides` |
| decorator | addon | `(token, ann) → RenderHint[]` (declarative; see below) |
| lookupProvider | language, addon | `(token, context) → LookupResult[]` shown in the popup |
| panel | addon, module | sidebar/popup tab, rendered in a sandboxed `<iframe>` that talks to the host via `postMessage` |
| command | all | an action for the command palette or context menu |
| importer | addon, module | new source type → works + parts |
| exporter | addon, module | terms/sentences → file or external app (Anki TSV, AnkiConnect) |
| activity | module | a full screen of its own (SRS review, shadowing) |
| eventListener | all | subscribe to the event log (read-only) |

**Render hints** form a small fixed vocabulary that the reader knows how to draw:
`ruby{text}` (furigana/romanization above), `underline{style,color}`, `color{token: role}`,
`background{role}`, `badge{text}`, `pitchLine{pattern}`, `tooltip{text}`.
Colors are semantic *roles* (`noun`, `verb`, `particle`, `accent-high`, …) that themes map to
actual colors, so dark mode and accessibility stay consistent. Hints from several decorators
layer in `priority` order, and the user can reorder them.

### 6.6 Host API (v1, sketch)

Available to JS/WASM extensions as `alst.*`. Calls are async RPC via the UI to the core.

```
alst.core.tokenize(engine, text, opts)    // native tokenizer engines (regex, lindera-ja/ko/zh, char)
alst.dict.lookup(language, query, opts)   // installed dictionaries (Yomitan format)
alst.terms.get(ids|text) / .update(id, patch) / .search(q)
alst.concepts.get / .link(termId, conceptId)
alst.events.emit(type, payload) / .on(type, cb)
alst.storage.get/set/delete(key)          // synced, namespaced to the extension (ext_data)
alst.net.fetch(url, init)                 // only hosts allowed by the manifest
alst.media.play(hash, from, to) / .segment(...)   // audio control for shadowing etc.
alst.ui.toast / .openPanel / .openActivity
alst.settings.get()                       // validated against the manifest's settings schema
```

The API is semver-versioned. Breaking changes need a new major version; the host refuses
extensions whose `apiVersion` range it can't satisfy and explains why.

### 6.7 Declarative language example

```json
{
  "id": "lang.es", "name": "Spanish", "version": "1.0.0", "kind": "language",
  "language": "es", "apiVersion": "^1.0",
  "runtime": { "type": "declarative" },
  "provides": ["es.tokenize"],
  "declarative": {
    "tokenizer": { "engine": "regex", "wordChars": "a-zA-ZÀ-ÖØ-öø-ÿ'’-" },
    "sentenceEnd": ".!?…",
    "exceptions": ["Sr.", "Sra.", "EE.UU."],
    "charSubstitutions": { "’": "'" },
    "rtl": false,
    "formDescriptions": "form-descriptions.json",   // optional, §7
    "lookupUrls": [
      { "name": "WordReference", "url": "https://www.wordreference.com/es/en/translation.asp?spen=###" }
    ]
  }
}
```

A CJK language selects a core engine: `"tokenizer": { "engine": "lindera", "dict": "unidic" }`.

### 6.8 Distribution
v1: install from a local `.alext` file (a zip of the extension folder), plus first-party extensions
bundled with the app. A registry/catalogue is out of scope until later.

### 6.9 Extension host design (M3)

This section makes §6.1–6.8 concrete. Where they disagree, this section wins.

#### 6.9.1 Scope of M3
Implemented in M3: manifest loading and validation, registry, capability resolution, install/
uninstall of `.alext`, permissions, the worker runtime (`js` and `wasm`), and these extension
points: **annotator, decorator, panel, command, eventListener**, plus settings and storage.
Deferred to the milestone that first needs them: `tokenizer`/`normalizer` in JS (never so far;
core engines cover planned languages), `lookupProvider` (implemented in M5, §16.8), `importer`/`exporter` (the `importer` contract is fixed in §6.9.10 but not implemented; M8),
`activity` (M9/M11), `native` runtime (M11). The manifest schema accepts their declarations
now; the host ignores them with a logged notice.

#### 6.9.2 Packages, install and loading
- An extension is a folder: `extension.json` plus any files (JS, WASM, HTML, data, `LICENSE`).
  `.alext` = zip of that folder's contents (manifest at the zip root).
- Manifest additions to §6.2: `"license"` (SPDX id, required), `"description"`, `"author"`,
  `"main"` is replaced by `runtime.entry` (path relative to the folder). `targets` is required for
  add-ons and modules (explicit `"*"` for universal ones). Unknown permissions, unsafe paths and unknown
  settings-schema types are validation errors; unknown *fields* are ignored (forward compatibility).
- **Bundled** first-party extensions: `extensions/*` compiled into the app with `include_dir`
  (read-only; can be disabled, not uninstalled; a newer installed version overrides).
- **Installed** extensions: `<app-data>/extensions/<id>/` (one version per id).
- Install (`alst-ext::install`): read zip in memory → validate manifest → reject entries with
  absolute paths, `..`, backslashes, symlinks, or total size > 50 MB (checked against the declared sizes and
  again while reading) → show permission prompt in UI → extract to a temp dir → atomic rename. The UI calls
  `inspect_extension` (validates and returns the manifest summary, writes nothing) before `install_extension`. Uninstall deletes the folder; `extension_state`
  keeps the row with `enabled = 0` so settings survive a reinstall.
- Extension *files* do not sync in M6; `extension_state` does. A device that lacks an enabled
  extension shows it as "missing on this device" (M6 may sync `.alext` as media later).
- Files are served to the webview by a custom protocol `alstext://<id>/<path>`
  (`http://alstext.localhost/<id>/<path>` on Windows/Android), registered in `src-tauri`,
  reading through `alst-ext`. Responses carry `Access-Control-Allow-Origin: *` and correct MIME
  types (`application/wasm` for `.wasm`). HTML files (panels) also carry their own CSP header
  (`default-src 'none'`, scripts/styles/images only from `alstext:`, `connect-src 'none'`, `form-action 'none'`).

#### 6.9.3 Registry and capability resolution (`crates/alst-ext`, pure Rust)
Input: all manifests (bundled + installed), `extension_state` rows, provider choices
(setting `ext.providers.<lang>` = `{ capability: extensionId }`), the host's
`core.*` capability list, and the host API version.
Output, per language: `Resolved { active: [ext ids in run order], annotatorOrder,
decoratorOrder, disabled: [{ id, reason }], fingerprint }`.

Rules, in order:
1. Drop extensions that are disabled, not enabled for this language (`targets`/`languages`),
   not for this platform, or whose `apiVersion` range excludes the host's version.
2. Expand wildcards: `*.x` → `<lang>.x`.
3. For each capability with several providers, keep the user's choice, else the bundled one,
   else the first by id; the others are disabled with reason "another provider is selected".
4. Repeatedly drop extensions with an unmet `requires` (reason names the missing capability)
   until stable. `optional` never disables.
5. Order annotators topologically by provides→requires; a cycle disables every member
   (reason "dependency cycle: a → b → a"). Ties break by id, so order is deterministic.
6. Decorator order: user order (setting `ext.decoratorOrder.<lang>`), then `priority` desc, then id.
7. `fingerprint` = hash of (active ids, versions, settings). Used later by `local_token_cache`.

Clarifications: *Optional* capabilities order the graph when they can (an optional edge that would close a cycle is
ignored). A language extension runs first in `active`. The `native` runtime is disabled with a reason until M11.
`Resolved` also lists `providerChoices` (capabilities with several providers and the chosen one) for the picker.
Extensions that don't apply to the language, are disabled by the user, or are turned off for that language are
simply absent; only platform/API/provider/requirement/cycle problems appear in `disabled`.

Host capabilities in M3: `core.tokenize`, `core.dict`, `core.terms`, `core.events`, `core.storage`,
`core.net`, `core.ui`. Language extensions also implicitly provide `<lang>.tokenize`,
`<lang>.norm` and (if the engine supplies it) `<lang>.lemma`.

#### 6.9.4 Permissions
Declared in the manifest; shown at install/enable; enforced in Rust on every host call
(the UI host tags each call with the worker's extension id; extensions cannot set it).

| Permission | Grants |
|---|---|
| *(always)* | own settings, own `storage`, own events (`<id>/*`), `ui.toast`, the data passed to its hooks |
| `terms:read` | `alst.terms.get/search` |
| `terms:write` | `alst.terms.update` (status, translation, notes, …) — shown as a warning |
| `events:read` | `eventListener` for core events and `alst.events.query` |
| `dict:read` | `alst.dict.lookup` |
| `srs:read` | `alst.srs` queries: decks, cards, notes, next card, stats (M9, §11) |
| `srs:write` | `alst.srs` changes: answer, add/edit notes, decks, import/export — shown as a warning (M9) |
| `library:read` | `alst.library.works/part` (M11, §18.2) |
| `media:read` | decoded audio and contours of media files; transcribers (M11) |
| `microphone` | `alst.ui.record` and the extension's recordings — shown as a warning (M11, §18.4) |
| `net:<host>` | `alst.net.fetch` to that host; `net:*.example.org` covers subdomains; HTTPS only |

Limits: `storage` value ≤ 64 KB, ≤ 1,000 keys per extension (`storage.local` the same, counted separately; it lives in
`local_settings` under `ext:<id>:<key>`); `net.fetch` ≤ 10 MB response,
20 s timeout, no cookies, no redirects to non-permitted hosts.

#### 6.9.5 Runtime: workers and the RPC protocol
- One **Web Worker per active extension**, created lazily when a reader for one of its
  languages opens, kept alive while the app runs, terminated on disable/uninstall.
- Workers start from a bootstrap (`ui/src/lib/ext/worker-bootstrap.ts`) that
  installs the `alst` API object, then `import()`s the extension's `runtime.entry` from
  `alstext://`. The bootstrap is bundled inline and started from a `blob:` URL: a worker started from a
  same-origin script URL takes its CSP from that script's response, which for app assets has none, and
  (verified on macOS WebKit) could then reach the network with `fetch(url, {mode: "no-cors"})`; a blob
  worker inherits the page's CSP. `wasm` extensions ship a JS entry that instantiates their `.wasm` (see §6.9.8).
- Messages are JSON-RPC-like: `{ id, method, params }` → `{ id, result }` | `{ id, error: { code, message } }`.
  Host→extension methods: `activate`, `annotate`, `decorate`, `command`, `event`,
  `settingsChanged`, `panelMessage`. A worker serves one extension for all languages; each hook input carries
  `language` and `alst.extension.language` follows the latest call. Core events reach the UI as the Tauri event
  `alst:event` and are forwarded to running workers allowed to see them. Extension→host: the `alst.*` calls in §6.9.7.
- **Timeouts:** `activate` 5 s; `annotate`/`decorate` 2 s per part; `command` 30 s.
  A timeout or thrown error marks the extension *errored* for this run: the reader renders
  without it, a toast names it, and the Extensions screen shows the error. The worker is terminated.
- **CSP** (set in `tauri.conf.json`, replacing `null`): `default-src 'self'`;
  `script-src 'self' 'wasm-unsafe-eval' alstext: http://alstext.localhost`; `worker-src blob:`;
  `connect-src ipc: http://ipc.localhost alstext: http://alstext.localhost`;
  `frame-src alstext: http://alstext.localhost`; `img-src 'self' data: alstext: http://alstext.localhost`;
  `style-src 'self' 'unsafe-inline'`. Workers inherit it, so extensions cannot reach the
  network except via `alst.net.fetch`.
- **Verified in M3** (`ui/src/lib/ext/selftest.ts`, run inside the real webview): a worker cannot call
  Tauri commands directly. It has no `__TAURI_INTERNALS__`/invoke key; the IPC endpoint is reachable by
  `fetch` (it is in `connect-src`) but Tauri answers a request without the per-launch invoke key with an
  error and silently drops one with a wrong key, so no command runs. The key only exists in the main
  window; sandboxed panel iframes don't have it either. The same self-test shows that workers and panels
  cannot reach a loopback canary server over `fetch`, `no-cors` fetch, XHR, WebSocket, `import()`, images
  or form posts. Set `ALST_DATA_DIR` to a scratch folder and create a file named `selftest` in it to run it.
- The sandbox is defence in depth, not a guarantee: extensions are installed deliberately by
  the user, and the install prompt says what they can access.

#### 6.9.6 Reader pipeline with extensions
1. `get_part_view` (Rust) returns `tokens` (the §5.2 `Token[]`, flattened with sentence index)
   in addition to `units`; each `Unit` gains `tokenRange: [first, last]` (inclusive token indices).
2. UI host runs **annotators** in `annotatorOrder`, sequentially. Each receives
   `{ language, tokens }` with the annotations added so far and returns
   `{ [tokenIndex]: { [capability]: value } }`, containing only capabilities it `provides`
   (others are dropped with a dev-console warning). Results are merged into `tokens[i].ann`.
   Annotations are cached per part + fingerprint in memory for the session.
3. UI host runs **decorators** (in parallel) with `{ language, units, tokens }` and gets
   `{ [unitIndex]: RenderHint[] }`. Decorators re-run whenever unit statuses change (after a
   term save); annotators do not.
4. The reader merges hints (§6.9.6.1) and renders.

##### 6.9.6.1 Render hints (M3 set)

```ts
type Role = "noun"|"verb"|"adjective"|"adverb"|"particle"|"function"|"name"
          | "accent-high"|"accent-low"|"accent-drop"|"info"|"warn"|"c1"|"c2"|"c3"|"c4"|"c5"|"c6";
type RenderHint =
  | { kind: "ruby"; text: string }                       // above the unit
  | { kind: "color"; role: Role }                        // text colour
  | { kind: "underline"; role: Role; style?: "solid"|"dotted"|"wavy"|"double" }
  | { kind: "badge"; text: string; role?: Role }         // ≤ 4 chars, superscript
  | { kind: "tooltip"; text: string };                   // plain text
  // reserved, rendered from M5: { kind: "pitchLine"; pattern: ("H"|"L")[]; drop?: number }
```

- **Background is reserved for term status** (the core reader's main signal); decorators can't set it.
- Merge: for `ruby`, `color` and `underline`, the first decorator in `decoratorOrder` wins;
  `badge` and `tooltip` accumulate (badges max 2 shown, tooltips joined by line breaks).
- Roles map to CSS variables `--role-<name>` defined in light and dark themes in `app.css`.
- Unknown hint kinds are ignored (forward compatibility).

#### 6.9.7 Host API v1.0 (what M3 implements)
Defined once as TypeScript in `sdk/alstroemeria.d.ts` (MIT); this list is a summary.

```
alst.extension            { id, version, language }          // language of the current activation
alst.settings.get(): Promise<object>
alst.storage.get(key) / .set(key, value) / .delete(key) / .keys()                     // synced
alst.storage.local.get(key) / .set(key, value) / .delete(key) / .keys()               // this device only (M12)
alst.terms.get({ ids? , texts?, language }) / .search({ language, query, status? })   // terms:read
alst.terms.update(id, { status?, translation?, notes?, reading? })                    // terms:write
alst.events.emit(type, payload)                       // type is prefixed with the extension id
alst.events.query({ type?, since?, limit? })          // events:read
alst.dict.lookup(language, query)                     // dict:read
alst.net.fetch(url, { method?, headers?, body? }) → { status, headers, text }   // net:<host>
alst.ui.toast(message, { kind?: "info"|"error" })
alst.ui.openPanel(panelId)
alst.ui.openTerm(language, text)                      // opens the term editor in the reader
alst.ui.copyText(text)                                // clipboard, via the host
alst.reader.current() → { workId, partId, language } | null
alst.ui.openScreen(screenId, payload?)                // shows one of the extension's own screens over the app (M9)
alst.ui.pickFile(accept?) → { uploadId, name } | null // the host asks the user for a file and stages it (M9)
alst.ui.openPart(partId, start?)                      // opens a part in the reader (M9)
alst.srs.<method>(params)                             // srs:read / srs:write, see §11.11 (M9)
```

Extension module shape (the `runtime.entry` exports):

```ts
export function activate(ctx): void | Promise<void>;
export function annotate?(input: { language: string; tokens: Token[] }): Promise<Record<number, Record<string, unknown>>>;
export function decorate?(input: { language: string; units: Unit[]; tokens: Token[] }): Promise<Record<number, RenderHint[]>>;
export const commands?: Record<string, (args: unknown) => unknown>;
export function onEvent?(event: Event): void;
export function onSettingsChanged?(settings: object): void;
export function onPanelMessage?(panelId: string, msg: unknown): unknown;
```

**Decorators:** the `decorate` hook is only called for extensions with a `contributes.decorators` entry (it may
return no hints, and then serves as a "the reader's statuses changed" hook; `addon.density` does this).

**Panels:** `contributes.panels: [{ id, title, entry: "panel.html", placement: "sidebar" }]`. Where it goes: §8.5.
Rendered in `<iframe sandbox="allow-scripts">` from `alstext://`. The panel uses
`sdk/panel.js` (MIT) to `postMessage` to the host, which relays to the extension's worker
(`onPanelMessage`) or to permitted `alst.*` calls. On load the panel
posts `{type:"alst-ready"}` and the host answers `{type:"alst-theme", cssVariables}` so panels match light/dark
mode. That message arrives only after the page's scripts ran, so the shell also puts the app's theme (`ui/src/theme.css`)
at the top of every extension HTML page it serves, in a cascade layer that the page's own styles override; it also sets
`iframe { color-scheme: normal }`, because browsers paint a new frame opaque white when its colour scheme differs from its
page's. The host keeps the frame hidden until the page is ready (`alst-ready`, or `load` for a page without the SDK).
A small script the shell adds to the same pages posts `{type:"alst-size", height}`, the height of the page's content, whenever it changes;
the host uses it for screens shown inline (§11.1), and it needs no SDK.
Panel→host calls are `{type:"alst-call", id, method, params}` (`panel.message` goes to `onPanelMessage`,
anything else is a permitted `alst.*` call tagged with the panel's extension) answered by `{type:"alst-result", id,
result|error}`; the host also sends `{type:"alst-event", name:"refresh"}` when the reader's data changed. The host
identifies the iframe by `event.source` (its origin is opaque).

**Commands:** `contributes.commands: [{ id, title, context?: "reader"|"term"|"global" }]`;
shown in a command palette (Ctrl/Cmd+K) and, for `term`, in the term editor's menu.

**Settings:** `contributes.settings` is a JSON Schema object whose properties may be
`boolean`, `number`, `string` or `string` with `enum`. The Extensions screen renders a form
from it; values are stored in `extension_state.settings`.

#### 6.9.8 Writing extensions in Rust (WASM ABI v1)
To avoid toolchain dependencies (no `wasm-bindgen`), WASM modules use a tiny JSON-in-memory ABI:

- Exports: `memory`, `alst_alloc(len: u32) -> u32`, `alst_free(ptr: u32, len: u32)`, and for each
  hook `alst_<hook>(ptr: u32, len: u32) -> u64` where the input is UTF-8 JSON and the return
  packs `(out_ptr << 32) | out_len` of a UTF-8 JSON result the host frees.
- Hooks available: `annotate`, `decorate`, `command` (same JSON shapes as §6.9.7; `command` input is `{id, args}`).
  A packed result of `0` means "nothing". The host frees the input and the result with `alst_free`. There are no
  imports, so a module needs no JS glue beyond the shim; a trap (panic) marks the extension errored.
- Host API calls from WASM are not available in ABI v1; the JS shim can call `alst.*` and pass results in.
- `sdk/wasm-shim.js` (MIT) implements the JS side generically. It is vendored into the
  extension folder (the build script copies it for first-party extensions), and the entry is:
  `import { createWasmExtension } from "./wasm-shim.js";`
  `export default createWasmExtension(new URL("./ext.wasm", import.meta.url));`
- An entry may use named exports or a default-exported object with the same members (§6.9.7).
- Build: `cargo build --target wasm32-unknown-unknown --release`; a script
  (`npm run build:extensions`) copies the `.wasm` into the extension folder. Built `.wasm`
  files are git-ignored and produced before `tauri dev/build`.

#### 6.9.9 First-party examples shipped in M3 (MIT)
- **`es.morph-hints`** (Rust → WASM; annotator + decorator; targets `es`; no permissions):
  heuristically tags infinitives (-ar/-er/-ir), gerunds (-ando/-iendo), participles (-ado/-ido)
  and -mente adverbs; provides `es.morph`; decorates with `underline` role `verb`/`adverb`
  and a tooltip ("gerund"). Settings: which categories to show. Proves the WASM path.
- **`addon.density`** (JS; panel + command + eventListener; targets `*`; `events:read`, `terms:read`):
  sidebar panel showing the current part's unknown-word % and its 10 most frequent unknown
  words (click → opens the term editor); remembers per-language history from `part.read`
  events in `storage`; command "Copy unknown words" to the clipboard. Proves language-universal add-ons.

#### 6.9.10 Importers: extension point and the M4 decision

**Contract (reserved, not implemented).** A manifest may declare `contributes.importers: [{ id, title, accepts }]`, with `accepts`
one of `"url"`, `"text"` or `"file:<ext>[,<ext>]"`. The extension's `import(input)` command returns an **import bundle**
(`{ title, kind, author?, sourceUrl?, parts: [{ title?, text, timing? }], media?: [{ url | bytes, name }] }`), which the host
validates and writes through `alst-core::store` and the media store. An extension never writes the store, the media directory or
the file system itself, and its network use stays limited by its `net:` permissions.

**Decision for M4: the podcast RSS and YouTube importers are core features, not extensions.** Reasons:
1. YouTube needs to run a user-installed executable (`yt-dlp`). The permission model (§6.9.4) has no process-spawn permission and a
   worker can't spawn processes; adding one would be an unsandboxed escape hatch, which is what the `native` runtime (M11) is for.
2. Podcast import downloads large binaries (audio) into the media store; host API v1 has no streaming media write, and moving
   hundreds of MB through worker RPC is wasteful. Workers also have no XML parser (`DOMParser`), while the core already has one.
3. Both are small, first-party, and need to work on iOS later (RSS) without a native runtime.
They produce the same import-bundle data as the contract above (`alst-text::import::{rss, ytdlp, media}` return plain data; the
shell stores it), so promoting them into extensions later, or exposing the contract for third-party importers (M8 packs), changes
who produces the bundle, not what is stored. Until then the `importers` key is accepted in manifests and ignored with a notice.

## 7. Dictionaries

- **Yomitan format** (zip of `index.json` + `term_bank_*.json`, `term_meta_bank_*.json`,
  `kanji_bank_*.json`) is the primary import format. It covers JMdict, pitch accent and frequency
  data, and many Korean and Chinese dictionaries. Imported into `local_dict_*` tables with an
  index on headword and reading.
- **Order (M12):** the user orders dictionaries in Settings → Dictionaries; `lookup`, `lookup_scan` (between equal matches, and
  inside each match) and `meta` follow it. It is one list for all languages in the synced setting `dictionaries.order`:
  `[{source, title}]`, matched by `dictionaries` row id and title, then by title alone, so it also fits the same dictionary
  imported separately elsewhere or imported again. Each device derives `local_dict_dicts.position` (migration 0009) from it
  after a reorder, an import and a sync; dictionaries the list doesn't mention come last, in import order. Disabled
  dictionaries keep their place. Dictionaries at the same position go by `imported_at`.
- **Entries (M12, `alst-dict::entry`).** `local_dict_entries.glossary` is a JSON array with one string per sense. In structured
  content with a list marked `glosses` (the Wiktionary dictionaries), each list item and sub-item is a sense (an item that only introduces its sub-list labels them); any other
  glossary item is one sense as plain text. `data` (migration 0010) holds the rest: labels of the senses, and notes (grammar,
  etymology, examples, synonyms, antonyms), which the word window collapses. An entry made of `[dictionary form, [labels]]`
  items has no senses; `data` then has one line per form, tab-separated.
- **Dictionary forms (M12, `alst_dict::lookup_word`).** For a word, `open_term` returns its own `entries` and `forms`: the
  dictionary forms it can belong to, each with a description and its definitions. Dictionaries disagree, so one decides about
  the forms: the first in the user's order, but a bilingual one (`local_dict_dicts.target_language`) goes before a monolingual
  one, whose labels come from translated terms. Links that are no use (to the word itself, or to an idiom it stands in) are dropped
  first: a dictionary with no others leaves the forms to the next one, but still counts for whether the word is a dictionary form itself. Entries that only spell the link out in words are left out. Names that
  differ from the word only in capitals come last and don't count. A variant without a definition shows the definition of
  the word it is a variant of.
- **Parent (M12).** `proposedParent` is set when the word has exactly one dictionary form, isn't one itself, has no status or
  parent yet, and the language keys terms by surface. It shows as a parent the user can remove and is saved with the word.
  In all other cases the forms are offered as buttons and none is chosen. Each form keeps its own status (ADR 0001).
- **Saving a word (M12, `ui/src/lib/term-draft.ts`, `alst_srs::link::save_word`).** The word window sends only what the user changed since the
  word was loaded: a field that is absent and a parent that isn't named stay as they are, and other parent links are not written, so a value
  that a sync or an automatic card brought meanwhile survives. The proposed parent is sent as such and dropped if the word got a status or a
  parent in between. An open word is read again after `sync://applied` and after `alst:terms-changed` (an extension's host call wrote a term
  or a parent link; not emitted for the window's own saves). Edited fields and the one with the cursor keep their text; a newer value skipped
  because of the cursor appears when it leaves. What an unanswered save touched is sent again by the next one.
- **Form descriptions (M12, `alst_dict::FormTable`)** are the app's own wording ("third-person plural preterite of hablar"; beside the term itself without "of hablar"),
  made from the dictionary's labels as sets of tags. A table (JSON) lists `replace` (tag sets to rewrite: synonyms, noise,
  labels that can't be right), `together` (tags that can hold at once, so labels differing only in them merge), `attached`
  (pronouns by tags) and `wording`: per language code, the phrases for tag sets in the order they are said. The core has a
  general English table; a language extension ships its own as `declarative.formDescriptions`, a file path. Spanish keeps
  everything specific to it in `extensions/lang-es/form-descriptions.json`, including the rule that a one-word "present
  perfect" is the preterite. The wording is chosen per language in the synced setting `words.formWording.<language>`,
  default `en`.
- **Importing (M12).** Rows are read one at a time and written in transactions of about 50 ms each (`Pace`: the number of rows
  follows what the last one took), so a word can be opened and saved during an import. Commands the app calls while the user does something else
  are `#[tauri::command(async)]`: the others run on the window's thread, which must not wait for the store. Until it is complete the dictionary has `building = 1` and nothing uses it. A replaced or deleted one has `building = 2`: it is out of use
  at once and removed in the background, also in batches on a connection of its own. One import runs at a time (`BUILDING`); the lock order is
  `BUILDING`, then the store, so nothing holds the store while an import runs. `reconcile` clears what an interruption left. `local_dict_dicts.format` is the importer's version: at start, indexes with an older one are built again from the
  stored archive, and the old index serves until then (this needs its size in free space). Without an archive the app asks
  once per device to import the file again. A new index replaces the one of the same archive, and one of the same title and
  language that has no archive, and takes over its place and whether it is enabled.
- **URL lookups** (`###` placeholder) open in an embedded view or the system browser.
- Dictionary *configuration* syncs; dictionary *data* is imported per device. Data files can
  optionally sync as media.
- Licensing: JMdict/EDICT are CC-BY-SA, so show attribution in About. Yomitan's code is GPL-3.0:
  don't copy it into the core; write deinflection independently or ship it in a separately
  licensed extension.

## 8. Media and import

| Source | M | Handling |
|---|---|---|
| Plain text, paste | 2 | Split into parts by size or blank lines |
| EPUB | 2 | Chapters become parts; images go to media (images still skipped) |
| Web article (URL) | 2 | Fetched by core; readability extraction |
| Subtitles SRT/VTT, lyrics LRC | 4 | Cues become `parts.timing`; the reader highlights and seeks |
| Audio/video file + subtitles | 4 | File goes to media store; cue-synced reader |
| Podcast RSS | 4 | Core importer (§6.9.10); with a transcript in the feed; without one, imported audio-only and transcribed by a transcriber extension (M11, §18.3) |
| YouTube subtitles | 4 | Core importer, desktop only, via a `yt-dlp` binary the user installs; subtitles only |

### 8.1 Media store

Media files are content-addressed (`sha256`) and stored under `<app data>/media/ab/abcdef…` (no extension), so they are
deduplicated and sync-friendly. The synced `media` row (`id` = hash, `mime`, `size`, `original_name`) is written by
`alst-core::store`; `alst-core::media` only handles files. Parts reference a file by `parts.media_hash`; several parts
(the chunks of one long file) may share one.

- **Upload** is chunked (`media_upload_begin` / `media_upload_chunk` of 1 MiB / the finishing import command), into
  `media/tmp/` and hashed at the end, so memory stays bounded and Android's JSON-encoded binary bodies stay small per call.
  Every other file over 1 MiB (dictionary, EPUB, word list, extension) goes up the same way, and its command names it in
  `x-staged-id` instead of carrying it: a 22 MB dictionary in one body took 1.8 GB on a phone and stopped the page for 13 s.
  Half-finished uploads are deleted at startup. Downloads (podcast audio) stream into the same store, max 2 GiB per file.
- **Playback** uses the `alstmedia://` protocol (`http://alstmedia.localhost/<hash>` on Windows/Android) with `Range`
  support, and `media-src` in the CSP. A request is answered with at most 8 MiB, so a plain GET of a big file is still
  bounded. The UI builds URLs with `convertFileSrc(hash, "alstmedia")`. Files are read off the
  window's thread, which must not wait for the store.
- **Files of deleted works** (`released_media`): a file that a deleted work or replaced part had, and that no live part, dictionary,
  extension package, note, note media or extension data names, is deleted from this device: after a delete, after a sync and at start. Each device
  decides this for itself from the synced rows. The `media` row is **not** tombstoned, since another device may just have imported the
  same file. A sync never fetches a released file, so a device that hasn't cleaned up can't hand it back. Files written in the last 10 minutes are
  left for a later pass, because an import stores the file before the work. A file no part ever had is never touched.
- A media row whose file is absent on this device (future sync, §9) is reported to the reader as `present: false`.
- Accepted types: whatever the webview can play. The import accepts common audio/video extensions (mp3, m4a, aac, ogg, opus,
  wav, flac, mp4, m4v, webm, mov, mkv) and shows an error in the player when the platform can't decode the file.

### 8.2 `parts.timing`

```json
{ "v": 1, "cues": [ { "start": 1000, "end": 3500, "a": 0, "b": 15 } ] }
```

`start`/`end` are milliseconds from the start of the media file (absolute, so parts of a long file share one file).
`a`/`b` are the cue's range in the part text as **UTF-16 code units**, the same offsets as tokens and reader units.
The part text is the cues' text joined by `\n`; each cue is flattened to one line (markup, `{\an8}`, entities removed).
A parser (`alst-text::cues`) handles SRT, WebVTT (incl. `NOTE`/`STYLE`, settings, inline tags; optional removal of the repeated
lines of rolling auto-captions) and LRC (`ti`/`ar`/`offset` tags, several stamps per line, enhanced word tags dropped; a cue ends
where the next starts). Files are decoded as UTF-8/UTF-16 (BOM), else windows-1252. Files are split into parts of about 5000
characters at cue boundaries; part titles show the time range. A part without `timing` but with `media_hash` (a transcript with no
times) shows the player and plain text. The learner can correct the times (§8.6).

### 8.3 Cue-synced reader

When a part has timing, the reader shows a player (`<audio>` or `<video>`) and one row per cue. The current cue (the last one
that has started) is highlighted; a cue row's play button, or a click on its blank area, seeks to the cue and plays; clicking a
word still opens the term editor. Previous/next cue, playback speed, and **repeat sentence** (a cue is the unit; it loops until
turned off) are provided. Leaving or finishing a part logs `media.listen` (§4.3) with the seconds actually played.

### 8.4 Reader keyboard shortcuts

| Key | Action |
|---|---|
| ← / → | Previous / next word |
| Shift + ← / → | Grow the selection into a phrase; going back shrinks it |
| N / Shift+N | Next / previous new word |
| L / Shift+L | Next / previous word being learned (status 1–5) |
| 1–5, K, X | Set status, mark known, ignore |
| E | Edit the translation (Esc leaves the field and keeps the text) |
| Space | Play / pause; without audio it scrolls |
| Esc | Close the word window |
| ? | List the shortcuts (also the Shortcuts button, on wide windows) |

`ui/src/lib/reader-keys.ts` decides what a key means and which word is next, as pure functions; `Reader.svelte` carries it out.

- Nothing happens in a field (except Esc), while anything with `role="dialog"` or a native `<dialog>` is open, in full screen, or with
  Cmd, Ctrl or Alt. New dialogs need one of the two. A handler that uses a key itself calls `preventDefault`. A focused button keeps
  Space and Enter; a player or slider reached with Tab also keeps the arrows.
- With no word open, a step starts at the word that was open last if it is on screen, otherwise at the first word on screen (going
  back: the last one). Steps stop at both ends of the part and say so.
- A saved phrase is one step. A phrase grows only within its sentence, because the reader doesn't recognise one across sentences (§5.3).
- A status key is the same as its button. Saves run one after another, and opening a word waits for them; a key pressed before a word is
  loaded saves that word, with the proposed parent (§7). Moving on discards unsaved typing, as a click on another word does.
- While an arrow is held, a word is looked up, and `term.lookup` logged, only if the selection rests on it.
- Extensions cannot register keys; their commands are in the palette (§6.9.7).

### 8.5 The word window (M12)

Docked along the bottom of the window (`aside.editor` in `Reader.svelte`, content in `TermEditor.svelte` and `Senses.svelte`), right of
a sidebar menu. Three columns that scroll separately: the word, its dictionary form and parent, and lookup sections of extensions (§16.8) |
status, translation, Save and term actions, notes, web lookups | senses, with the first dictionary open and grammar, etymology and
the other dictionaries collapsed. At 760 px or narrower it is a sheet of one column.

- **Nothing moves.** Its height (`--word-h`) depends on the window only, not on the word, and the text keeps its width. What
  a word needs from the core appears at once when loaded, below what is already there; lookup sections come last in their column.
- **The word stays in sight.** After a click the text scrolls only if the window, menu or player covers the word, and just far enough. While
  the window is open the page has that much more room at its end; closing keeps the room if the text would jump otherwise. `readable()`
  says what part of the window shows text; the sentence being played is kept inside it too.
- **On-screen keyboard.** Where it covers the page instead of shortening it (`on-screen-keyboard.ts`), the sheet sits on top of it and
  gets lower; the field and the word are brought into view again. Android also moves the page up to show the field, a moment later.
- **Back** closes the sheet first on a phone (§3.1), as it does a dialog.
- **Header.** One strip: back, title with part and author below, extension panels, "3 of 24" between arrows (it opens the list of parts, §3.3) and
  a "…" menu (panels, commands, shortcuts). It scrolls away with the text. Below 900 px the panels are only in the menu, at 370 px or
  narrower the arrows go.
- **Player.** It stays at the top. Audio has its buttons beside it, a video too. A video gets no taller than leaves some lines of text above the window;
  with a player the sheet is lower. At 760 px or narrower the app's own small controls (play, position, sentence, repeat, speed) replace the
  browser's audio player, and a sentence's buttons share a line above it.
- **Extension panels** stand to the right of the text, above the window's place, so a word opens without changing them. Under 900 px a
  panel takes the word window's place: the one opened last is in front, and closing it shows the other.
- **Long parts.** The text is `$state.raw`, and the selection is marked on its own elements by an effect, so opening a word costs the same
  few milliseconds in any part.

### 8.6 Correcting the times (M12)

When text and audio don't match, the learner turns on **Fix timing** (beside the player; on a phone on the line being played; also in the "…"
menu). Every line then has a "Starts now" button, and the text doesn't scroll after the audio, because the line heard is not the one
marked. The moment counts when the button goes down, playing or paused; playback goes on from where it is.
Code: `alst-core::timing` (`Store::start_cue_at`, `undo_timing`), commands of the same names.

- **What moves.** The line starts at the moment; it and every later line of the same file *in the same work* move by the same amount, in later parts
  too. Earlier lines stay, but nothing overlaps: the line before ends by that moment, and earlier lines that would start after it get
  `start = end =` that moment (a transcript with an advertisement that the audio doesn't have). Such a line has **no time of its own**:
  previous, next and repeat pass it, and it gives no clip to a card. No time is negative. A part title that is the part's time range follows.
- **Two devices.** The corrected times are written into `parts.timing`, for *every* part of the file, also those that stay the same, with their `idx`,
  title, text, word count and `media_hash`, all with one clock. So of two corrections made apart the later one wins in all parts, instead of a
  file that is moved one way in some parts and another way in the rest; the earlier one is lost and has to be made again. Adding up both was
  rejected: the same fault corrected on the phone and on the computer would move the text twice. Writing the text too keeps times and text of one transcript
  together when the other device has transcribed the file again (§18.3). `deleted` is not written, so replaced parts stay gone.
- **Undo** goes back step by step (the last 20, until the app closes) on the device that made the change, and only while the times are exactly as
  that change left them. After a sync brought other times, or a new transcript, it is refused and no longer offered. An undo is an
  ordinary write, so it syncs.
- A press while the reader shows times that a sync has just replaced is refused (`seen_start`).
- **Other data.** Cards keep the clip they were made with, and shadowing recordings stay with their line (`source.cue.a`). A concept card's example
  sentences (§11) read the times when shown, so they follow. The reading place keeps its moment in the file. Another transcript replaces
  the corrected times. An imported pack item is not updated by a later version of its pack (§10), so nothing overwrites them there.

## 9. LAN sync (M6)

Paired devices on the same network exchange changes directly. There is no server and no account.
All devices that a user pairs are trusted equally; pairing is the only security decision.

Code layout: `crates/alst-sync` (new, pure Rust, no Tauri) owns discovery, transport, pairing and the
protocol. Everything that reads or writes synced tables stays in `alst-core::store` (§4.1); `alst-sync`
calls the store API below and never runs SQL on synced tables itself. `src-tauri` only starts the
service, forwards UI commands and emits events.

### 9.1 Identity of rows (deterministic ids)

Rows that have a natural key get an id derived from it, so two devices that create "the same" row
offline produce the same id and merge column by column instead of duplicating:

| table | id derived from |
|---|---|
| `terms` | `language`, `text_lc` |
| `concepts` | `language`, `kind`, `key` |
| `term_parents` | `term_id`, `parent_id` |
| `ext_data` | `extension_id`, `key` |
| `settings`, `extension_state`, `extension_packages` | already the natural key |
| `media` | already the sha256 |
| `dictionaries` | sha256 of the archive (the `media_hash`) |

Derived id = UUIDv8 built from the first 16 bytes of `sha256(table || 0x00 || k1 || 0x00 || k2 …)`,
formatted like other UUIDs. `works`, `parts` and `events` keep random UUIDv7 ids: two imports of the same
article are two works (the user can delete one).

Creating a row whose derived id exists as a tombstone revives it: `deleted` is set to 0 and the new
column values are written with fresh clocks.

**Re-key step (one-time, Rust, runs before any sync):** rows created before M6 have UUIDv7 ids. On first
start of an M6 build the store rewrites them to derived ids in one transaction: the row, its `_changes`
entries (`row_id`), referencing columns and their `_changes.value` (`terms.concept_id`,
`term_parents.term_id`/`parent_id`) and `events.subject_id`. If two local rows map to the same id (a deleted
and a re-created term), keep the one that is not deleted (or else the newer `created_at`) and drop the
other's row and `_changes`. Done when `local_settings.rekey_v1 = 1`. Because no device has synced yet,
every device re-keys independently and the results agree.

### 9.2 Store API for sync (`alst-core::store`)

New migration `0005_sync.sql`:

```
local_sync_clock  site_id PRIMARY KEY, hlc     -- highest HLC seen from each site (the vector)
local_sync_pending tbl, row_id, PRIMARY KEY(tbl, row_id)  -- received rows not yet complete
local_peers       + public_key, addr, port, media_policy(json), paired_at   (ALTER TABLE ADD COLUMN)
local_dict_dicts  + source_id TEXT              -- dictionaries.id this index was built from
dictionaries      id, created_at, deleted, title, revision, language, media_hash, enabled   (synced)
extension_packages id(=extension id), created_at, deleted, version, media_hash        (synced)
```

`local_sync_clock` is updated in the same transaction as every local write (own site) and every applied
batch (remote sites). It is never derived from `_changes`, because superseded entries are gone from there.

| fn | does |
|---|---|
| `vector()` | `local_sync_clock` as a map site → hlc |
| `changes_since(vector, max_rows)` | `_changes` entries with `hlc > vector[site]` (missing site = 0), ordered by `(hlc, site_id, tbl, row_id, col)`. A batch never splits entries that share one `(site_id, hlc)`; it may exceed `max_rows` to finish that group. |
| `events_since(vector, max_rows)` | same rule for `events` |
| `next_batch(cursor, max_rows)` | what a session sends: `changes_since` and `events_since` cut at the **same** `(hlc, site)` key (the earlier of the two streams' last keys), so a peer that has applied a batch has everything at or below that key from both streams. Sending the streams separately would let the vector skip an event whose change batch arrived first. The cursor advances by what was sent. |
| `apply(batch)` | one transaction: for each entry, upsert into `_changes` if `(hlc, site)` beats the stored one; insert events whose id is new; advance `local_sync_clock`; `hlc.recv(max hlc)`; then **materialize** every touched row (below). Returns the set of touched tables. |

**Materialize:** `_changes` is the source of truth; tables are rebuilt from it (for `status` and `deleted` of terms, with the events: §9.10). For a touched row: if it
exists, `UPDATE` the columns whose winning value changed; if not, `INSERT` it when every `NOT NULL`
column without a default has an entry, otherwise add it to `local_sync_pending` and retry at the end of
every later `apply`. Foreign keys are switched off for the duration of `apply` (not just deferred): a link may arrive in an
earlier batch than a term whose columns were last edited later, so a deferred check could fail at commit.
References converge by the end of a session. Unknown tables or columns are an error (schema versions already match, §9.5).

### 9.3 Transport and pairing

- **Identity:** each device has an X25519 static key pair, generated on first start and kept in
  `local_settings` (never synced). Its public key, shown as a fingerprint, is the device's identity.
- **Transport:** TCP with the Noise protocol (`snow` crate): `Noise_XX_25519_ChaChaPoly_BLAKE2s`, and
  `Noise_XXpsk3_…` for QR pairing. Frames are a u16 length plus one Noise message (≤ 65,535 bytes).
  Application messages are JSON for control and raw bytes for media chunks, each with a type byte and a
  u32 length, split across frames as needed. Blocking `std::net` with a thread per connection; no async
  runtime.
- **Normal connections:** XX handshake; no session unless the remote static key is in `local_peers`. A device that isn't gets the
  refusal `not_paired` and no name (§9.8).
- **Discovery:** mDNS (`mdns-sd`), service `_alstroemeria._tcp`, TXT `site`, `name`, `fp` (first 8 bytes
  of the public key, hex), `schema`, `pair=1` while in pairing mode. Each device listens on a random port
  and also remembers the last address of each peer, so a sync can try the remembered address when mDNS
  fails. Android needs a `WifiManager.MulticastLock` and `CHANGE_WIFI_MULTICAST_STATE` (thin Kotlin in
  the Android shell). Manual "address:port" entry is the fallback everywhere.
- **Pairing by code (works everywhere):** A taps "Pair new device" and enters pairing mode for 2 minutes
  (accepts unknown keys, advertises `pair=1`). B lists devices in pairing mode and picks A. XX handshake;
  both screens show the same 6-digit code derived from the handshake hash; the user taps "Codes match"
  on both. Each side then stores the other in `local_peers`. A mismatch or a timeout pins nothing.
- **Pairing by QR (phone camera):** A's pairing screen also shows a QR code with
  `{v:1, name, addrs, port, pk, secret}` (`secret` = 16 random bytes, valid for that pairing session).
  B scans it (Tauri barcode-scanner plugin, Android only), connects with `XXpsk3` using `secret` as the
  PSK and checks that A's static key equals `pk`. Success proves both sides, so no code comparison.
- **Unpairing** removes the peer from `local_peers` on this device only.

### 9.4 Sync session

One connection syncs both directions. Either side may start it.

One direction at a time (the initiator sends first, then the responder; each batch is acked), so neither
side can block on a full pipe. `hlc_now` is the later of the device's HLC and its wall clock.

1. Both send `hello {protocol: 1, site_id, name, schema_version, hlc_now, vector}`.
   Refuse (and tell the user which device to update) if `protocol` or `schema_version` differs. Refuse if
   `|hlc_now − own clock|` is over one hour. Refusals and other failures: §9.8.
2. Each side streams `next_batch` batches (changes and events together, ≈ 500 rows each);
   the receiver `apply`s each batch and acks it. An interrupted session loses at most the unacked batch;
   the next session resumes from the vector.
3. Each side sends `done`. The UI gets `sync://applied {tables}` and refreshes what it shows.
4. Asset exchange (§9.6), then the connection closes. `local_peers.last_seen` and `last_vector` are updated.

**When:** on start, when a paired peer appears on mDNS, 30 s after the last local write (debounced) while a
peer is reachable, on "Sync now", and every 10 minutes while the app is open. Only one session per peer
at a time. Android syncs only while the app is in the foreground.

### 9.5 Correctness (what the tests prove)

Property tests (`proptest`) on in-memory stores over an in-memory transport: N = 3–4 devices perform
random writes (create, edit, delete, revive, the same natural key created on several devices) interleaved
with random pairwise sessions, some cut off mid-batch. After a final round of full syncs, every device has
identical synced tables, identical `_changes` and identical `events`. Also: syncing twice changes nothing,
and the order of sessions does not matter. `bulk_convergence.rs` does the same for §9.10 and checks each word's status against the events.

### 9.6 Assets: media, dictionaries, extension packages

The `media` table syncs as metadata. Files move after the row sync:
`have {hashes}` / `want {hashes}`, then chunked transfer; the receiver checks the sha256 before
storing (§8.1).

- **Media policy** (per peer device, in `local_peers.media_policy`, set on the receiving device):
  `{audio: bool, video: bool, images: bool, max_mb: int}`. Defaults: desktop all true, no limit;
  Android `audio: true, video: false, images: true, max_mb: 500`.
- **On demand:** opening a part whose media is missing shows "On <device>, not downloaded" with
  "Download now", which fetches it from any reachable peer regardless of policy.
- **Dictionaries:** from M6 a dictionary import also stores the archive in the media store and writes a
  synced `dictionaries` row. A device that sees a `dictionaries` row with no matching `local_dict_dicts`
  row (by `source_id`) fetches the archive and imports it in the background; a tombstone removes the
  local index. Dictionary and extension archives are always transferred, whatever the media policy.
  Dictionaries imported before M6 have no stored archive; their row in Settings says "re-import to share
  with other devices".
- **Extension packages:** installing a `.alext` also stores it as media and writes `extension_packages`.
  A peer installs (or upgrades) it when the file arrives; its permissions count as approved because the
  user approved them on the first device. Uninstall is a tombstone. Bundled first-party extensions are
  not packaged.

### 9.7 UI

- **Settings → Devices:** this device's name (editable, stored in `local_settings`) and fingerprint;
  "Pair new device"; the paired list with status (online or away, last synced, and what is wrong if anything), "Sync now", media policy and
  "Remove".
- A small sync indicator in the menu: idle, syncing, error (tap for Devices, where the message is). There are no pop-ups about syncing.
- Pairing screens as in §9.3.

Out of scope for M6: sync over the internet or relays, end-to-end encrypted backups, syncing between
different users, per-table sync choices, background sync on Android, iOS (M10).

### 9.8 When a sync fails (M12, `alst_sync::failure`)

`Failure` lists the reasons a session can fail, seen from this device. `Failure::message` holds all wording: one sentence with what
happened and what to do. Logs get `Failure::code`, never device names or addresses.

- **Refusals:** the side that refuses sends `refuse {reason, code}`; `code` (`Refusal`) speaks of the sender as "I" and the receiver as "you", so
  each side names the right device to update. `reason` is a sentence for versions up to 0.2.0, which send only that; theirs are recognised by
  their text. An unknown code counts as `failed`. A device that can't store what it receives also says so (`disk_full`, `failed`).
- **Retries:** a failure that may pass (connection broken, both called at once, unclear answer) is tried again after 5, 20 and 60 s by the
  trigger loop, only by the device that called. Then it is shown. After that the usual occasions (§9.4) go on without extra tries until a
  sync works, the device was away in between, or the user presses "Sync now". `Tracker` decides this, given the time; it starts nothing itself.
- **At once:** what trying again can't help: versions, clocks, pairing removed there, full disk, local network not allowed.
- **Quiet:** a device that is away (asleep, other network, app closed) is no error. Devices shows "Away" and "Last synced …". Only after "Sync
  now" does it say what to check, until the next automatic attempt.
- **Clearing:** a sync that works, started by either side, clears the message; so does removing the device.
- **Local network permission:** "permission denied" from the system counts as blocked. macOS answers "no route to host", as it does for a
  sleeping device; then an empty packet to the mDNS group, which needs nobody to be there, tells the two apart. Android's state also shows as
  a notice in Devices.
- "Sync now" (`sync_now`) returns when the sync is over, with one answer per device.

### 9.10 Words marked in bulk (M12, `alst_core::bulk`)

A sweep, a list and "mark the rest known" mean the words that were New on the device that did it. The column clocks alone would let
them beat an earlier status that another device had not synced yet, and undo would delete the word there. So:

- **What is recorded:** each time stamp of a bulk write, marking or undoing, has a `terms.bulk` event `{undo, seen}`; `seen` is the device's vector
  (§9.2). A later clock alone doesn't show that a write was seen. Every word has an event at that stamp too: `term.status` or, for words that had no term
  or card, `term.marked {to}` / `term.unmarked`. `term.deleted` notes a term deleted by itself.
- **What a word's status is** when its winning `status` clock belongs to a bulk write: the newest mark that stands, else the newest `term.status` given to the
  word itself, else New. A mark stands unless its device took it back, a status was given to the word after it, or the word had a status (not New) that the marking
  device hadn't seen.
- **Deleted by an undo:** the word stays if it has a status by that rule, or if anyone wrote something else to it or to its parent links that the
  undoing device hadn't seen.
- **Status 0 written only because a new row needs one** (a translation, a parent, a word from a pack) doesn't take away a status either.
- `apply` works this out for the terms a batch touches and changes only the row, never `_changes`, and writes nothing that syncs. The result
  follows from the synced data alone, so devices agree in any order and nothing goes back and forth.
- **Hard cases:** a status given after the batch without knowing of it stays (newest clock), as does any later change by hand. A word marked Known by
  hand elsewhere stays Known when the batch is undone. After two sweeps, undoing one leaves the words of the other. A word put back to New by hand is New, so a
  sweep that didn't know of that marks it. Two statuses given by hand: the newest wins, as before.
- **Undo** follows the same rule on its own device: words that have a status without the batch are left alone, those with other content become New,
  the rest are tombstoned.
- **Cards:** after a session, in `linked` mode, each device releases cards suspended by status whose word has a form at 1–5 (`concept::release_learned`).
- Batches from before this rule have no `terms.bulk`; they go by the clocks.

## 10. Content packs (`.alpack`, M8)

A content pack is a curated, topic-based reading/listening list for one language ("Spanish:
automotive vocabulary, B1"). Packs are made by people or by Claude with the `build-pack` skill
(§10.6), shared as files, and imported with a review screen. A pack mostly **references** sources;
the app fetches them with its own importers, so packs stay small and don't redistribute
copyrighted text.

### 10.1 File format

`.alpack` = a zip with `manifest.json` at the root and an optional `items/` folder. Schema:
`schemas/pack.schema.json` (JSON Schema 2020-12; the app and the skill validate against it).

```json
{
  "format": "alstroemeria-pack",
  "formatVersion": 1,
  "id": "0193…-uuid",
  "title": "Spanish: automotive vocabulary",
  "language": "es",
  "topic": "automotive",
  "level": "B1",
  "description": "…",
  "createdBy": "human | agent:claude",
  "createdAt": "2026-10-28T00:00:00Z",
  "items": [
    { "id": "a1", "kind": "article", "title": "…", "tags": ["engine"],
      "source": { "url": "https://…", "license": "unknown", "attribution": "El País" },
      "content": { "mode": "fetch", "strategy": "article" },
      "estimate": { "words": 900 } },
    { "id": "p1", "kind": "podcast", "title": "…",
      "source": { "url": "https://feed.example/rss", "license": "unknown", "attribution": "…" },
      "content": { "mode": "fetch", "strategy": "rss-episode", "guid": "…" },
      "estimate": { "minutes": 24, "transcript": true } },
    { "id": "t1", "kind": "text", "title": "…",
      "source": { "url": "https://…", "license": "CC-BY-SA-4.0", "attribution": "Wikipedia contributors" },
      "content": { "mode": "embedded", "path": "items/t1.md" } }
  ],
  "vocab": [ { "text": "bujía", "translation": "spark plug", "reading": "", "notes": "" } ]
}
```

- `id`: a UUID chosen when the pack is created; a new version of the same pack keeps it.
  `items[].id` is unique within the pack and stable across versions.
- `kind`: `article | podcast | video | book | text | subtitle | lyrics` (the work kinds of §4.2).
- `estimate` is optional and only informs the review screen.
- Unknown fields are ignored; an unknown `formatVersion` major is refused.

### 10.2 Content modes and strategies

| mode / strategy | input fields | importer it uses | platforms |
|---|---|---|---|
| `fetch` / `article` | `source.url` | readability extraction (§8) | all |
| `fetch` / `rss-episode` | `source.url` = feed, `guid` | podcast importer: audio + transcript | all |
| `fetch` / `youtube-subs` | `source.url` | yt-dlp subtitles (§8) | desktop with yt-dlp |
| `fetch` / `direct` | `source.url`, optional `transcriptUrl` | by file type: `.epub`, `.txt`/`.md`, `.srt`/`.vtt`/`.lrc`, audio/video (+ transcript) | all |
| `embedded` | `path` (inside `items/`), optional `mediaPath`, optional `timingPath` | same file-type importers, from the zip | all |

- **Embedded content** is only for openly licensed or user-owned material: `source.license` must be
  an SPDX id from an allowlist (CC0-1.0, CC-BY-4.0, CC-BY-SA-4.0, PD (public domain), or `own`). The
  import review shows other values with a warning and leaves the item unchecked.
- An item the current device can't import (e.g. `youtube-subs` on Android, or yt-dlp missing) is shown
  as "Import on a desktop; it will sync here" (§9) and stays unchecked.
- Markdown in embedded text is imported as plain text: headings and paragraphs become paragraphs,
  everything else (links, images, HTML) is dropped.

### 10.3 Import (`crates/alst-pack`)

New crate `alst-pack` (no Tauri) owns: reading and validating a pack (zip safety as for `.alext`,
§6.9.2: no absolute paths, `..`, symlinks; zip ≤ 200 MB; manifest ≤ 1 MB; ≤ 200 items; ≤ 2,000 vocab
entries; URLs must be `http`/`https`), planning, and running the import. The fetch-and-store
orchestration that M4 left in `src-tauri/src/media.rs` (podcast episode, YouTube, media file) moves
into crate code that both the existing import commands and the pack importer call, so there is one
path per source type.

1. **Open:** parse and validate; return a plan: pack metadata, each item with what will happen
   (`ready`, `needs-desktop`, `already-imported`, `license-warning`), and vocab counts (new / would fill an
   empty translation / already has a translation).
2. **Review screen** (UI): pack title, description, language, level, `createdBy`; item list with kind,
   title, source domain, licence, estimate and a checkbox; "Add seed vocabulary" toggle. Nothing is
   fetched before the user confirms.
3. **Run:** items import one at a time in the background with per-item progress, cancel, and a final list
   of failures with "Retry". A failed item does not stop the rest.
4. **Store:** works are written through `alst-core::store` with `pack_id` = pack id and
   `pack_item` = item id (new column). Re-importing a pack skips items that already have a work with that
   `(pack_id, pack_item)` (including on other devices, after sync), so a new pack version adds only its
   new items.
5. **Seed vocab:** for each entry, a term with status 0 is created if missing (derived id, §9.1);
   an existing term only gets `translation`/`reading`/`notes` filled where they are empty. Never
   changes a status. Multi-word entries get `word_count` from the language's tokenizer.

Migration `0006_packs.sql`: synced table `packs (id, created_at, deleted, title, language, topic, level,
description, created_by, version_at, manifest json)` and `works.pack_item TEXT`. The library can filter
by pack and shows a pack's description and attributions.

Packs open from the Library (Add → Pack, file picker), from a dropped file, and on desktop as the
`.alpack` file association.

### 10.4 Attribution

Each work keeps `source_url`, `source_license` and the attribution (in `works.settings.attribution`).
The reader shows it at the end of the last part, and the pack view lists all attributions.

### 10.5 Out of scope for M8

Exporting a library as a pack, a pack catalogue or store, sharing a pack over LAN sync (its works sync
anyway), packs for SRS cards (M9), and third-party importer extensions (§6.9.10 stays reserved).

### 10.6 The `build-pack` skill (Claude Code)

`.claude/skills/build-pack/SKILL.md` plus scripts in `scripts/pack/`. Goal: a good pack with little model
reading, because credits are shared. The model chooses sources and writes metadata; scripts do the
fetching and only return short summaries.

- **Input:** language, topic, level, optional item counts per kind (defaults: 8 articles, 4 podcast
  episodes, 3 videos, 0–2 texts; hard cap 25 items) and an optional seed-vocab size (default 40).
- **Tools for the model:** web search to find candidates; then scripts:
  - `probe` — runs the app's own article extractor (`cargo run -p alst-pack --example probe -- <url>`)
    and prints JSON `{title, words, excerpt (first 300 chars), ok, error}`. Only this summary reaches the model.
  - `rss` — lists a feed's latest episodes as `{guid, title, minutes, hasTranscript}` (cap 20).
  - `yt` — checks that a video has subtitles in the language (`yt-dlp --list-subs`), prints
    `{title, minutes, subs: manual|auto|none}`.
  - `build` — writes the manifest from a small YAML/JSON draft, validates it against the schema, zips the
    `.alpack`, and prints the item count and size.
- **Rules in the skill:** prefer sources with real text for the level; podcasts only with transcripts,
  videos only with manual subtitles (auto only if nothing else); never embed copyrighted text (fetch mode);
  embedded only with an allowlisted licence; no lyrics unless openly licensed; check every URL with a
  script before including it; stop at the caps. Seed vocab comes from topic knowledge plus the probes'
  excerpts, not from reading full pages.
- **Output:** `packs/<language>-<topic-slug>.alpack` (the `packs/` folder is gitignored) and a short summary
  table of items.

### 10.7 Implementation notes (M8)

- **Code:** `alst-pack::manifest` (parse and validate; `schemas/pack.schema.json` documents the same rules, the Rust code is
  the authority), `pack` (zip safety), `plan`, `run`, `sources` (the shared fetch-and-store path: article, podcast episode,
  YouTube, media file with cues or text, file by type). The Tauri shell's `import_media_file`, `podcast_import` and
  `import_youtube` call `sources`; `store_import` goes through `Env::store_text`.
- A work's `kind` comes from the importer (`article`, `audio`, `video`, `subtitle`, `lyrics`, `text`, `epub`), not from the pack item's
  `kind`, which is only a category for the review screen. The item's `title` replaces the importer's title.
- `direct` and embedded `path` choose the importer by extension: `.epub`, `.md`/`.markdown`, `.txt`, `.srt`/`.vtt`/`.lrc` (text-only
  work without media), and audio/video by extension, which then needs `transcriptUrl` (or, embedded, `mediaPath` plus a cue file
  as `timingPath`, or as `path` itself, else the plain text of `path`). An address without a known extension is refused.
- `works` gets `pack_item`; `pack_id`, `source_license` and `settings.attribution` are written with the work
  (`Store::create_work_in_pack`). `packs.manifest` keeps the manifest JSON of the newest imported version.
- Language data missing (`langdata:<id>`) stops a run instead of failing every item.
- Cancelling takes effect before the next item; a download in progress finishes first.
- The desktop file association passes the path to the UI (`alst:open-pack`, or `take_pending_pack` when the UI was not ready).
  On Android a pack is opened with the file picker; the file is uploaded in chunks and staged like other uploads.
- `scripts/pack/{probe,rss,yt,build}.mjs`; `probe`, `rss` and `build` call `cargo run -p alst-pack --example probe`.

## 11. Anki and the SRS module

**Since M2:** terms and sentences export to Anki-importable TSV; desktop has an AnkiConnect exporter.
Both stay.

**M9:** a built-in spaced-repetition system (SRS) that can replace Anki: FSRS scheduling, Anki deck
import and export, sentence mining from the reader, and concept-linked cards with rotating example
sentences. User decisions (M9): card creation is a setting (opt-in, the default, or automatic);
sentence mining is supported; word status and reviews are linked by default with a "reviews update
status only" option; app-made vocabulary cards default to concept cards with rotating sentences.

### 11.1 Split between core and module

- **Core (`crates/alst-srs`, no Tauri):** data, the FSRS scheduler, scheduling policies, the Anki
  template renderer, `.apkg` import and export, the example pool. Core, because review history must
  stay consistent under sync (§11.6) and imports handle large SQLite files.
- **Host API `alst.srs.*`** exposes it to extensions (permissions `srs:read`, `srs:write`).
- **`extensions/module-srs` (MIT, first-party module):** all SRS screens and reader buttons, using only
  the public API, like any third-party module could. It needs two new generic extension points:
  - `contributes.screens: [{ id, title, icon, place?, entry }]` — a full-size
    sandboxed iframe (like panels, §6.9.7: `sandbox="allow-scripts"`, no network; may load
    `alstmedia:` URLs for images and audio). **Where it appears (M12):** `place: "review"` or `"practice"` asks for that place of
    the menu; the first enabled extension that asks gets it, and the app knows nothing else about it. Screens of extensions with
    `contributes.transcribers` are shown inline in Settings → Transcription. All others are listed in Settings.
    **Events (M12),** through `alst.on` (`sdk/panel.js`), sent when the screen loads and on change: `language` (the active language's id),
    `quiet` (§3.2) and `visible`. Screens in Review and Practice stay loaded when the learner goes elsewhere, so that a session is still there on
    return: on `visible: false` they must stop sound and recording, and on `true` read again what may have changed. A sound still loading when the
    learner leaves must not start afterwards. The app does its part: speech and recording that a screen or panel started end when it goes out of
    view or closes (a recording is thrown away), also when voices or the microphone were still being opened, it can't start new ones until it is
    back (`frame-sound.ts`), and all speech ends when the learner moves to another place. The reader's player stops when the reader closes or a screen
    opens over it.
  - `contributes.termActions: [{ id, title, command }]` — buttons in the term editor and the word
    popup. The host calls the extension's command with
    `{ term, language, sentence: { text, start, end }, partId, workId, cue?: { start, end, mediaHash } }`.
- Card HTML (Anki templates can contain scripts) renders only inside the module's sandboxed frame.

### 11.2 Data (migration `0007_srs.sql`, all synced unless noted)

```
deck_configs  id, name, new_per_day(20), reviews_per_day(200), desired_retention(0.9),
              learning_steps(json ["1m","10m"]), relearning_steps(json ["10m"]), max_interval_days(36500),
              fsrs_params(json, 21 numbers), bury_siblings(1), day_starts_hour(4)
decks         id, name ("A::B" nests, as Anki), kind(classic|concept), language, config_id,
              anki_id, description
note_types    id, name, kind(standard|cloze), fields(json [name]), templates(json [{name, qfmt, afmt}]),
              css, anki_id, builtin
notes         id, note_type_id, deck_id, fields(json [string]), tags(json), guid, anki_id,
              concept_id, term_id, source(json {workId, partId, start, end, cue?})
cards         id, note_id, concept_id, deck_id, ord, direction(recognition|production),
              queue(new|learning|review|relearning), suspended, buried_until, due(ms),
              stability, difficulty, step, reps, lapses, last_review(ms), anki_id
note_media    id(derived from name), name, media_hash   -- Anki's flat media namespace
local_example_pool  concept_id, part_id, start, end, score, last_shown   (local cache)
```

- A **classic card** belongs to a note; its content is the note's template output.
- A **concept card** belongs to a concept and a direction (`note_id` empty); its content is generated
  at review time from the concept and one example (§11.4).
- Derived ids (§9.1): decks and configs made by the app per language; built-in note types by key;
  notes imported from Anki by `guid`; classic cards by `(note_id, ord)`; concept cards by
  `(concept_id, direction)`; concepts by `(language, "lexeme", termKey)`. So the same word or the same
  Anki note created on two devices is one row.
- **Concepts come into use:** when a term gets a card, its concept is created or found by the term's
  dictionary form (§11.4) and `terms.concept_id` is set. All forms of a word share one concept.

### 11.3 Scheduling

- **FSRS-6**, implemented in `alst-srs` from the published algorithm (formulas and default
  parameters), not by depending on `fsrs-rs` (which pulls in a machine-learning framework). Test vectors
  come from the MIT-licensed reference implementation (`py-fsrs`), generated once by a script and checked in.
  Interval fuzz as the algorithm describes. Learning and relearning steps as in Anki. Ratings: Again, Hard,
  Good, Easy. A 19-number FSRS-5 parameter set (from an Anki import) is extended to 21 the way FSRS-6
  defines. Parameter optimisation is out of scope (defaults or imported values).
- **Day boundary** at `day_starts_hour` local time; daily new and review limits per deck config,
  counted per deck tree like Anki; "bury siblings" hides other cards of the same note or concept until
  the next day.
- **Policies** behind a Rust trait: `card` (FSRS per card; Anki decks and classic decks) and `concept`
  (FSRS per concept card plus example rotation). A deck's `kind` picks the policy. A `schedulerPolicy`
  extension point is reserved, not implemented.

### 11.4 Concept cards and the example pool

- **Which card a word belongs to (M12, ADR 0001, `alst-srs::link`).** A saved parent decides the dictionary form (the first
  parent, followed up to the last one). Without a parent it is the term's lemma, or the only dictionary form the dictionaries give
  (§7), or else the word itself: a word with several possible forms is not guessed. The choice is kept in `terms.concept_id`,
  so a device without that dictionary leaves it alone. *hablaron* and *hablé* thus share the card *hablar*, which shows the
  dictionary form and its meaning, and takes examples from sentences with any of the forms.
- **When a parent is added, changed or removed (M12),** the card goes with the word to its new dictionary form. If other
  forms (status other than New) are still learned with the old card, it stays with them and the word gets its own. A word not in review
  joins the card of its new parent if there is one. **History is never dropped:** moving to a card appends the event `review.merge`
  `{from}` on it and tombstones the old card. The replay of a card also reads the events of the cards merged into it: all of them while
  the old card is gone (so late answers from another device count), those before the merge if it is in use again.
  After a sync and at start, `link::follow_parents` brings links in line with the saved parents, and cards in line with the links:
  cards of a concept no word is learned with go to the concept its word points at now, if that is another one (they were made on a device that didn't know of the
  new parent), and if two devices each moved a card into the other's, one card comes back. All devices get the same result, and a
  second run changes nothing. A property test covers this.
- Each concept card shows one sentence. Built-in templates: **recognition** (sentence with the word
  highlighted → meaning, reading, the full sentence and its source) and **production** (meaning plus
  the sentence with the word blanked → word). Production is off by default per deck.
- **Pool:** mined sentences for the concept first (§11.5), then sentences from the user's library that
  contain any term of the concept: 4–30 words, scored higher when the rest of the sentence is mostly
  known words (comprehensible), at most 3 per work, up to 20 kept in `local_example_pool` and refreshed in
  the background when parts are imported or read.
- **Rotation:** each review takes the pooled sentence that was shown least recently (`last_shown`,
  and also `example` in the review events, so it holds across devices). With no sentence available, the
  card shows the word alone.
- The back has "Open in reader" (jumps to that part and sentence) and plays the sentence's audio when the
  part has cue timing (§8.2) for it.

### 11.5 Making cards

- **Setting `srs.cardCreation`:** `opt-in` (default) or `automatic`.
  - Opt-in: the "Add to review" term action, and "Add all learning words" in the SRS screen (with a
    preview count).
  - Automatic: when a term on this device moves to status 1–5 and has no card, the module creates
    its concept card(s). The new cards per day limit still applies at review time.
- **Meaning (M12).** Adding a word to review (in any of these ways) gives its dictionary form a translation if that has none:
  the first sense of the first dictionary in the user's order that has one, skipping dictionaries that must be imported again and words
  with several dictionary forms. A translation the user wrote is never changed. A New word becomes status 1.
- **Held back (M12).** A card with nothing to show as its answer is in no queue and no due count: a concept card when neither the word
  itself nor any form that shares the card has a translation (the same rule that picks what the answer shows), or one of the app's own notes without a meaning (imported notes never). The Review screen
  lists these words above the decks with a field for the meaning and, if there is one, the dictionary's sense as a suggestion to accept.
  Whether a card is held back is worked out when the queue is built, not stored, so any way of adding a meaning releases it. Forms and suggestions
  are looked up only for the words that are shown (`heldBack({language?, details?})`: for the first `details`, all if left out).
- **Cost (M12).** The due count is asked after every change of a status, so nothing here may read all words once per card. Migration `0012_word_indexes.sql`
  has the indexes for a word's concept and lemma and a note's concept; `crates/alst-srs/tests/large.rs` counts SQLite's steps for what the app does
  often. The database never runs `ANALYZE`: write queries so that the right index is the only sensible one (two lookups joined by `UNION ALL`,
  say, not `OR` over a word and its lemma).
- **Sentence mining:** the "Mine sentence" term action captures the word and its whole sentence (with
  the cue's audio clip reference when the part is timed) into an editable dialog (target word,
  sentence, meaning, optional sentence translation, tags, deck). Saving creates a note of the built-in
  type **Alstroemeria Sentence** (fields: Sentence, Target, Meaning, SentenceMeaning, Audio, Source)
  linked to the term's concept.
  - In a concept deck the mined sentence joins the concept's pool and is preferred.
  - In a classic deck it is a normal card with that fixed sentence.
- Side effects run only for events from this device (`events.site_id`), so sync never makes a second
  device repeat them; derived ids make any repeat harmless anyway.

### 11.6 Reviews, history and sync

- Each answer appends an event `review` (§4.3) with payload
  `{card_id, rating, duration_ms, example?: {part_id, start}, policy, before: {queue, s, d, due}, statuses?: {term_id: status}}`.
  `statuses` (M12) are those of the word's forms at 1–5 before the answer.
  The card's scheduling columns are a cache of replaying its review events in `(hlc, site_id)` order.
- After a sync brings review events for a card, the store replays that card's history and rewrites its
  columns. Two devices that review the same card offline both keep their reviews and end up with the
  same state. A property test covers this.
- Undo (last answer only) appends an `review.undo` event naming the review; replay skips undone reviews. Undo also gives each form in
  `statuses` the status it had, unless something other than that review changed it since; for an event without `statuses`, the forms follow
  the restored level (§11.7).
- Reading emits `exposure` events `{concept_ids, part_id}` when a part is marked read, for later use.
  They do not affect scheduling in M9.

### 11.7 Status link

Setting `srs.statusLink`: `linked` (default) or `reviews-only`.

- **Both modes:** after a review, the term's status follows the concept's stability:
  under 1 day → 1, under 3 → 2, under 7 → 3, under 21 → 4, otherwise 5. Reviews never set 98 or 99. All forms of the card move
  together, except (M12, ADR 0001) those marked known or ignored, those still New (a dictionary form that is only a parent), and those
  the user marked higher than the card was before or after the answer.
- **`linked` only:** marking a word Well-known (99) or Ignored (98) suspends its cards once no other form of it is at 1–5;
  moving one back to 1–5 or New unsuspends them, as does a sync that shows a form is being learned (§9.10). In `reviews-only`, manual status changes never touch cards.

### 11.8 Anki files

- **Import `.apkg` / `.colpkg`** with the legacy layout: `collection.anki21` or `collection.anki2`
  (SQLite with notes, cards, revlog, and JSON note types, decks and deck options in `col`) plus the
  JSON `media` map and numbered media files.
  - Media go to the media store and `note_media`.
  - Review history becomes `review` events.
  - FSRS memory state is taken from the card's `data` field when present, otherwise computed by
    replaying the history.
  - Re-importing updates notes with the same `guid` and keeps their review history.
  - Decks keep Anki's tree and use the `card` policy.
- A package that contains only `collection.anki21b` (the newer layout with protobuf-encoded settings) is
  refused with: "Export again from Anki with 'Support older Anki versions' ticked." **Licence rule
  (§14):** Anki is AGPL. Write the importer from the file format's public documentation and from inspecting
  exported files. Never copy Anki or AnkiDroid code or `.proto` files. Test fixtures are made with `genanki`
  (MIT) or by our own exporter.
- **Export `.apkg`** in the legacy layout (`collection.anki21`), readable by current Anki: decks, note
  types, notes, cards with their schedule, revlog and media. Concept decks export as classic notes, one per
  concept and direction, with the current pool's best sentence in the fields. This is lossy and the
  dialog says so.
- **Template language** (renderer in `alst-srs::template`): `{{Field}}`, `{{#F}}…{{/F}}`, `{{^F}}…{{/F}}`,
  `{{FrontSide}}`, `{{Tags}}`, `{{Deck}}`, `{{cloze:F}}` (with numbered cloze cards), `{{text:F}}`,
  `{{hint:F}}`, `{{furigana:F}}`/`{{kana:F}}`/`{{kanji:F}}`, `[sound:file]` (play button). Unknown
  filters pass the field through and log once. No AnkiWeb sync, no Anki add-ons.

### 11.9 Screens (module-srs)

- Decks and held-back words are those of the active language, and decks without one. A session waits while the learner is elsewhere.
- **Review:** deck list with due counts → review (show answer, 1–4 or Space, undo, edit note, suspend,
  "Open in reader"), keyboard and touch friendly.
- **Sound (M12):** a card's sound plays by itself when a side comes up. A speaker button is always in the screen's top bar and
  mutes everything; the choice is per device (`alst.storage.local`, key `audio.muted`). Before the first sound of a session
  (each time a deck is opened) the button pulses with "Audio in 3…"; muting, leaving or moving to another side cancels it,
  and another side starts its own countdown. Pressing a card's own play button needs no countdown. The rules are in `audio.js`.
- **Opened by Home (M12, §3.2),** with an `open` event: `{view: "review"}` starts the deck that has cards (the deck list when several have, a
  waiting session goes on), `{view: "meanings"}` goes to the words without a meaning. The mute is read again whenever the screen comes into view;
  `"quiet"` means muted by Quiet, and the speaker replaces it.
- **Silent unless known otherwise (`createMute` in `audio.js`):** sound needs both the app's word that Quiet is off and a stored mute that was read and
  is off. While either is unknown, being read or unreadable, or the stored value is one it doesn't know, Review is silent and the speaker shows it. Pressing the speaker turns the
  sound on in any case; during Quiet only until the learner leaves the screen, when Quiet either has ended or silences it again.
- **Only in front:** nothing plays while the screen or the app's window can't be seen. A card's template may hold `<audio autoplay>` or a script with
  sound; its page is guarded (`guardCard`) so that this too sounds only while Review may, and only right after a press in the card.
- **Browse:** search notes and cards by text, deck, tag, state; edit fields; suspend, delete, move.
- **Stats:** due forecast (30 days), reviews per day, true retention, cards by state.
- **Import / export** of `.apkg`.
- **Settings:** card creation, status link, default deck kind, production cards on or off, deck options.

### 11.10 Out of scope for M9

FSRS parameter optimisation, the `.anki21b` layout, AnkiWeb or AnkiConnect sync, image occlusion,
`{{type:}}` answer typing, Anki add-ons, scheduling credit from exposure, third-party scheduler policies.

### 11.11 Implementation notes (M9)

What the build settled, where it adds to §11.1–11.9.

- **Crates.** `alst-srs` depends on `alst-core` (and `alst-ext` on `alst-srs`). The one hook core needs from it is
  `Store::set_replay_hook`: `alst_srs::attach(&mut store)` installs the replay that `apply` runs for every card whose
  review events or row arrived (`src-tauri` and the sync tests call it when they open a store).
- **Card cache.** `queue, due, stability, difficulty, step, reps, lapses, last_review` are written by `Store::set_card_cache`
  and are **not** in `_changes`: they are a pure function of the card's events and its deck options, so every device derives
  them. `suspended` and `buried_until` are ordinary synced columns. `suspended` is 0, 1 (by the user) or 2 (by the status link,
  §11.7), and only a 2 is released by the link.
- **Events.** `review` payload: `{card_id, rating, duration_ms, at, tz, policy, before: {queue, s, d, due}, example?}`.
  Replay orders a card's events by `(payload.at, hlc, site, id)`, not by the HLC, so imports can carry old dates without being
  stamped in the past (a back-dated HLC would never be sent, §9.2). `tz` is the offset east of UTC when the answer was given, so
  the day boundary replays identically in any time zone. `review.state` `{at, queue, due, stability, difficulty, step, reps,
  lapses, last_review}` is a snapshot that resets the card (Anki imports; its id includes its content so a changed re-import adds
  a newer one). `review.undo` `{review_id}` removes that review from the replay. `review.merge` `{from}` adds another card's history (§11.4).
- **Fuzz** is seeded from the card id and its review count (`fuzz_seed`), so replays agree. It is uniform over the algorithm's
  window; the reference rounds one past it.
- **Queue.** `plan` builds the day's queue for the whole collection: learning cards due now (or within 20 minutes), reviews due
  by the end of the scheduling day, then new cards; limits are per deck config and shared down the `::` tree; "bury siblings"
  is computed from today's (non-undone) answers, so it needs no state. An answer's counts come from `review` events.
- **Pool.** Sentence offsets are UTF-16 code units, like tokens and cues. The pool is built with a `Segmenter` (the language's
  tokenizer in the app, a simple one in tests). `known` for scoring means status 3–5 or 99. `srs.refreshPool` rebuilds a
  language's pools when its parts, cards or forms changed; the Review screen calls it when a word deck is opened. The shown sentence is derived from review events (and the local column), so
  no write is needed to show a card.
- **Concept key.** See §11.4; it is compared in lower case.
- **Anki import.** Reads `collection.anki21`, else `collection.anki2`; `.anki21b` alone is refused with the message in §11.8.
  Ids: decks by name, note types by Anki model id, notes by guid, cards by `(note, ord)`, deck options by name and content.
  Review cards get Anki's due date; their memory state comes from `data` (`s`, `d`), else from replaying the imported history
  through FSRS, else from the interval. Revlog rows of type "manual" and ease 0 are skipped.
- **Anki export** writes the collection under both `collection.anki21` and `collection.anki2`, so older and newer Anki find it.
  The collection's creation day is set before the earliest due date, because Anki counts review due dates in days from it.
  Review history is exported without intervals (the log does not keep them). Not verified in Anki itself yet.
- **Host API `alst.srs.*`** (`srs:read` / `srs:write`; writing includes reading): `settings, decks, queue, card, browse, note,
  noteTypes, stats, learningCount, heldBack, deckConfig, refreshPool, exportApkg` (read; export only reads, and writes the file to the
  Downloads folder or the app's `exports` folder) and `answer, undo, addTerm, setMeaning, addAllLearning, onTermStatus, mine, editNote,
  suspend, suspendDeck, deleteDeck, moveCards, deleteCards, createDeck, setDeckConfig, setSetting, importApkg` (write). `addTerm` and `mine` take a
  `termId` or `language` + `text` (a missing term is created at status 1).
- **Extension points.** `contributes.screens` open in their place (§11.1) and, with `alst.ui.openScreen`, over whatever is open; their frame has
  the panel CSP plus `alstmedia:` for images and audio. The host sends the frame `open` events with a payload and `mediaBase`
  with the theme. `contributes.termActions` appear among the term editor's buttons; the command gets `{term, language, sentence:
  {text, start, end}, partId, workId, cue?: {start, end, mediaHash}}`. Core events forwarded to extensions carry `own` (written
  on this device), which the module uses for side effects (§11.5).
- **Card HTML** is shown in a nested `sandbox="allow-scripts"` frame inside the module's screen, so a card's script cannot call
  `alst.*`; it can only ask the screen to play a sound or open the reader.
- **Known gaps:** "Open in reader" opens the part but does not scroll to the sentence; editing a concept card's word goes through
  the term editor, not the module; FSRS parameters are not optimised (defaults, or imported).

## 12. Repository layout

```
/
├─ CLAUDE.md                 short project guide for agents
├─ Cargo.toml                Rust workspace
├─ package.json              UI workspace (npm)
├─ docs/SPEC.md, docs/ROADMAP.md
├─ schemas/                  JSON Schemas: extension manifest, pack manifest
├─ crates/
│  ├─ alst-core/             db, migrations/, store (write layer), hlc, events
│  ├─ alst-text/             tokenizer engines, term matching, epub/srt/vtt/lrc parsing
│  ├─ alst-ext/              manifest parsing, registry, capability graph
│  ├─ alst-dict/             (M2) Yomitan import + lookup
│  ├─ alst-sync/             (M6)
│  ├─ alst-pack/             (M8)
│  ├─ alst-srs/              (M9)
│  └─ alst-audio/            (M11) decoding, pitch contours, comparison
├─ src-tauri/                thin Tauri shell (commands → crates)
├─ ui/                       Svelte app + extension worker host
└─ extensions/               first-party: lang-es, lang-ja, lang-ko, addon-*, module-*
```

Crates are created when their milestone starts, not before.

## 13. Testing

- Rust: `cargo test --workspace`. Each crate has unit tests; tokenizers get **golden tests**
  (fixture text → expected tokens JSON) in `crates/alst-text/tests/fixtures/<lang>/`.
- Migrations: a test applies all migrations to an empty DB and checks the schema.
- Sync (M6): property tests showing that two replicas converge whatever order changes are applied in.
- UI: Vitest for logic (render-hint layering, RPC); manual checks for visuals.
- Schemas: every first-party manifest and example pack validates in CI.

## 14. Licensing

- **Core app** (everything outside `extensions/`): **MPL-2.0** (`LICENSE` at the repo root).
  Modifications to MPL-licensed files must stay open, but the app can be combined with code under
  any license, it's compatible with app-store distribution (incl. iOS), and third-party
  extensions may use any license.
- **First-party extensions** (`extensions/*`) and the **extension SDK** (`sdk/*`): **MIT**, so they can be freely copied as templates.
  Each extension folder carries its own `LICENSE` and sets `"license"` in its manifest.
- Dependencies must be MPL-compatible (MIT, Apache-2.0, BSD, ISC, Zlib, MPL, Unicode are fine).
  **No GPL/AGPL/LGPL code** in the core, which rules out copying Yomitan code (§7).
- Cargo crates set `license = "MPL-2.0"`; `package.json` sets `"license": "MPL-2.0"`.
  Per-file license headers are not required.

## 15. Open decisions

1. Final product name (Alstroemeria is the working name).
2. Whether to import Lute's database directly or only its CSV term export (CSV is simpler).

## 16. Japanese and Korean (M5)

This section adds morphological languages. It extends §5 (tokens), §6.9 (extension points) and §7 (lookup).

### 16.1 Engine and dictionaries
- Core engine `lindera` in `alst-text` (pure Rust; builds for every target incl. Android/iOS).
  Japanese uses **IPADIC** (smaller than UniDic, gives base form + katakana reading;
  permissive licence). Korean uses **ko-dic** (Apache-2.0). Attribution goes in About.
- Dictionaries are **embedded at compile time behind cargo features** `lang-ja` and `lang-ko`
  (on by default). This is the simplest path that works offline on every platform.
  Record the installer/APK size increase in the roadmap; if the installer exceeds ~60 MB,
  M7 moves dictionaries to downloadable "language data" (pinned URL + sha256, or import from file).
  **Decided for M7:** they move to downloadable language data (§17.3). Release builds no longer embed them;
  the embed features remain for tests and development only.
- Pinned: `lindera =6.2.0` (default features off) with `embed-ipadic` / `embed-ko-dic`. The dictionary crates' `build.rs`
  **download the pinned dictionary source at build time** (md5-checked, from lindera.dev), so the first build needs network;
  later builds use cargo's cache. The tokenizer engine names in a language manifest are `lindera-ipadic` and
  `lindera-ko-dic` (`declarative.tokenizer.engine`); `regex` stays the default. The dictionary loads lazily on first use.
- A language can't use an engine that wasn't compiled in (feature off): the language fails to load with a clear error.

### 16.2 Word grouping (what a reader "word" is)
Morphological analysers split text finer than a learner thinks (`食べ|させ|られ|た`).
The engine therefore **groups morphemes into word tokens**. A grouped token is one `Token`:
`text` = joined surfaces, `lemma` = dictionary form, `ann["<lang>.morphemes"]` =
`[{ surface, base, pos, reading? }]`, `ann["<lang>.pos"]` = the head's universal role (§16.4),
`ann["ja.reading"]` = joined reading in hiragana (Japanese only).

**Japanese (IPADIC POS):**
- A group starts at a head: `動詞-自立`, `形容詞-自立`, or `名詞-サ変接続` immediately followed by
  a form of する (lemma = noun + する).
- It absorbs following morphemes while they are: `助動詞`; `動詞-接尾`; `動詞-非自立`
  (いる, しまう, おく, いく, くる, ある, みる after て/で); `助詞-接続助詞` て/で/ば/たり;
  `名詞-接尾-助動詞語幹` (そう); `形容詞-非自立`/`形容詞-接尾`.
- Everything else (particles, nouns, symbols) is its own token. Max 8 morphemes per group.
- Clarifications made while implementing, all checked against real text: `助詞-並立助詞` たり/だり also absorb (飲んだり);
  a 動詞-自立 する after an 未然 form absorbs (the causative/passive さ in 読ま|さ|れ|て|い|た); an auxiliary-verb run
  that starts a group (でした, だった) forms one token (lemma = the first auxiliary's base) but is not attached to a preceding noun;
  a polite prefix 接頭詞-名詞接続 (お, ご) joins the following noun (お茶), and joins する too when that noun is サ変接続.
  Whitespace in the text always ends a group. Reading: if a morpheme has no dictionary reading and contains kanji the whole
  word has none; kana/ASCII morphemes contribute their own text.
- `ann["ja.morphemes"]` / `ann["ko.morphemes"]` entries are `{ surface, base, pos, reading? }` with `pos` joined by `-`
  (`動詞-自立`). Korean contracted tokens are expanded into several entries: the first carries the token's surface, the rest have
  an empty `surface` (`했` → `{surface:"했",base:"하"}`, `{surface:"",base:"았"}`).
- Readings: katakana → hiragana. Words without a dictionary reading get none.

**Korean (ko-dic / Sejong POS):** groups never cross whitespace (eojeol boundary).
- Heads: `VV`, `VA`, `VX`, `VCP`, `VCN`, `XR`, and `NNG`/`XR` followed by `XSV`/`XSA` (lemma = root + 하다 etc.).
- Absorbs: `EP`, `EF`, `EC`, `ETN`, `ETM`, `XSV`, `XSA`, and noun + `XSN` (들; lemma = the noun).
- Particles (`J*`) are separate tokens, so `학교에` → `학교` + `에`, and `학생이에요` → `학생` + `이에요` (lemma 이다).
- Contracted morphemes (e.g. `했` = `하/VV+았/EP`) are expanded using ko-dic's expression field;
  verbal lemma = stem + 다 (`먹었습니다`→먹다, `공부했어요`→공부하다, `예뻐요`→예쁘다, `갔다`→가다).
  Genuinely ambiguous stems (들었다: 듣다/들다) take the analyser's choice, and so do wrong analyses such as 줄 (noun) read as
  주다 + ㄹ in `시간 가는 줄 몰랐습니다`: these are dictionary-analysis errors, not grouping errors.

### 16.3 Term keys
Language manifests gain `declarative.termKey`: `"surface" | "lemma"` (default `surface`). `ja` and `ko` use
`lemma`: the unit's key is the normalized lemma, so 食べた, 食べない and 食べさせられた all show
and update the status of the term 食べる. The term editor shows the lemma as the term and the
surface as "seen as". The term is *stored* with the lemma as its text (a multi-word selection stores the lemmas joined as
written, `気がした` → `気がする`, key `気 が する`); the editor sends the key it got from `open_term` back to `save_term`, so a
lemma that re-tokenizes differently can't fork the term. Multi-word matching (§5.3) runs over the same keys. `es` is unchanged.

### 16.4 Universal POS roles
Languages that provide `<lang>.pos` map their tags onto the render roles:
`noun`, `name` (proper nouns), `verb`, `adjective` (incl. ja 形容動詞語幹 and ko VA),
`adverb`, `particle` (ja 助詞, ko J*), `function` (auxiliaries, conjunctions, endings, symbols).

### 16.5 Deinflection (lookup scanning)
Used by the lookup popup to find dictionary forms of any span the user clicks or selects, including
spans the tokenizer grouped differently. Written from scratch; **no Yomitan code or rule files**
(GPL-3.0), only our own grammar tables.

- **Engine:** `alst-text::deinflect`, generic and data-driven. A language provides
  `deinflect.json` (path in its manifest: `"deinflection": "deinflect.json"`).
- **Rule format:** each rule is
  `{ "suffixIn": "かった", "suffixOut": "い", "condIn": ["past"], "condOut": ["adj-i"], "reason": "past" }`
  read as: a word ending in `suffixIn` whose current conditions intersect `condIn` can be rewritten
  to end in `suffixOut`, now with conditions `condOut`, adding `reason`.
  Condition names: `v1` (ichidan), `v5` (godan, any row), `vk` (来る), `vs` (する), `adj-i`,
  plus intermediate forms (`past`, `te`, `masu`, `neg`, `tai`, …) for chaining. The surface starts
  with all conditions allowed.
- **Rule file:** `extensions/lang-ja/deinflect.json` is generated by `scripts/gen-ja-deinflect.py` from a conjugation table
  (edit the script, not the JSON). Rules listed first win a dedupe, so compound rules (させられる → させる, "passive") come first.
  `reasons` come out in conjugation order. For する compounds the same rules also rewrite to the bare noun (勉強した → 勉強, valid only
  if the entry is tagged `vs`). Entry `rules` are normalised on import (`v5k` → `v5`, `vs-i` → `vs`, `v1-s` → `v1`, `adj-ix` → `adj-i`).
- **Algorithm:** breadth-first from the surface; apply every matching rule; depth ≤ 10;
  dedupe on (text, conditions). Output: candidates `{ text, conditions, reasons[] }`.
- **Validation against dictionaries:** a candidate counts only if a dictionary entry with that
  headword or reading exists and its Yomitan `rules` field (`v1`, `v5`, `vs`, `vk`, `adj-i`, …)
  intersects the candidate's final conditions (candidates with no rules applied always count).
  This needs a new `rules` column in `local_dict_entries` (new migration; existing dictionaries
  are re-imported on next launch or show "re-import to enable conjugation lookup").
- **Japanese rule coverage (required, each with a test):**

| Surface | Lemma | Reasons |
|---|---|---|
| 食べた / 食べない / 食べなかった | 食べる | past / negative / negative, past |
| 食べて / 食べている / 食べてる | 食べる | te / te, progressive / te, progressive |
| 食べられる / 食べさせる / 食べさせられた | 食べる | passive-potential / causative / causative, passive, past |
| 食べます / 食べませんでした | 食べる | polite / polite, negative, past |
| 食べたい / 食べたくない | 食べる | desire / desire, negative |
| 食べよう / 食べれば / 食べたら / 食べろ | 食べる | volitional / ba-conditional / tara-conditional / imperative |
| 書いた / 書かない / 書ける / 書かれる | 書く | past / negative / potential / passive |
| 泳いだ, 話した, 待った, 買った, 帰った, 死んだ, 遊んだ, 読んだ | 泳ぐ, 話す, 待つ, 買う, 帰る, 死ぬ, 遊ぶ, 読む | past |
| 行った / 行って | 行く | past / te (irregular) |
| した / しない / させる / される | する | past / negative / causative / passive |
| 勉強した | 勉強する (and 勉強 if tagged `vs`) | past |
| 来た / 来ない / きた / こない | 来る / くる | past / negative |
| 高かった / 高くない / 高くて / 高ければ / 高そう / 高さ | 高い | past / negative / te / ba-conditional / appearance / noun (-sa) |
| よかった | 良い / いい | past (irregular) |
| 読まされていた | 読む | causative (short), passive, te, progressive, past |
| 食べなきゃ | 食べる | negative, conditional (colloquial) |

  Plus negatives: 帰る must not deinflect to 帰 + る as ichidan when only the godan entry exists
  (dictionary validation handles it); 見る must not produce 見 alone.
- Korean needs no rule file in M5: lookups use the tokenizer's lemma.

### 16.6 Lookup flow
New core command `lookup_scan(language, text, maxLen = 20)` (the text from the clicked position to
the end of the sentence):
for each prefix from longest to shortest → candidates = prefix, its kana-normalized form, and its
deinflections → query entries by headword **or** reading → validate (§16.5). Stop after the longest
prefix with results plus up to 2 shorter ones. Results carry `{ matched, lemma, reading, reasons[], entries }`,
sorted by match length, then frequency (§16.7), then dictionary order.
Languages without a deinflection file keep the M2 behaviour (lookup by key and lemma).
Queries normalize katakana ↔ hiragana for the reading index.

### 16.7 Dictionary meta banks
Import Yomitan `term_meta_bank_*` into a new local table
`local_dict_meta(dict_id, term, reading, mode, data json)` with modes `freq` and `pitch`
(pitch data: `{ reading, pitches: [{ position, nasal?, devoice? }] }`). Kanji banks stay ignored.
Host API addition (permission `dict:read`): `alst.dict.meta(language, { term, reading?, mode })`; `terms: string[]` (≤ 500)
may replace `term` to fetch many in one call. Frequency rows store `{ value, display? }`; the lowest value is the best rank.
Pitch data is user-imported (e.g. the Kanjium pitch dictionary, CC BY-SA 4.0); nothing is bundled.

### 16.8 Extension point: lookupProvider (implemented in M5)
`contributes.lookupProviders: [{ id, title }]`; the module exports
`lookup(input) → LookupSection[]` with a 2 s timeout, called when the term editor opens.

```ts
input: { language, unit: { text, key, lemma?, status }, tokens: Token[], sentence: string }
type LookupSection = { title: string; items: LookupItem[] };
type LookupItem =
  | { kind: "text"; text: string; role?: Role }
  | { kind: "kv"; label: string; text: string }
  | { kind: "pitch"; reading: string; downstep: number }   // drawn by the core as a pitch graph
  | { kind: "link"; label: string; url: string };          // https only, opens the system browser
```
Plain text only (no HTML). Sections render under the dictionary results in decorator order.

### 16.9 Render-hint additions
- `ruby` gains a segmented form: `{ kind: "ruby", segments: [{ base, rt? }] }`. The bases must
  concatenate to the unit text, otherwise the hint is ignored. This lets furigana sit over kanji only.
- New roles: `accent-heiban`, `accent-atamadaka`, `accent-nakadaka`, `accent-odaka` (light + dark).
- `pitchLine` stays reserved (pitch is shown by colour, badge and the popup graph).
- Reader CSS for CJK: no inter-word spaces are added; `line-break: strict`.

### 16.10 First-party extensions in M5 (MIT)
| Extension | Kind / runtime | Requires → provides | What it does |
|---|---|---|---|
| `lang-ja` | language, declarative | → `ja.tokenize`, `ja.lemma`, `ja.reading`, `ja.pos`, `ja.morphemes` | Lindera IPADIC, `termKey: lemma`, `deinflect.json`, sentence ends `。！？`, lookup URL (Jisho) |
| `lang-ko` | language, declarative | → `ko.tokenize`, `ko.lemma`, `ko.pos`, `ko.morphemes` | Lindera ko-dic, `termKey: lemma`, lookup URLs (Naver, Wiktionary) |
| `ja-furigana` | addon, JS decorator | `ja.reading` | Segmented ruby over kanji (okurigana aligned). Setting: show for all / unknown (status 0–1) / learning (0–3) / none; default unknown |
| `ja-pitch` | addon, JS annotator + decorator + lookupProvider; `dict:read` | `ja.reading` → `ja.pitch` | Pitch from imported meta banks; colours the word by pattern (heiban/atamadaka/nakadaka/odaka) or shows the downstep as a badge (setting); popup pitch graph; tells the user to import a pitch dictionary if none |
| `ko-hanja` | addon, JS lookupProvider + decorator | `ko.lemma` → `ko.hanja` | Hanja for Sino-Korean words, with per-character meanings in the popup; optional hanja ruby (off by default). Data: a TSV `word\thanja\tmeaning`. **Decision (M5):** libhangul's `data/hanja/hanja.txt` carries a BSD-3-Clause notice in its own header (the repository as a whole is LGPL-2.1,
but this file states BSD), so it is bundled as `extensions/ko-hanja/hanja.tsv` (303k rows, 6.4 MB; built by `scripts/build-hanja-tsv.py`) with the
notice in `DATA-LICENSE`, shown in About. Provenance of the entries beyond that header is not documented upstream; if that is ever challenged, the
extension works with any TSV, so the data can be swapped or dropped |
| `addon-grammar-colors` | addon, JS decorator; targets `*` | `*.pos` | Colours words by role; settings choose which roles. Disabled for `es` with "missing es.pos" — the capability system working as intended |

Mora counting for pitch: each kana is one mora except small ゃゅょぁぃぅぇぉ (attach to the previous);
ー, っ and ん count. Pattern: downstep 0 → heiban; 1 → atamadaka; = mora count → odaka; else nakadaka.

## 17. Releases (M7)

Decisions (user, M7): the repository becomes a **public GitHub repo**; GitHub Actions builds every
platform and GitHub Releases hosts installers, the update feed and language data. **No paid code
signing for now** (macOS and Windows show first-run warnings; the README explains how to open the
app). Japanese and Korean dictionaries become **downloadable language data**. The name stays
**Alstroemeria** and the app id stays `com.alstroemeria.app` permanently.

### 17.1 Versions and artifacts

- One version for the app (semver, starting `0.1.0`), written by `scripts/bump-version.mjs` into
  `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, `package.json` and the app's entry in `Cargo.lock` (crates keep
  their own versions). Android `versionCode` = `major*10000 + minor*100 + patch`, written to
  `bundle.android.versionCode` in `tauri.conf.json` (so `0.1.0` is 100). Tag `v<version>` starts a release.
- `CHANGELOG.md` (Keep a Changelog style); the release notes are its section for that version.

| Platform | Artifacts | Notes |
|---|---|---|
| macOS | universal `.dmg` (x86_64 + arm64), updater `.app.tar.gz` | ad-hoc signed (`signingIdentity: "-"`), not notarized |
| Windows | NSIS `-setup.exe` (per-user, no admin), updater bundle | unsigned; WebView2 via the download bootstrapper |
| Linux | `.AppImage` (updater), `.deb` | built on the oldest supported Ubuntu runner for glibc reach |
| Android | APKs split per ABI (`arm64-v8a`, `armeabi-v7a`, `x86_64`) and a universal APK; an `.aab` for a future Play listing | signed with the release key; built with `tauri android build --apk --split-per-abi`, then `--apk` (universal) and `--aab` |

### 17.2 Keys and secrets

Never in the repo. Generated once on the user's Mac, backed up by the user, and entered by the user
as GitHub Actions secrets:

- Both passwords live in `~/.alstroemeria/passwords.env` (mode 600) next to the keys; the whole folder is what the
  user backs up.
- **Updater key** (`tauri signer generate`, ed25519): private key at `~/.alstroemeria/updater.key`;
  the public key goes in `tauri.conf.json`. Secrets `TAURI_SIGNING_PRIVATE_KEY` and its password.
  Losing it means existing installs can never auto-update again.
- **Android release keystore** (`keytool`, RSA 4096, 30+ years): `~/.alstroemeria/release.jks`.
  Gradle reads it from `src-tauri/gen/android/keystore.properties` (gitignored) locally, or from the
  secrets `ANDROID_KEYSTORE_B64`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` in CI (one password for the store and
  the key; CI writes the decoded keystore to `ANDROID_KEYSTORE_PATH`). R8 is on in release builds; its keep rules
  (`proguard-rules.pro`) cover Tauri's plugin classes and the barcode scanner (CameraX, ML Kit). Losing it means
  Android users must uninstall to update. Test builds signed with the debug key cannot be updated by a
  release build: sync the phone to a desktop first, uninstall, install the release, then re-pair
  (§9), and the library comes back.

### 17.3 Language data

A **language data package** holds a compiled Lindera dictionary: a zip with `langdata.json`
(`{id, engine, version, lindera, files}`), the compiled dictionary files and the dictionary's licence.
Ids: `ja-ipadic`, `ko-kodic`.

- **Built** by `scripts/build-langdata.sh` (lindera's own dictionary build, same pinned version as the
  app) and published by a manual CI workflow as assets of a release tagged
  `langdata-<id>-<version>`. App releases don't re-upload it.
- **Pinned** in `crates/alst-text/langdata.json`: `{id, version, url, sha256, size}` per package. The app
  only accepts a package whose sha256 matches.
- **Installed** into `<data>/langdata/<id>/<version>/` (unzipped; path checks as for `.alext`).
  `alst-text` loads the Lindera dictionary from that directory (memory-mapped if Lindera allows) when a
  language that needs it first tokenizes. Without it, a language using `lindera-ipadic`/`lindera-ko-dic`
  shows "Japanese needs its language data (≈ N MB). Download now" in the reader and in Settings →
  Languages, with progress, resume after interruption and cancel. "Import from file" accepts the same zip
  for offline machines.
- **LAN sync:** an installed package is also stored as media (kind `langdata`, always transferred like
  dictionaries, §9.6), so a paired device can get it from a peer instead of the internet. Packages are
  device-level assets: a synced `langdata` row is not needed, because a device fetches the package it
  needs when it opens a language that needs it and a peer advertises the hash.
- Release builds turn off `embed-ipadic`/`embed-ko-dic`. Cargo features: `alst-text` has `lang-ja`/`lang-ko` (the
  engine, always on in the app) and `embed-ja`/`embed-ko` (compile the dictionary in), grouped as `embed-langdata`,
  which is in `alst-text`'s defaults so `cargo test --workspace` needs no download. The app crate `src-tauri` has
  an opt-in `embed-langdata` feature (`npm run tauri dev -- --features embed-langdata`); without it the app, in
  development too, uses installed language data. A loaded directory wins over an embedded dictionary.
- **Package layout:** flat zip (`langdata.json`, `LICENSE.txt`, `char_def.bin`, `dict.*`, `matrix.mtx`, `metadata.json`,
  `unk.bin`); subfolders are refused. The pin's sha256 is of the zip, which is also its media-store id.
- **Word lists** (§3.4) are packages of the same kind, one per language (`es-words`): the zip holds `words.txt` (`word count` lines),
  `LICENSE.txt` and `langdata.json` (`engine: "words"`, `files: ["words.txt"]`). The pin has `words: {language, name, license,
  licenseUrl, attribution, sourceUrl}`, all of it shown with the list; a test refuses the pin of a finished package with any of it empty.
  `es-words` is FrequencyWords' Spanish list of 2018 (film subtitles, CC BY-SA 4.0), cleaned with the Spanish Wiktionary dictionaries by
  `scripts/build-word-list.py`, under the same licence. **Not published yet:** its pin has no url, so the app offers no download.
- **Errors:** a language whose data is missing still loads; tokenizing returns `Error::LangData(id)`, and the shell
  fails reader and import commands with the string `langdata:<id>`, which the UI turns into the download card.
  Nothing is tokenized or cached without the data.
- **Media record:** after an install the zip is kept in the media store with mime
  `application/x-alstroemeria-langdata` (the media row syncs; peers always fetch such files, whatever their media
  policy). A device installs a package whose zip is in its media store after a sync and at start. Disk cost is the
  zip plus the unpacked files.
- Licences of the data (IPADIC, ko-dic Apache-2.0) ship inside each package and in About.

### 17.4 Updates

- **Desktop:** `tauri-plugin-updater` reads
  `https://github.com/<owner>/<repo>/releases/latest/download/latest.json` (written by the release
  workflow), verified with the updater public key. Checks on start and every 24 h; Settings has
  "Check automatically" (default on) and "Check now". An update shows a banner with the changelog
  section; installing restarts the app (Tauri's own `AppHandle::restart`, so no `tauri-plugin-process`). Never installs
  silently. Signature checking is the plugin's: an artifact whose minisign signature doesn't verify against the key
  in `tauri.conf.json` is refused (tested against the real plugin). The "Check automatically" setting is a
  per-device `local_settings` row (`update_check`), and its controls sit in Settings → About and updates. Builds with
  `createUpdaterArtifacts` need `TAURI_SIGNING_PRIVATE_KEY` (and its password) in the environment.
- **Android:** no self-update. The app reads the same `latest.json` and, when a newer version exists,
  shows a banner that opens the release page in the browser to download the APK for its ABI.
- Update checks are the app's only internet traffic besides importers and language data; Settings
  says so, and turning checks off stops it.

### 17.5 CI (`.github/workflows`)

- `ci.yml` on push and pull request: `cargo test --workspace`, `npm test`, `svelte-check`,
  `cargo deny check licenses` (fails on GPL-family licences, §14), on `ubuntu-latest`; plus a
  `cargo check` for `x86_64-pc-windows-msvc` on `windows-latest`.
- `release.yml` on tag `v*`: `tauri-action` matrix (macOS universal, Windows, Linux) plus an Android
  job; uploads to a **draft** release with `latest.json`. The user reviews and publishes the draft.
- `langdata.yml`, manual: builds and uploads one language data package.

### 17.6 Notices

`THIRD-PARTY-NOTICES.md` is generated (`cargo about` for Rust, a license listing for npm) and shipped in
every bundle; About links to it, together with the data licences (IPADIC, ko-dic, hanja TSV).

## 18. Practice tools, transcription and native extensions (M11)

User decisions (M11): practice activities are **shadowing**, **dictation** and **minimal pairs**; Whisper ships as the
**first native extension** (optional, desktop and Android); shadowing **recordings stay on the device** that made them while
scores sync; **anyone can install a native extension** after a clear warning. iOS (M10) is postponed; nothing here may
break a later iOS build (native extensions are simply absent there, §6.4).

### 18.1 Native runtime

A native extension is a normal JS extension (worker, manifest, extension points) **plus a dynamic library** that its worker
calls for heavy work. All extension points stay on the JS side; the library is a compute backend.

```json
"runtime": {
  "type": "native",
  "entry": "main.js",
  "libraries": {
    "macos-universal": "lib/macos/libwhisper_ext.dylib",
    "windows-x86_64": "lib/windows/whisper_ext.dll",
    "linux-x86_64": "lib/linux/libwhisper_ext.so",
    "android-arm64": "lib/android-arm64/libwhisper_ext.so"
  }
}
```

- `platforms` is required (§6.2). Keys are `<os>-<arch>` (`macos-universal` matches both Mac architectures). An extension with
  no library for this device is disabled with "not available on this device" (§6.9.3 rule 1); on iOS always.
- **C ABI v1** (`sdk/native/alstroemeria.h`; Rust helpers in `sdk/native/alst-native`, MIT). All text is UTF-8 JSON.
  ```c
  typedef struct { uint8_t *ptr; size_t len; size_t cap; } AlstBuf;     /* freed by the side that made it */
  typedef struct {
    uint32_t abi;                                                        /* 1 */
    void *ctx;
    AlstBuf (*call)(void *ctx, const uint8_t *method, size_t mlen, const uint8_t *json, size_t jlen);
    AlstBuf (*pcm)(void *ctx, const uint8_t *hash, size_t hlen, uint64_t from_ms, uint64_t to_ms, uint32_t rate); /* f32 LE mono */
    void (*progress)(void *ctx, uint64_t job, float fraction, const uint8_t *msg, size_t mlen);
    void (*log)(void *ctx, uint32_t level, const uint8_t *msg, size_t mlen);
    void (*free)(void *ctx, AlstBuf buf);
  } AlstHost;
  uint32_t alst_native_abi(void);                                        /* returns 1 */
  int32_t  alst_native_init(const AlstHost *host, const uint8_t *cfg, size_t len);   /* {id, version, dataDir, platform}; 0 = ok */
  AlstBuf  alst_native_call(uint64_t job, const uint8_t *method, size_t mlen, const uint8_t *input, size_t ilen);
  void     alst_native_cancel(uint64_t job);
  void     alst_native_free(AlstBuf buf);
  void     alst_native_shutdown(void);
  ```
  A call returns `{"result": …}` or `{"error": {"code", "message"}}`. `host->call` accepts the `alst.*` methods that make sense
  without a UI (`terms`, `dict`, `storage`, `settings`, `events.emit`, `srs` reads, …), checked against the manifest's
  permissions exactly like worker calls. `host->pcm` decodes media (§18.3) and needs `media:read`. `dataDir` is
  `<app-data>/extdata/<id>/`, the extension's private, unsynced folder (models live there).
- **Loading** (`alst-ext::native`, `libloading`): on first `alst.native.call`, after checking `alst_native_abi() == 1`. Calls run
  on blocking threads, at most 2 at a time per extension (the rest queue). `alst.native.call(method, input, {onProgress})`
  in the worker has no timeout; `alst.native.cancel(job)` calls `alst_native_cancel`. Libraries are never unloaded: disabling or
  uninstalling stops all calls, calls `alst_native_shutdown`, and the files are removed at next start (Windows keeps loaded DLLs
  locked); the Extensions screen says "takes effect after restart".
- **Crash guard:** a crash in native code ends the app. Before each call the core writes `<app-data>/native-running/<id>`
  and removes it after; at start, an extension with a leftover marker is disabled with the reason "crashed the app during
  `<method>`; enable to try again".
- **Install:** besides the usual prompt (§6.9.2), a native extension shows a red warning: "This extension runs native code
  without a sandbox. It can read and change your files, use the network and the microphone, like Alstroemeria itself.
  Install only if you trust <author>." It needs a second explicit confirmation, and the Extensions screen shows a "native"
  badge. The same warning appears on a device that receives the package by sync (§9.6) before it is enabled there.
- **Platform notes:** macOS: the app is not built with the hardened runtime, so unsigned dylibs load; if it ever is
  (notarization), it needs `com.apple.security.cs.disable-library-validation`. Android: the library is loaded with `dlopen` from
  the app's private extensions folder (verified in step 1 of M11); `.so` files are built against the NDK with `c++_static`.
  Windows: DLLs link the C runtime statically (`/MT`). Linux: no OpenMP or other system libraries beyond glibc.
- **Packages** stay under the 50 MB limit (§6.9.2); large data (models) is downloaded into `dataDir` with `alst.files.download`.

### 18.2 New host API and extension points

| API / point | Permission | Notes |
|---|---|---|
| `alst.native.call / cancel` | (runtime `native`) | §18.1 |
| `alst.files.download(url, name, {sha256, size})` → into `dataDir`; `alst.files.list / delete / usage` | `net:<host>` for the URL | streams to disk with progress events, resumes, refuses a sha256 mismatch. Redirects to other HTTPS hosts are followed **only when `sha256` is given** (the content is pinned). Native extensions only |
| `alst.library.works({language, timed})`, `alst.library.part(id)` → `{text, timing, mediaHash, language, workId, title}` | `library:read` (new) | read-only access to works and parts |
| `alst.audio.contour(source)` → `{hopMs: 10, f0: [Hz or 0], db: [..]}`; `alst.audio.compare(native, user)` → §18.5 | `media:read` (new) for media sources | `source` = `{media: hash, from, to}` or `{recording: id}` |
| `alst.ui.record({maxMs})` → `{recordingId, durationMs}`; `alst.audio.recordings.list / delete / deleteAll / usage` | `microphone` (new, shown as a warning) | §18.4 |
| `alst.tts.voices(language)`, `alst.tts.speak(text, {language, rate})`, `alst.tts.stop()` | (always) | §18.7 |
| `alst.extensions.contributions(point, {language})` → `[{extensionId, item, baseUrl}]` | (always) | read other extensions' declared data contributions, e.g. `minimalPairs` |
| `alst.progress(job, fraction, message)` | (always) | progress for a host-started job (transcription) |
| `contributes.transcribers: [{id, title, languages}]` | `media:read` | host→worker method `transcribe` (§18.3) |
| `contributes.cueActions: [{id, title, command}]` | — | buttons in a cue row's menu in the cue-synced reader; the command gets `{workId, partId, language, cue: {start, end, mediaHash, text, a, b}}` |
| `contributes.minimalPairs: [{id, title, file}]` | — | language extensions: data file, §18.7 |

Screens get `media-src alstext:` too, so they can play audio shipped in extensions. `schemas/extension.schema.json`,
`sdk/alstroemeria.d.ts` and `sdk/panel.js` cover all of the above.

### 18.3 Audio decoding and transcription

- **`crates/alst-audio`** (new, no Tauri): decoding with `symphonia` (MPL-2.0; MP3, AAC/M4A, FLAC, Vorbis, WAV, ALAC in MP4,
  MKV, Ogg), resampling with `rubato` (MIT) to mono at a given rate, seeking to `from_ms`. Opus is not decoded (no symphonia
  decoder); such files report "can't analyse this audio format (Opus); convert it to MP3 or M4A". PCM requests are capped at
  15 minutes per call so memory stays bounded (15 min at 16 kHz f32 ≈ 58 MB).
- **Transcriber point:** a part with `media_hash` and no `timing` shows "Transcribe" in the reader (and the library's work menu)
  when an active extension contributes a transcriber for the work's language (`"*"` = any). The host calls the worker's
  `transcribe({job, mediaHash, language, from?, to?})`, which returns `{cues: [{start, end, text}], engine}`; progress goes
  through `alst.progress` to a progress row with Cancel in the reader and a badge in the library. No timeout.
- **Writing the result** (`alst-core::store::set_transcript(work_id, media_hash, cues)`): the work's parts for that media file are
  replaced by parts built as in §8.2 (≈ 5000 characters, cut at cue boundaries, `timing` v1). Part ids derive from
  `(work_id, media_hash, index)` (§9.1), so two devices that transcribe the same file converge part by part; parts left over
  from a longer earlier version are deleted. Term statuses are untouched (they belong to terms, not parts).
- **Audio-only imports:** podcast episodes without a transcript (§6.9.10) and audio/video files without subtitles are now
  importable as a work with one part per file (`media_hash`, empty text, no timing), ready to transcribe.

### 18.4 Recording

- `alst.ui.record` is served by the main window, never inside a sandboxed frame: `getUserMedia({audio})` → an `AudioWorklet`
  that downmixes and resamples to 16 kHz mono → 16-bit PCM chunks to the core → a WAV file. While it records, the host shows
  its own overlay (a red bar with the extension's name, a level meter, elapsed time and Stop), so no extension can record
  unseen. It stops at `maxMs` (≤ 60 s) or Stop.
- Platform needs: macOS `NSMicrophoneUsageDescription` in Info.plist; Android `RECORD_AUDIO` in the manifest, asked at first use,
  and the WebView's permission request granted for audio capture; Windows and Linux use the webview's own handling. **If a
  platform's webview cannot capture** (checked in step 1 of M11), that platform records in the core with `cpal`
  (Apache-2.0) behind the same API; record the outcome in §18.10.
- **Storage:** `<app-data>/recordings/<extension id>/<id>.wav`, listed in a local table (migration `0008_practice.sql`):
  `local_recordings(id, extension_id, created_at, duration_ms, source json, bytes)`. Not synced and not in the media store.
  Screens play them through `alstmedia://rec/<id>` (same protocol, `rec/` prefix, only for the extension that owns them).

### 18.5 Pitch contours and comparison (`alst-audio`)

- **Contour:** YIN pitch tracking (own implementation; 40 ms window, 10 ms hop, 60–500 Hz, threshold 0.15), a voicing decision
  from the YIN dip and the frame level, 5-frame median smoothing; frame level in dB. Contours of media cues are cached in
  memory per `(hash, from, to)`.
- **Compare** (`native`, `user`): each voiced pitch value becomes semitones from that speaker's median, so voices of different
  pitch compare fairly. Leading and trailing silence is trimmed (level more than 35 dB below the peak). Dynamic time warping
  (Sakoe–Chiba band 20 %) aligns the two on level, voicing and pitch. Returns the aligned contours for drawing and:
  - **intonation** — correlation of the aligned semitone contours over frames voiced in both, mapped to 0–100;
  - **rhythm** — how far the warping path strays from the diagonal, plus the ratio of total speaking times, mapped to 0–100;
  - **overall** — their mean.
  Scores are a practice guide, not a pronunciation grade; the screen says so once.
- Tests use synthetic signals: tones and sweeps with known F0, a voiced signal against a time-stretched and pitch-shifted copy
  (high scores), against a reversed contour (low intonation score).

### 18.6 Whisper (`extensions/native-whisper`, MIT)

- A Rust `cdylib` using `whisper-rs` (Unlicense) with whisper.cpp (MIT) compiled in: Metal on macOS, CPU elsewhere, OpenMP off.
  whisper.cpp's voice activity detection with the Silero VAD model (MIT, about 1 MB, shipped in the package) skips silence and
  music, which cuts hallucinated text.
- **Models** (ggml, MIT), downloaded on demand from the whisper.cpp model repository with pinned `sha256` and size:
  `tiny` (q5_1), `base` (q5_1), `small` (q5_1), and `medium` (q5_0, desktop only). Defaults: `small` on desktop, `base` on
  Android. Settings: model, threads, GPU on/off (macOS), VAD on/off; the settings panel shows each model's size, downloads,
  deletes, and a 30-second benchmark that gives "about N minutes per hour of audio" on this device.
- **Transcribing:** PCM is read in chunks of about 10 minutes through `host->pcm`, each chunk cut at the quietest 1 s within the
  last 30 s, timestamps offset back; segments become cues. Language = the work's language id when it is a 2-letter code
  Whisper knows, else auto-detect. Cancel stops between whisper segments.
- **Distribution:** not bundled with the app. A manual CI workflow (`native-extensions.yml`) builds the library for the four
  targets of §18.1 (macOS as a `lipo` universal binary; Android with the NDK, arm64 only), assembles one `.alext`, and uploads it to
  a release tagged `ext-native-whisper-<version>`. The app pins it like language data (`{id, version, url, sha256, size}`,
  §17.3) and Settings → Transcription offers "Install Whisper (≈ N MB)", which downloads it and then runs the normal install
  with the native warning. Installing from a file works too.

### 18.7 Practice module (`extensions/module-practice`, MIT)

A first-party `module` with one screen (tabs: Practice, Stats, Settings) and two cue actions, "Shadow" and "Dictation",
that open the screen at that cue. Permissions: `library:read`, `media:read`, `microphone`, `events:read`.
Picking material: recent works with timing in the active language (`alst.library.works({timed: true})`), then a part;
the activity walks its cues in order, with previous/next and "Open in reader".

- **Shadowing:** mode "listen, then repeat" (default) or "speak along" (records while the cue plays; headphones advised).
  Native speed 0.75×/1×. Per cue: play native, record, play back yours or both one after the other; a chart draws both aligned
  pitch contours (native solid, yours dashed, level as a faint band) with the three scores. Settings: mode, speed, auto-advance,
  keep the last 3 recordings per cue (or 1, or none after leaving the cue), "Delete all recordings" with the space used.
- **Dictation:** the cue plays (replays counted); the user types what they heard; Check shows a word-level diff against the
  cue text. Both texts go through the language's tokenizer (`alst.core.tokenize`); a word counts as right when its normalized
  form matches or, where the tokenizer gives readings (Japanese), the readings match after katakana→hiragana, so kana answers
  for kanji words count. Punctuation, case and width are ignored. Languages without spaces also show a character diff. Score =
  right words / cue words.
- **Minimal pairs:** language extensions contribute sets: `{sets: [{id, title, description, items: [{a, b, glossA?, glossB?,
  audioA?, audioB?}]}]}` (audio paths relative to the extension). A round is 20 items, weighted toward items missed before: one
  of the two words plays (shipped audio if present, else TTS), the user picks A or B, then can replay both. Sets that need
  recorded audio (for example Japanese pitch-accent pairs) set `"needsAudio": true` and are hidden without it.
  First-party sets (about 20 items each, written for M11): **es** r/rr, stress (papa/papá; término/termino/terminó as pairs),
  n/ñ; **ja** long vowels, geminate っ, ん before a vowel; **ko** plain/tense/aspirated stops and affricates (달/딸/탈), ㅓ/ㅗ.
- **Sound** goes through one gate, `player.js`: each request (a cue, a recording, both, a word) replaces the one before, and plays only while it is the
  current one and the screen and the window are in view, checked again each time something has loaded or ended. Leaving, another cue, part, tab or
  language ends it; leaving while recording drops the try. During Quiet (or before the app has said that it is off) the word of a round isn't said by
  itself: the learner presses Play, and answers after that.
- **TTS** (`alst.tts.*`): desktop uses the webview's `speechSynthesis`; Android uses a small Kotlin plugin over
  `android.speech.tts.TextToSpeech` (the Android WebView has no `speechSynthesis`). When no voice exists for the language, the
  activity explains where to add one (macOS Spoken Content, Windows speech language packs, Android "Speech services" language
  data). Linux may have none (WebKitGTK); then only sets with audio work.
- **Results** are the module's own events (synced, §4.3): `module.practice/shadow {workId, partId, cue: {start, end},
  scores: {intonation, rhythm, overall}, ms}`, `module.practice/dictation {workId, partId, cue, accuracy, replays}`,
  `module.practice/pairs {language, set, item, played, chosen, correct}`. **Stats:** minutes practised per day, shadowing scores
  over time, dictation accuracy, minimal-pair accuracy per set.

### 18.8 Repository and licences

New: `crates/alst-audio`, `extensions/native-whisper` (its Rust crate is outside the workspace's default members so
`cargo test --workspace` does not build whisper.cpp; it has its own CI job), `extensions/module-practice`,
`sdk/native/` (header and helper crate, MIT), the Android TTS plugin under `src-tauri`. New dependencies: `libloading` (ISC),
`symphonia` (MPL-2.0), `rubato` (MIT), `whisper-rs` (Unlicense) / whisper.cpp (MIT, extension only), `cpal` (Apache-2.0, only
if §18.4's fallback is needed). Whisper and Silero models are MIT; their licences ship in the extension package.

### 18.9 Out of scope for M11

iOS (M10, postponed); forced alignment of existing untimed transcripts; word-level timestamps; speaking prompts with
transcription of the user's speech; live (streaming) transcription; diarization; per-phoneme pronunciation scoring; Opus
decoding in the core; linking practice results to SRS scheduling; a store or catalogue for third-party native extensions.

### 18.10 Implementation notes (M11)

Written by the build: the step 1 spike results (microphone capture and native loading per platform), and what the build
settled beyond §18.1–18.9.

**Step 1 (spikes).**
- *Native loading, macOS:* a trivial `cdylib` (only `alst_native_abi`) built by `cargo` (ad-hoc signed by the linker on arm64, not notarised) loads
  through `libloading` from an arbitrary folder in a process that is not hardened. **Android:** *not yet verified on the Galaxy* (needs an install
  the user approves). **Windows, Linux:** unverified here (no CI or VM yet); `libloading` is the standard route on both.
- *Microphone capture, macOS:* wry 0.57's WKWebView delegate answers `requestMediaCapturePermission` with the system prompt when the app sets no
  permission handler (our case), so `getUserMedia` works once Info.plist has `NSMicrophoneUsageDescription`. **Not yet run in the app.**
  *Android:* wry's `RustWebChromeClient` already requests `RECORD_AUDIO` + `MODIFY_AUDIO_SETTINGS` at runtime on `RESOURCE_AUDIO_CAPTURE`
  when the manifest declares them. **Not yet run on the Galaxy.** `cpal` is *not* added until a platform fails.

**Native tier (built).**
- A native extension's manifest `runtime` has `libraries` (key → path; keys `macos-universal`, `macos-aarch64`, `macos-x86_64`, `windows-x86_64`,
  `windows-aarch64`, `linux-x86_64`, `linux-aarch64`, `android-arm64`); an exact `<os>-<arch>` key wins over `macos-universal`. The package check
  requires every listed library to be in the `.alext`. No library for the device (or iOS) → "not available on this device".
- Libraries are loaded once and never unloaded. Two library files with the same path share statics, so each extension has its own file.
  `Natives::stop` (disable, uninstall) runs `alst_native_shutdown` once; the extension is unusable until restart.
- **Approvals are per device** (`local_native_approvals`, migration `0008_practice.sql`). Installing from a file (after the red warning and a ticked
  "I trust…" box) approves; a package that arrives by sync is installed but **blocked** ("needs your confirmation on this device") until the user
  allows it in the Extensions screen; a crash record also blocks ("crashed the app during <method>; enable to try again"). `Registry::blocked`
  feeds `active_manifest`, the resolver and `ExtInfo.blocked`. Extension *enabled* state is synced; approval is not.
- `host->call` refuses `ui.*`, `native.*` and `reader.*`. Jobs: the worker's own job number is mapped to the core's; `ext:progress` events carry the
  worker's number back; `native.cancel` also stops a `files.download`.
- `alst.files.download` keeps a `.part` file and resumes with `Range`; a finished file that already matches `sha256` makes no request; a cut
  connection with a declared `size` leaves the part for a retry.
- `migration 0008` also holds `local_recordings` (step 6 uses it).

**Audio (built).** `alst-audio` uses `rubato 0.16` (plain `Vec` API; 5.x would add `audioadapter-buffers`). The decoder's own sample rate wins over the
container's (an ALAC file made by `afconvert` disagrees with its MP4 header). Contours: `0` = unvoiced; an isolated voiced frame without a voiced
neighbour is dropped; digital silence or peaks under -55 dB have nothing to compare. Intonation = max(r, 0) × 100 (a reversed contour scores ~0,
an unrelated one ~0); rhythm = 100 × (½ path straightness + ½ speaking-time ratio). `alst.audio.contour` is limited to 2 minutes per source.

**Transcription (built).**
- `contributes.transcribers` needs `media:read` (checked when the manifest is read). `transcribe` and `cancelTranscribe` are worker hooks; the
  `transcribe` call has no timeout and a failure does **not** mark the extension errored (the user's Cancel is a rejection too). `alst.progress`
  reports against the `job` the hook received. The UI keeps jobs by media hash (`ui/src/lib/ext/transcribe.svelte.ts`); the reader shows the
  Transcribe row for a part with present audio and no text, the library the note "Transcribing…".
- `alst-pack::sources::Env::set_transcript` cleans the cues (whitespace folded, empty ones dropped, sorted), groups them with `alst-text`'s
  `into_parts(…, 5000)` and calls `alst-core::store::set_transcript(work_id, media_hash, parts)`: the grouping stays out of `alst-core`
  (which cannot depend on `alst-text`), so the store takes built parts. New parts take the place of the old ones in the work's order
  (`idx` from the first replaced part; later parts of other media in the same work are not shifted). Every column of a part is written with one
  clock, so text and timing never come from two devices. Known gap: two devices that transcribe the same file with *different part counts*
  converge, but the result can mix the newer device's parts with the other device's extra tail; transcribing again replaces all of them.
- `alst.audio.duration({media})` (needs `media:read`) was added for libraries that report progress; `host->call` reaches `audio.*` too.
- Audio-only imports: a file with no subtitles (Library → Add → Audio or video, subtitle optional), a direct media URL without a transcript URL and a podcast
  episode without a transcript in its feed become one part with `media_hash`, empty text and no timing.

**Whisper (built).**
- `extensions/native-whisper` has no `extension.json` at its root (the app embeds `extensions/*` as bundled extensions): the package lives in
  `package/`, and the registry skips a bundled folder that has a `package/` and no manifest. Its build output goes to `target/native-whisper`.
- whisper.cpp's own VAD is used (`enable_vad` + `set_vad_model_path`) instead of a separate pass. The Silero model is shipped in the package
  (`models/ggml-silero-v5.1.2.bin`, added by `scripts/build-native-whisper.mjs assemble` after a sha256 check) and found through the new
  `extDir` key of `alst_native_init`'s config (the extension's read-only folder); models downloaded with `alst.files.download` live in `dataDir`.
- Settings are the extension's own options (storage, edited on its screen), not `contributes.settings`. The screen is part of Settings → Transcription.
  A library receives model file names only, never paths.
- Models are pinned in `package/main.js` (sizes and sha256 from the Hugging Face API): tiny-q5_1 32,152,673 B, base-q5_1 59,707,625 B,
  small-q5_1 190,085,487 B, medium-q5_0 539,212,467 B (desktop only).
- Android: whisper-rs-sys links `c++_shared`; `extensions/native-whisper/build.rs` puts an empty `libc++_shared.a` first in the link path and links
  with `-static-libstdc++` so the library needs no extra file.
- **Settings → Transcription** is one screen: what it is for, the transcribers' own screens inline (models, options), and it installs pinned native extensions (`crates/alst-ext/native-pins.json`; `sha256` and `size`
  stay empty until the release is published, and the screen then says "not published yet" and points at Install from file).

**Recording, library and practice (built).**
- `alst.ui.record` is served by the main window (`ui/src/lib/ext/record.svelte.ts`): `getUserMedia` (mono, echo cancellation, noise suppression and AGC
  off, so pitch is not touched) → `public/recorder-worklet.js` (an `AudioWorklet` loaded from the app's own origin: the CSP has no `blob:` script source;
  a `ScriptProcessorNode` is the fallback) → 16 kHz 16-bit PCM → one WAV → `recording_save` (a Tauri command the UI host calls with the asking
  extension's id; the core checks the manifest's `microphone` permission and that the file is a recorder-made WAV: 16 kHz, mono, 16-bit, ≤ 61 s).
  The PCM is held in memory until Stop (at most 60 s ≈ 1.9 MB) and sent once, not chunked. A permission is also needed in the manifest of the
  extension (`microphone` is shown with a warning on install). macOS: `src-tauri/Info.plist` has `NSMicrophoneUsageDescription`. Android:
  `RECORD_AUDIO` and `MODIFY_AUDIO_SETTINGS` are in the manifest; wry's `RustWebChromeClient` asks at first use.
- `alstmedia://…/rec/<id>` serves a recording (ranges supported). The id is a UUIDv7, so unguessable; when the request's `Referer` names an
  extension (`alstext://<id>/…`), it must be the owner, else 403. `audio.recordings.list/delete/deleteAll/usage` act on the caller's own rows only.
- New methods beyond §18.2: `alst.library.parts({workId})` (parts with `timed`), `alst.core.tokenize(language, text)` (open to every extension:
  it only works on the text it is given; `reading` is the hiragana reading for Japanese), `alst.audio.duration({media})`.
  `alst.extensions.contributions` returns `{extensionId, item}` from the core and the UI host adds `baseUrl` (the URL form differs by platform).
  Screens relay `alst.*` calls like panels; the screen CSP's `media-src` now includes `alstext:`.
- `alst.tts`: desktop uses `speechSynthesis` in the main window; the Android bridge is `AlstTts.kt` registered with `addJavascriptInterface` next to the
  existing `AlstAndroid` bridge (simpler than a Tauri plugin; it is the same `TextToSpeech` class). The Android manifest declares the `TTS_SERVICE`
  query that Android 11+ needs. `speak` resolves when the speech ends.
- `module.practice`: pure logic in `lib.js` (Vitest), the screen in `screen.js`. Options live in the module's storage. Recordings of a cue are
  tagged `source.cueKey` (and by the line's place in the text, which stays when its times are corrected, §8.6) and pruned to the newest 3 or 1; with "none" the one just made is kept until the user leaves the cue (or the
  part), then deleted. Minimal-pair data: `extensions/lang-{es,ja,ko}/minimal-pairs.json`, declared by
  `contributes.minimalPairs`; language extensions are data only and may contribute them. Set sizes: es 16/20/17, ja 17/16/12, ko 20/16 pairs.
  The pair lists were written for M11 and have **not been reviewed by native speakers**. The pitch-accent set that needs recorded audio
  (`needsAudio`) is supported by the format and hidden when no item has audio; none ships.
