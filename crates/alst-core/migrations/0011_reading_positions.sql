-- Where the learner is in each work (SPEC §4.6). The id is the work's, so every device writes the same row.
-- All columns but created_at are always written together, with one clock: the latest reading wins as a whole.
CREATE TABLE reading_positions (
  id TEXT PRIMARY KEY, -- works.id
  created_at INTEGER NOT NULL,
  deleted INTEGER NOT NULL DEFAULT 0,
  part_id TEXT NOT NULL,
  pos INTEGER NOT NULL DEFAULT 0, -- UTF-16 offset in the part's text of the first word on screen
  media_ms INTEGER, -- playback time in the part's file
  finished INTEGER NOT NULL DEFAULT 0,
  read_at INTEGER NOT NULL -- ms
);
