-- Folders, tags, notes, stars and the people invited to a meeting.
CREATE TABLE folders (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  deleted_at INTEGER                    -- its meetings show no folder; allows undo
);

ALTER TABLE meetings ADD COLUMN folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL;
ALTER TABLE meetings ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE meetings ADD COLUMN invited_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE meetings ADD COLUMN notes TEXT NOT NULL DEFAULT '';

CREATE TABLE moments (                  -- stars, by time, so a new transcript keeps them
  id TEXT PRIMARY KEY,
  meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
  track TEXT CHECK (track IN ('mic','system')), -- NULL when it was set during the call
  at_ms INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  deleted_at INTEGER
);

CREATE INDEX idx_moments_meeting ON moments(meeting_id);
CREATE INDEX idx_meetings_folder ON meetings(folder_id);
