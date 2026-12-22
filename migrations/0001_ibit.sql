-- Removes the temporary test table
DROP TABLE IF EXISTS ping;

CREATE TABLE schools (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);

CREATE TABLE faculties (
  id INTEGER PRIMARY KEY,
  school_id INTEGER NOT NULL REFERENCES schools(id),
  name TEXT NOT NULL,
  UNIQUE (school_id, name),
  UNIQUE (id, school_id)
);

CREATE TABLE departments (
  id INTEGER PRIMARY KEY,
  school_id INTEGER NOT NULL,
  faculty_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  closes_at INTEGER, -- reporting window, Unix seconds; NULL = closed
  UNIQUE (faculty_id, name),
  UNIQUE (id, school_id),
  FOREIGN KEY (faculty_id, school_id) REFERENCES faculties(id, school_id)
);

CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  school_id INTEGER NOT NULL REFERENCES schools(id),
  role TEXT NOT NULL CHECK (role IN ('admin', 'officer', 'student')),
  email TEXT NOT NULL COLLATE NOCASE UNIQUE,
  name TEXT NOT NULL,
  google_sub TEXT UNIQUE, -- set at first sign-in
  disabled INTEGER NOT NULL DEFAULT 0 CHECK (disabled IN (0, 1)),
  UNIQUE (id, school_id)
);

CREATE TABLE students (
  user_id INTEGER PRIMARY KEY,
  school_id INTEGER NOT NULL,
  department_id INTEGER NOT NULL,
  reg_number TEXT NOT NULL,
  level INTEGER NOT NULL CHECK (level > 0),
  UNIQUE (school_id, reg_number),
  UNIQUE (user_id, school_id),
  FOREIGN KEY (user_id, school_id) REFERENCES users(id, school_id),
  FOREIGN KEY (department_id, school_id) REFERENCES departments(id, school_id)
);

CREATE TABLE officers (
  user_id INTEGER PRIMARY KEY,
  school_id INTEGER NOT NULL,
  department_id INTEGER NOT NULL,
  email_opt_out INTEGER NOT NULL DEFAULT 0 CHECK (email_opt_out IN (0, 1)),
  FOREIGN KEY (user_id, school_id) REFERENCES users(id, school_id),
  FOREIGN KEY (department_id, school_id) REFERENCES departments(id, school_id)
);

CREATE TABLE courses (
  id INTEGER PRIMARY KEY,
  department_id INTEGER NOT NULL REFERENCES departments(id),
  code TEXT NOT NULL COLLATE NOCASE,
  title TEXT NOT NULL,
  level INTEGER NOT NULL CHECK (level > 0),
  UNIQUE (department_id, code),
  UNIQUE (id, department_id)
);

CREATE TABLE requests (
  id INTEGER PRIMARY KEY,
  school_id INTEGER NOT NULL,
  department_id INTEGER NOT NULL,
  student_id INTEGER NOT NULL,
  course_id INTEGER NOT NULL,
  level INTEGER NOT NULL, -- student's level when created
  type TEXT NOT NULL CHECK (type IN ('missing_result', 'result_review')),
  reason TEXT NOT NULL,
  letter TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN
    ('draft', 'sent', 'seen', 'under_review', 're_marking',
     'needs_info', 'closed', 'withdrawn')),
  verdict TEXT CHECK (verdict IN
    ('found_recorded', 'not_found', 'no_error', 'score_corrected',
     'remarked_changed', 'remarked_unchanged', 'declined')),
  verdict_note TEXT, -- next step, or why declined
  corrected_score INTEGER CHECK (corrected_score BETWEEN 0 AND 100),
  created_at INTEGER NOT NULL DEFAULT (unixepoch()),
  updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
  submitted_at INTEGER,
  closed_at INTEGER,
  -- closed requests have a verdict, others do not
  CHECK ((status = 'closed') = (verdict IS NOT NULL)),
  -- the verdict must fit the request type
  CHECK (verdict IS NULL OR verdict = 'declined'
    OR (type = 'missing_result' AND verdict IN ('found_recorded', 'not_found'))
    OR (type = 'result_review' AND verdict IN
      ('no_error', 'score_corrected', 'remarked_changed', 'remarked_unchanged'))),
  -- a score is present exactly when it changed
  CHECK ((corrected_score IS NOT NULL) =
    (COALESCE(verdict, '') IN ('score_corrected', 'remarked_changed'))),
  CHECK (COALESCE(verdict, '') NOT IN ('not_found', 'declined')
    OR COALESCE(verdict_note, '') <> ''),
  CHECK (status <> 're_marking' OR type = 'result_review'),
  FOREIGN KEY (department_id, school_id) REFERENCES departments(id, school_id),
  FOREIGN KEY (student_id, school_id) REFERENCES students(user_id, school_id),
  FOREIGN KEY (course_id, department_id) REFERENCES courses(id, department_id)
);

-- One open request per student per course
CREATE UNIQUE INDEX one_open_request ON requests (student_id, course_id)
  WHERE status NOT IN ('closed', 'withdrawn');

CREATE INDEX requests_by_department ON requests (department_id, status);

CREATE TABLE request_events (
  id INTEGER PRIMARY KEY,
  request_id INTEGER NOT NULL REFERENCES requests(id),
  actor_id INTEGER NOT NULL REFERENCES users(id),
  from_status TEXT,
  to_status TEXT NOT NULL,
  note TEXT,
  created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE INDEX events_by_request ON request_events (request_id);
