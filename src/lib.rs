use axum::{
    routing::{get, post},
    Router,
};
use tower_service::Service;
use worker::*;

mod auth;
mod courses;
mod error;
mod lifecycle;
mod officer;
mod requests;
mod session;
mod sign_in;

fn router(env: Env) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/api/auth/google", post(sign_in::google))
        .route("/api/auth/logout", post(session::logout))
        .route("/api/me", get(session::me))
        .route("/api/courses", get(courses::list))
        .route("/api/requests", get(requests::list).post(requests::create))
        .route(
            "/api/requests/{id}",
            get(requests::get_one)
                .patch(lifecycle::update)
                .delete(lifecycle::delete),
        )
        .route("/api/requests/{id}/submit", post(requests::submit))
        .route("/api/requests/{id}/withdraw", post(lifecycle::withdraw))
        .route("/api/requests/{id}/copy", post(lifecycle::copy))
        .route("/api/requests/{id}/reply", post(lifecycle::reply))
        .route("/api/officer/requests", get(officer::list))
        .route("/api/officer/requests/{id}", get(officer::get_one))
        .route("/api/officer/requests/{id}/open", post(officer::open))
        .route("/api/officer/requests/{id}/status", post(officer::set_status))
        .route("/api/officer/requests/{id}/close", post(officer::close))
        .route(
            "/api/officer/requests/{id}/request-info",
            post(lifecycle::request_info),
        )
        .with_state(env)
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
    "ScoreTrail API"
}
