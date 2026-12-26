# Progress

## Done
- Axum Worker running locally and deployed: https://scoretrail-backend.isaactiza.workers.dev
- D1 database scoretrail-db (WEUR) bound as DB
- D1 read and write verified locally and remotely via temporary /ping route
- API contract (docs/API.md); frontend served by this Worker
- Data model (migrations 0001, 0002 applied locally and live); /ping removed
- Google sign-in with account linking and session cookie (tested locally)
- Shared session check (`CurrentUser`), GET /api/me, logout (tested locally)

## Decisions
- Stack: Rust, Axum, Cloudflare Workers, D1
- Deploy with Wrangler
- wasm-opt disabled (download fails on a slow network)

## Next
- Student and officer request flows, with role checks and department isolation
- Remove /dev/login before any deploy (live Worker still runs old code)
- Before the demo: cache Google's keys, rate limiting, publish the Google app
