-- Words learned from the user's own edits, and folders that new meetings go to by their title.
ALTER TABLE dictionary ADD COLUMN learned INTEGER NOT NULL DEFAULT 0;

CREATE TABLE folder_rules (
  id TEXT PRIMARY KEY,
  folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  title TEXT NOT NULL                   -- compared without regard to case
);
