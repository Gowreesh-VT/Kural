-- Search. `lines_fts` holds what was said. `lines_latin` holds the Tanglish spelling of lines
-- with Tamil in them, only so that "panren" finds பண்றேன்; it is never shown or exported.
-- The engine provides kural_tanglish().
CREATE VIRTUAL TABLE lines_fts USING fts5(
  text, content='lines', content_rowid='seq', tokenize='trigram'
);
INSERT INTO lines_fts(lines_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO lines_fts(lines_fts) VALUES ('rebuild');

CREATE VIRTUAL TABLE lines_latin USING fts5(text, tokenize='trigram');
INSERT INTO lines_latin(lines_latin, rank) VALUES ('secure-delete', 1);
INSERT INTO lines_latin(rowid, text)
  SELECT seq, kural_tanglish(text) FROM lines WHERE kural_tanglish(text) != text;

CREATE TRIGGER lines_ai AFTER INSERT ON lines BEGIN
  INSERT INTO lines_fts(rowid, text) VALUES (new.seq, new.text);
  INSERT INTO lines_latin(rowid, text)
    SELECT new.seq, kural_tanglish(new.text) WHERE kural_tanglish(new.text) != new.text;
END;
CREATE TRIGGER lines_ad AFTER DELETE ON lines BEGIN
  INSERT INTO lines_fts(lines_fts, rowid, text) VALUES ('delete', old.seq, old.text);
  DELETE FROM lines_latin WHERE rowid = old.seq;
END;
CREATE TRIGGER lines_au AFTER UPDATE OF text ON lines WHEN old.text != new.text BEGIN
  INSERT INTO lines_fts(lines_fts, rowid, text) VALUES ('delete', old.seq, old.text);
  INSERT INTO lines_fts(rowid, text) VALUES (new.seq, new.text);
  DELETE FROM lines_latin WHERE rowid = old.seq;
  INSERT INTO lines_latin(rowid, text)
    SELECT new.seq, kural_tanglish(new.text) WHERE kural_tanglish(new.text) != new.text;
END;

CREATE TRIGGER lines_original BEFORE UPDATE OF original_text ON lines
WHEN old.original_text != new.original_text BEGIN
  SELECT RAISE(ABORT, 'original_text never changes');
END;

CREATE TABLE dictionary (
  id TEXT PRIMARY KEY,
  term TEXT NOT NULL,
  misheard_json TEXT NOT NULL DEFAULT '[]'
);

-- Edits that don't fit the newest transcript, which waits for the user's answer.
-- -1 = the user said to use it anyway.
ALTER TABLE meetings ADD COLUMN lost_edits INTEGER NOT NULL DEFAULT 0;

CREATE INDEX idx_lines_speaker ON lines(speaker_id);
