CREATE TABLE people (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,                   -- may repeat; see NAM-12
  note TEXT,
  is_me INTEGER NOT NULL DEFAULT 0,
  merged_into TEXT REFERENCES people(id) ON DELETE CASCADE, -- hidden when set; allows undo
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

ALTER TABLE speakers ADD COLUMN person_id TEXT REFERENCES people(id) ON DELETE SET NULL;
ALTER TABLE speakers ADD COLUMN name_source TEXT
  CHECK (name_source IN ('user','window','voice','remaining'));
ALTER TABLE speakers ADD COLUMN confidence REAL;
ALTER TABLE speakers ADD COLUMN merged_into TEXT; -- the speaker it was joined to, when hidden
ALTER TABLE speakers ADD COLUMN remember_at INTEGER; -- when the user agreed to save this voice (CON-4)
ALTER TABLE speakers ADD COLUMN voice_failed INTEGER NOT NULL DEFAULT 0; -- not enough clear sound
ALTER TABLE speakers ADD COLUMN suggest_json TEXT; -- [[person id, likeness], …], never vectors

ALTER TABLE lines ADD COLUMN moved INTEGER NOT NULL DEFAULT 0; -- the user chose its speaker

CREATE TABLE voice_prints (
  id TEXT PRIMARY KEY,
  person_id TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
  model TEXT NOT NULL,
  vector BLOB NOT NULL,                 -- encrypted
  consent_at INTEGER NOT NULL,          -- when the user confirmed (CON-4)
  source_meeting_id TEXT REFERENCES meetings(id) ON DELETE SET NULL,
  source_speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL, -- for NAM-8, NAM-9
  created_at INTEGER NOT NULL
);

CREATE TABLE changes (                  -- undo history
  id INTEGER PRIMARY KEY,
  meeting_id TEXT REFERENCES meetings(id) ON DELETE CASCADE,
  person_id TEXT REFERENCES people(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,                   -- 'assign_speaker', 'merge_people', …
  before_json TEXT NOT NULL,            -- ids and old values; never voice vectors
  after_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  undone_at INTEGER
);

CREATE INDEX idx_speakers_person ON speakers(person_id);
CREATE INDEX idx_prints_person ON voice_prints(person_id);
