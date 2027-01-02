-- How many AI drafts each student used per UTC day.
CREATE TABLE ai_drafts (
  user_id INTEGER NOT NULL REFERENCES users(id),
  day TEXT NOT NULL,
  used INTEGER NOT NULL,
  PRIMARY KEY (user_id, day)
);
