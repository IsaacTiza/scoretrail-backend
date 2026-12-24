INSERT INTO schools (id, name) VALUES (1, 'Example University');
INSERT INTO faculties (id, school_id, name) VALUES (1, 1, 'Faculty of Science');
INSERT INTO departments (id, school_id, faculty_id, name, closes_at)
  VALUES (1, 1, 1, 'Computer Science', unixepoch() + 2592000);

INSERT INTO users (id, school_id, role, email, name) VALUES
  (1, 1, 'officer', 'officer@example.edu', 'Test Officer'),
  (2, 1, 'student', 'student@example.edu', 'Test Student');
INSERT INTO officers (user_id, school_id, department_id) VALUES (1, 1, 1);
INSERT INTO students (user_id, school_id, department_id, reg_number, level)
  VALUES (2, 1, 1, 'EX/CS/001', 300);

INSERT INTO courses (department_id, code, title, level) VALUES
  (1, 'CSC301', 'Operating Systems', 300),
  (1, 'CSC303', 'Database Systems', 300);