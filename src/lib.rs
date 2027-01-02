use axum::{
    routing::{get, post},
    Router,
};
use tower_service::Service;
use worker::*;

mod auth;
mod courses;
mod demo;
mod draft;
mod error;
mod lifecycle;
mod notifications;
mod officer;
mod requests;
mod roster;
mod session;
mod sign_in;

fn router(env: Env) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/api/auth/google", post(sign_in::google))
        .route("/api/auth/logout", post(session::logout))
        .route("/api/auth/demo", post(demo::start))
        .route("/api/demo/switch", post(demo::switch))
        .route("/api/me", get(session::me))
        .route("/api/courses", get(courses::list))
        .route("/api/notifications", get(notifications::list))
        .route("/api/notifications/read", post(notifications::read_all))
        .route("/api/notifications/{id}/read", post(notifications::read_one))
        .route("/api/requests", get(requests::list).post(requests::create))
        .route(
            "/api/requests/{id}",
            get(requests::get_one)
                .patch(lifecycle::update)
                .delete(lifecycle::delete),
        )
        .route("/api/requests/draft-letter", post(draft::letter))
        .route("/api/requests/{id}/submit", post(requests::submit))
        .route("/api/requests/{id}/withdraw", post(lifecycle::withdraw))
        .route("/api/requests/{id}/copy", post(lifecycle::copy))
        .route("/api/requests/{id}/reply", post(lifecycle::reply))
        .route(
            "/api/officer/courses",
            get(courses::officer_list).post(courses::add),
        )
        .route(
            "/api/officer/courses/{id}",
            axum::routing::patch(courses::edit),
        )
        .route("/api/officer/requests", get(officer::list))
        .route("/api/officer/requests/{id}", get(officer::get_one))
        .route("/api/officer/requests/{id}/open", post(officer::open))
        .route("/api/officer/requests/{id}/status", post(officer::set_status))
        .route("/api/officer/requests/{id}/close", post(officer::close))
        .route(
            "/api/officer/requests/{id}/request-info",
            post(lifecycle::request_info),
        )
        .route("/api/officer/window", axum::routing::put(roster::set_window))
        .route("/api/officer/students", get(roster::list).post(roster::add))
        .route(
            "/api/officer/students/{id}",
            axum::routing::patch(roster::edit).delete(roster::remove),
        )
        .route("/api/officer/students/move-up", post(roster::move_up))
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
