CREATE TABLE notifications (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id),
  request_id INTEGER NOT NULL REFERENCES requests(id),
  kind TEXT NOT NULL CHECK (kind IN ('submitted', 'replied', 'status', 'info_requested', 'closed')),
  status TEXT NOT NULL, -- the request's status after the change
  created_at INTEGER NOT NULL DEFAULT (unixepoch()),
  read_at INTEGER
);

CREATE INDEX notifications_by_user ON notifications (user_id, id);

-- Every status change writes a history row, so notifications hang off that.
-- Officers: a new submission, or a student's reply.
CREATE TRIGGER notify_officers AFTER INSERT ON request_events
WHEN NEW.to_status = 'sent' OR (NEW.from_status = 'needs_info' AND NEW.to_status = 'under_review')
BEGIN
  INSERT INTO notifications (user_id, request_id, kind, status)
  SELECT o.user_id, r.id, iif(NEW.to_status = 'sent', 'submitted', 'replied'), NEW.to_status
  FROM requests r
  JOIN officers o ON o.department_id = r.department_id
  JOIN users u ON u.id = o.user_id
  WHERE r.id = NEW.request_id AND u.disabled = 0;
END;

-- The student: any change made by someone else.
CREATE TRIGGER notify_student AFTER INSERT ON request_events
WHEN NEW.to_status IN ('seen', 'under_review', 're_marking', 'needs_info', 'closed')
BEGIN
  INSERT INTO notifications (user_id, request_id, kind, status)
  SELECT r.student_id, r.id,
    iif(NEW.to_status = 'needs_info', 'info_requested', iif(NEW.to_status = 'closed', 'closed', 'status')),
    NEW.to_status
  FROM requests r
  WHERE r.id = NEW.request_id AND r.student_id <> NEW.actor_id;
END;
