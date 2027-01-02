-- Each "Try the demo" visitor gets a private department in this school.
INSERT INTO schools (name) VALUES ('ScoreTrail Demo');
INSERT INTO faculties (school_id, name)
  SELECT id, 'Demo Faculty' FROM schools WHERE name = 'ScoreTrail Demo';

CREATE TABLE demos (
  department_id INTEGER PRIMARY KEY REFERENCES departments(id),
  student_id INTEGER NOT NULL REFERENCES users(id),
  officer_id INTEGER NOT NULL REFERENCES users(id),
  created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
