# ScoreTrail API (core flow)

Source of truth for the frontend. **Status (30 Dec 2026):** auth, student courses, all student request routes and all officer request routes are built. Officer courses added 1 Jan 2027. Limits: `reason` and `note` 2000 bytes, `letter` 5000 bytes.

## Basics
- Base path: `/api`. The React build is served by the same Worker (same origin), so there is no CORS.
- Development: proxy `/api` in Vite to `http://localhost:8787`.
- JSON in and out. Send `Content-Type: application/json` when there is a body.
- IDs are integers. Times are Unix seconds (UTC). Missing values are `null`.
- Records belonging to another student, department or school return `404`.

## Auth and cookies
- Cookie `session`: `HttpOnly; Secure; SameSite=Lax; Path=/`. The browser sends it automatically.
- Writes are rejected if the `Origin` header is not the app (or `http://localhost:5173` in development).
- The frontend uses Google Identity Services and sends the ID token it receives.

| Route | Body | Success |
|---|---|---|
| `POST /api/auth/google` | `{"credential":"<Google ID token>","reg_number":null}` | `200` User, sets cookie |
| `POST /api/auth/logout` | none | `204` |
| `GET /api/me` | none | `200` User |

Sessions last 7 days. `GET /api/me` returns `401 not_signed_in` without a valid session and `403 account_disabled` for a disabled user. Logout returns `204` even if already signed out.

Students must send `reg_number` on first sign-in. If the response is `reg_number_required`, ask for it and retry.
`not_listed` means: tell the student to visit their exams officer.

### User
```json
{"id":12,"role":"student","name":"Ada Obi","email":"ada@example.edu",
 "school":{"id":1,"name":"Example University"},
 "department":{"id":3,"name":"Computer Science"},
 "reg_number":"EX/CS/001","level":300,"closes_at":1801000000}
```
`role`: `student`, `officer`, `admin`. `reg_number` and `level` are `null` for staff. `department` is `null` for admins.
The window is open only if `closes_at` is in the future.

## Enums
- `type`: `missing_result`, `result_review`
- `status`: `draft`, `sent`, `seen`, `under_review`, `re_marking` (show "Being re-marked"), `needs_info`, `closed`, `withdrawn`
- `verdict`, missing result: `found_recorded`, `not_found`, `declined`
- `verdict`, result review: `no_error`, `score_corrected`, `remarked_changed`, `remarked_unchanged`, `declined`

## Objects

### Course
```json
{"id":7,"code":"CSC301","title":"Operating Systems","level":300}
```

### Request (lists)
```json
{"id":41,"type":"result_review","status":"under_review",
 "course":{"id":7,"code":"CSC301","title":"Operating Systems","level":300},
 "student":{"name":"Ada Obi","reg_number":"EX/CS/001"},
 "level":300,"verdict":null,"verdict_note":null,"corrected_score":null,
 "created_at":1798000000,"updated_at":1798100000,"submitted_at":1798000500,"closed_at":null}
```

### Request detail
The Request fields plus:
```json
{"reason":"My score is lower than expected.","letter":"Dear Exams Officer, ...",
 "officers":[{"name":"Mr. Bello","email":"bello@example.edu"}],
 "events":[{"from_status":"sent","to_status":"seen","actor_name":"Mr. Bello","note":null,"created_at":1798050000}]}
```

## Student routes (role `student`)

| Route | Body | Allowed when | Success |
|---|---|---|---|
| `GET /api/courses` | | any time | `200 {"courses":[Course]}` |
| `GET /api/requests` | | any time | `200 {"requests":[Request]}` |
| `POST /api/requests` | `{"type","course_id","reason","letter"}` | window open | `201` detail |
| `GET /api/requests/{id}` | | own request | `200` detail |
| `PATCH /api/requests/{id}` | any of `type`, `course_id`, `reason`, `letter` | `draft` | `200` detail |
| `DELETE /api/requests/{id}` | | `draft` | `204` |
| `POST /api/requests/{id}/submit` | | `draft`, window open | `200` detail |
| `POST /api/requests/{id}/withdraw` | | `sent`, `seen`, `under_review`, `needs_info` | `200` detail |
| `POST /api/requests/{id}/copy` | | `withdrawn`, window open | `201` new draft |
| `POST /api/requests/{id}/reply` | `{"note"}` | `needs_info` | `200` detail, now `under_review` |

`reason` is required. `letter` may be empty in a draft but not at submit.
A student can have only one request per course that is not `closed` or `withdrawn`, drafts included.

## Officer routes (role `officer`, own department only)
Officers never see `draft` or `withdrawn` requests.

