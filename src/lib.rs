use axum::{extract::State, http::StatusCode, routing::get, Router};
use tower_service::Service;
use worker::*;

fn router(env: Env) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/ping", get(count_pings).post(add_ping))
        .with_state(env) // handlers can now reach the bindings
}

#[event(fetch)]
async fn fetch(
    req: HttpRequest,
    env: Env,
    _ctx: Context,
) -> Result<axum::http::Response<axum::body::Body>> {
    Ok(router(env).call(req).await?)
}

async fn root() -> &'static str {
    "Hello Axum!"
}

// D1 futures aren't Send, but Axum requires it. Workers are single-threaded,
// so this macro safely wraps the handler.
#[worker::send]
async fn add_ping(State(env): State<Env>) -> std::result::Result<StatusCode, StatusCode> {
    env.d1("DB")
        .map_err(internal)?
        .prepare("INSERT INTO ping (note) VALUES (?1)")
        .bind(&["hello".into()]) // value is sent separately from the SQL
        .map_err(internal)?
        .run()
        .await
        .map_err(internal)?;
    Ok(StatusCode::CREATED)
}

#[worker::send]
async fn count_pings(State(env): State<Env>) -> std::result::Result<String, StatusCode> {
    let count = env
        .d1("DB")
        .map_err(internal)?
        .prepare("SELECT COUNT(*) AS n FROM ping")
        .first::<u32>(Some("n")) // column "n" of the first row
        .await
        .map_err(internal)?
        .unwrap_or(0);
    Ok(format!("pings: {count}"))
}

// Log the real error; give the client only a 500.
fn internal(error: Error) -> StatusCode {
    console_error!("{error}");
    StatusCode::INTERNAL_SERVER_ERROR
}