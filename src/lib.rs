use axum::{
    extract::State,
    http::StatusCode,
    response::Html,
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
        .route("/api/courses", get(courses::list))
        .route("/api/requests", get(requests::list).post(requests::create))
        .route("/api/requests/{id}", get(requests::get_one).patch(lifecycle::update).delete(lifecycle::delete))
        .route("/api/requests/{id}/submit", post(requests::submit))
        .route("/api/officer/requests", get(officer::list))
        .route("/api/officer/requests/{id}", get(officer::get_one))
        .route("/api/officer/requests/{id}/open", post(officer::open))
        .route("/api/officer/requests/{id}/status", post(officer::set_status))
        .route("/api/officer/requests/{id}/close", post(officer::close))
        .route("/api/requests/{id}/withdraw", post(lifecycle::withdraw))
        .route("/api/requests/{id}/copy", post(lifecycle::copy))
        .route("/api/requests/{id}/reply", post(lifecycle::reply))
        .route("/api/officer/requests/{id}/request-info", post(lifecycle::request_info))
        .route("/api/me", get(session::me))
        .route("/dev/login", get(dev_login))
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
    "Hello Axum!"
}

// TEMPORARY: a test page for sign-in. Remove before deploying.
#[worker::send]
async fn dev_login(State(env): State<Env>) -> std::result::Result<Html<String>, StatusCode> {
    let client_id = env
        .var("GOOGLE_CLIENT_ID")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .to_string();
    Ok(Html(PAGE.replace("CLIENT_ID", &client_id)))
}

const PAGE: &str = r#"<!doctype html>
<meta name="referrer" content="no-referrer-when-downgrade">
<script src="https://accounts.google.com/gsi/client"></script>
<p>Reg number: <input id="reg"></p>
<div id="button"></div>
<pre id="out">Not signed in</pre>
<script>
window.onload = () => {
  google.accounts.id.initialize({
    client_id: "CLIENT_ID",
    callback: async (response) => {
      const res = await fetch("/api/auth/google", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          credential: response.credential,
          reg_number: document.getElementById("reg").value || null
        })
      });
      document.getElementById("out").textContent = res.status + "\n" + (await res.text());
    }
  });
  google.accounts.id.renderButton(document.getElementById("button"), {});
};
</script>
"#;
