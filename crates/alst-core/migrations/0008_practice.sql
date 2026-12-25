-- Native extensions and practice tools (SPEC §18). Both tables are device-local and never synced (SPEC §4.1):
-- which native extensions the user confirmed on THIS device, and the shadowing recordings made on it.
CREATE TABLE local_native_approvals (
  id TEXT PRIMARY KEY,
  version TEXT NOT NULL,
  approved_at INTEGER NOT NULL
);

CREATE TABLE local_recordings (
  id TEXT PRIMARY KEY,
  extension_id TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL,
  source TEXT NOT NULL DEFAULT '{}',
  bytes INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX local_recordings_ext ON local_recordings(extension_id, created_at);
