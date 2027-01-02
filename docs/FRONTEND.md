# Frontend notes

The contract is [API.md](API.md). This file holds what the contract does not say. Update it with every backend feature.

## Setup
- Live API: https://scoretrail-backend.isaactiza.workers.dev
- The frontend will be served by the same Worker, so there is no CORS. Static file serving is not configured yet.
- Google client ID is `GOOGLE_CLIENT_ID` in `wrangler.toml`.
- Dev server on `http://localhost:5173` needs `DEV_ORIGIN=http://localhost:5173` in local config only, and that origin added in the Google console.

## Sign-in
- Send the Google button's credential to `POST /api/auth/google`.
- A student's first sign-in returns `reg_number_required`: ask for it, then send both again.
- `not_listed`: tell the person to visit their exams officer.
- `too_many_requests`: ask them to wait a minute.
- The session is an HttpOnly cookie lasting 7 days. Use `GET /api/me` to restore it.

## Screens and rules
- Students: own requests (drafts, sent, history). Officers never see drafts or withdrawn requests.
- A closed window blocks new drafts and submitting only.
- Move-up cannot be repeated or undone: ask for confirmation.
- Removing a student disables the account. Changing an email unlinks Google.
- Courses are hidden, never deleted. A draft made before a course was hidden can still be submitted.
- Limits: reason and note 2000 bytes, letter 5000 bytes. Bytes, not characters.
- Use plain international English.

## Notifications
- No push: fetch on page load, and again every 60 seconds while the page is visible.
- Badge shows `unread`. Opening an item marks it read and opens `request_id`.
- "Mark all read" sends the newest `id` on screen as `up_to`.
- Build the sentence from `kind`, `status`, `course_code` and `student_name`.

## AI letter draft
- Button on the draft screen, enabled once type, course and reason are filled in.
- Label the text as AI-written and tell the student to check every fact. It stays editable.
- The model gets no name or registration number. Add both below "Yours faithfully," in the app.
- Warn students not to type personal details into the reason if they do not want them sent to the model.
- Ask before replacing a letter the student already wrote.
- On `draft_limit` or `ai_unavailable`, show the message and keep manual writing available.

## Demo
- Sign-in page: a "Try the demo" button beside Google sign-in, with "no account needed".
- When `user.demo` is true, always show a banner with a Student / Officer switch, and say the data is temporary and not to enter real personal details.
- After switching, reload the user and the screen.
- Suggested path: as student, submit a CSC307 request; switch to officer, handle it; switch back and see the notification.
- Hide or disable "add student" and email editing in the demo.