| Route | Body | Allowed when | Success |
|---|---|---|---|
| `GET /api/officer/requests` | | | `200 {"requests":[Request],"total":0,"page":1}` |
| `GET /api/officer/requests/{id}` | | | `200` detail |
| `POST /api/officer/requests/{id}/open` | | `sent` (no change otherwise) | `200` detail |
| `POST /api/officer/requests/{id}/status` | `{"status"}` | see below | `200` detail |
| `POST /api/officer/requests/{id}/request-info` | `{"note"}` | `seen`, `under_review`, `re_marking` | `200` detail |
| `POST /api/officer/requests/{id}/close` | `{"verdict","verdict_note","corrected_score"}` | `seen`, `under_review`, `re_marking` | `200` detail |

- `status`: `under_review` from `seen`; `re_marking` from `under_review` (result reviews only).
- `verdict_note` is required for `not_found` (next step) and `declined` (reason).
- `corrected_score` (0-100) is required for `score_corrected` and `remarked_changed`, and must be `null` otherwise.

List query, all optional: `tab` (`pending` = sent, seen; `in_progress` = under_review, re_marking, needs_info; `closed`), `level`, `type`, `course_id`, `q` (student name or reg number), `page` (50 per page).

## Errors
```json
{"error":{"code":"window_closed","message":"The reporting window is closed."}}
```

| HTTP | `code` |
|---|---|
| 400 | `invalid_input`, `reg_number_required` |
| 401 | `not_signed_in`, `invalid_token` |
| 403 | `forbidden`, `not_listed`, `account_disabled`, `window_closed` |
| 404 | `not_found` |
| 409 | `invalid_status`, `open_request_exists`, `already_listed`, `course_exists`, `too_many_requests` |
| 429 | `rate_limited` |
| 500 | `server_error` |

## Not in this version
Proof files, signatures, AI letter draft and import, PDF, notifications, bulk updates, admin.

## Officer: window and students (own department)

| Route | Body | Success |
|---|---|---|
| `PUT /api/officer/window` | `{"closes_at": <future Unix seconds> or null}` | `200 {"closes_at"}` |
| `GET /api/officer/students?level&q&page` | | `200 {"students":[Student],"total","page"}` |
| `POST /api/officer/students` | `{"name","email","reg_number","level"}` | `201` Student |
| `PATCH /api/officer/students/{id}` | any of `name`, `email`, `reg_number`, `level`, `disabled` | `200` Student |
| `DELETE /api/officer/students/{id}` | | `204`, disables the account |
| `POST /api/officer/students/move-up` | `{"final_level":400}` | `200 {"moved":12}` |

Student: `{"id","name","email","reg_number","level","signed_in","disabled"}`.
Levels are 100 to 900 in steps of 100. `409 already_listed` means the email or reg number is taken.
Changing the email unlinks the Google account. Restore with `disabled: false`.
Move-up is not repeatable: ask the officer to confirm. Final-level students do not move.

## Officer: courses (own department)

| Route | Body | Success |
|---|---|---|
| `GET /api/officer/courses` | | `200 {"courses":[OfficerCourse]}` |
| `POST /api/officer/courses` | `{"code","title","level"}` | `201` OfficerCourse |
| `PATCH /api/officer/courses/{id}` | any of `code`, `title`, `level`, `hidden` | `200` OfficerCourse |

OfficerCourse is Course plus `hidden` (boolean). Courses are never deleted.
Hidden courses are left out of `GET /api/courses` and cannot be chosen for a new or copied request. Existing requests, drafts included, keep them.
`409 course_exists` means the code is already used in the department.

`429 too_many_requests`: more than 20 sign-in attempts from one IP address in a minute.

## Notifications (students and officers)

| Route | Body | Success |
|---|---|---|
| `GET /api/notifications` | | `200 {"notifications":[Notification],"unread":3}` |
| `POST /api/notifications/{id}/read` | | `204` |
| `POST /api/notifications/read` | `{"up_to": id}` | `204`, marks that one and all older |

Notification: `id`, `kind`, `status`, `request_id`, `course_code`, `student_name`, `created_at`, `read`.
`kind`: `submitted`, `replied` (officers); `status`, `info_requested`, `closed` (students).
The list holds the latest 50, newest first.

## AI letter draft (students)

| Route | Body | Success |
|---|---|---|
| `POST /api/requests/draft-letter` | `{"type","course_id","reason"}` | `200 {"letter","remaining"}` |

Nothing is saved. Save the edited text as the request's `letter`.
`429 draft_limit`: 10 drafts per student per UTC day. `503 ai_unavailable`: the model call failed and no draft was counted.

## Demo (no account needed)

| Route | Body | Success |
|---|---|---|
| `POST /api/auth/demo` | | `201` User (the demo student) and a session cookie |
| `POST /api/demo/switch` | `{"role":"student"}` or `{"role":"officer"}` | `200` User and a new cookie |

User has `demo` (boolean). Each demo is a private department, deleted after about a day.
Errors: `429 demo_limit` (200 demos a day), `429 too_many_requests` (5 a minute per IP), `403 demo_restricted` (adding students, changing emails).
Demo students get 2 AI drafts a day; all demos share 30.
