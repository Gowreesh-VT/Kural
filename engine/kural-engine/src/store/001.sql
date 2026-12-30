CREATE TABLE meetings (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  source_app TEXT,
  capture_mode TEXT CHECK (capture_mode IN ('app','browser','all','mic_only')),
  started_at INTEGER NOT NULL,          -- UTC, ms
  ended_at INTEGER,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL CHECK (state IN
    ('recording','paused','stopping','processing','ready','failed')),
  error_code TEXT,
  stop_seq INTEGER NOT NULL DEFAULT 0,  -- goes up by 1 at every stop
  audio_deleted_at INTEGER,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER                    -- in Trash when set
);

CREATE TABLE segments (                 -- one per start or resume
  id TEXT PRIMARY KEY,
  meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  offset_ms INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  UNIQUE (meeting_id, position)
);

CREATE TABLE audio_files (              -- where each file sits on the timeline
  id TEXT PRIMARY KEY,
  segment_id TEXT NOT NULL REFERENCES segments(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('mic','system','mic_clean','archive')),
  path TEXT NOT NULL,                   -- relative to the meeting folder
  start_ms INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE spans (                    -- gaps, hidden echo, music
  id TEXT PRIMARY KEY,
  segment_id TEXT NOT NULL REFERENCES segments(id) ON DELETE CASCADE,
  track TEXT NOT NULL CHECK (track IN ('mic','system')),
  kind TEXT NOT NULL CHECK (kind IN ('gap','echo','music')),
  reason TEXT NOT NULL,                 -- a fixed code such as 'sleep'; never transcript text
  start_ms INTEGER NOT NULL,
  end_ms INTEGER NOT NULL
);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE INDEX idx_files_segment ON audio_files(segment_id);
CREATE INDEX idx_spans_segment ON spans(segment_id);
