# Progress

## Done
- Axum Worker running locally and deployed: https://scoretrail-backend.isaactiza.workers.dev
- D1 database scoretrail-db (WEUR) bound as DB
- D1 read and write verified locally and remotely via temporary /ping route

## Decisions
- Stack: Rust, Axum, Cloudflare Workers, D1
- Deploy with Wrangler
- wasm-opt disabled (download fails on a slow network)

## Next
- Google sign-in, sessions, roles, isolation
- Done: API contract (docs/API.md); frontend served by this Worker
- Done: data model migration 0001; /ping removed
