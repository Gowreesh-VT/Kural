CREATE TABLE transcripts (              -- one per processing run
  id TEXT PRIMARY KEY,
  meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
  state TEXT NOT NULL CHECK (state IN ('building','active','old','failed')),
  engine TEXT NOT NULL,                 -- model name and version
  stop_seq INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX one_active_transcript
  ON transcripts(meeting_id) WHERE state = 'active';

CREATE TABLE chunks (                   -- background work
  id TEXT PRIMARY KEY,
  transcript_id TEXT NOT NULL REFERENCES transcripts(id) ON DELETE CASCADE,
  segment_id TEXT NOT NULL REFERENCES segments(id) ON DELETE CASCADE,
  track TEXT NOT NULL CHECK (track IN ('mic','system')),
  start_ms INTEGER NOT NULL,
  end_ms INTEGER NOT NULL,
  state TEXT NOT NULL DEFAULT 'pending'
    CHECK (state IN ('pending','running','done','failed')),
  result_json TEXT,
  attempts INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE speakers (                 -- one voice within one transcript
  id TEXT PRIMARY KEY,
  transcript_id TEXT NOT NULL REFERENCES transcripts(id) ON DELETE CASCADE,
  label TEXT NOT NULL,                  -- "Speaker 2"
  hidden INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE lines (
  seq INTEGER PRIMARY KEY,              -- fixed row number for the search index
  id TEXT NOT NULL UNIQUE,
  transcript_id TEXT NOT NULL REFERENCES transcripts(id) ON DELETE CASCADE,
  speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
  track TEXT NOT NULL CHECK (track IN ('mic','system')),
  start_ms INTEGER NOT NULL,
  end_ms INTEGER NOT NULL,
  original_text TEXT NOT NULL,          -- never changed after processing
  text TEXT NOT NULL,                   -- after echo hiding, dictionary and edits; stored as NFC
  words_json TEXT,                      -- word times and confidence, if available
  flag TEXT CHECK (flag IN ('retry','unclear')), -- TRN-6, TRN-10
  echo INTEGER NOT NULL DEFAULT 0,      -- 1 = the whole line is echo, so hide it
  overlap INTEGER NOT NULL DEFAULT 0,
  edited INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER
);

CREATE INDEX idx_lines_transcript ON lines(transcript_id, start_ms);
CREATE INDEX idx_speakers_transcript ON speakers(transcript_id);
CREATE INDEX idx_chunks_state ON chunks(state);
CREATE INDEX idx_chunks_transcript ON chunks(transcript_id);
