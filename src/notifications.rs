//! In-app notifications. The database creates them (migration 0004).
use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use worker::{wasm_bindgen::JsValue, Env};

use crate::{
    error::ApiError,
    requests::{parse, Row},
    session::CurrentUser,
    sign_in::{check_origin, User},
};

/// The user's own notifications. Officers lose them when a request is withdrawn
/// or when they are no longer in its department. ?1 = user, ?2 = department.
fn visible(user: &User) -> Result<(i32, &'static str), ApiError> {
    if let Ok(department) = user.department_for("student") {
        return Ok((department, "n.user_id = ?1 AND r.student_id = ?1 AND ?2 IS NOT NULL"));
    }
    let department = user.department_for("officer")?;
    Ok((
        department,
        "n.user_id = ?1 AND r.department_id = ?2 AND r.status NOT IN ('draft', 'withdrawn')",
    ))
}

const FROM: &str = "FROM notifications n
  JOIN requests r ON r.id = n.request_id
  JOIN courses c ON c.id = r.course_id
  JOIN users u ON u.id = r.student_id";

#[derive(Deserialize)]
pub struct ReadBody {
    up_to: i32,
}

/// The latest 50, newest first, and how many are unread.
#[worker::send]
pub async fn list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Value>, ApiError> {
    let (department, filter) = visible(&user)?;
    let values: [JsValue; 2] = [user.id().into(), department.into()];
    let db = env.d1("DB")?;

    let unread = db
        .prepare(format!(
            "SELECT COUNT(*) AS unread {FROM} WHERE {filter} AND n.read_at IS NULL"
        ))
        .bind(&values)?
        .first::<u32>(Some("unread"))
        .await?
        .unwrap_or(0);

    let notifications = db
        .prepare(format!(
            "SELECT json_object('id', n.id, 'kind', n.kind, 'status', n.status,
               'request_id', r.id, 'course_code', c.code, 'student_name', u.name,
               'created_at', n.created_at,
               'read', json(iif(n.read_at IS NULL, 'false', 'true'))) AS data
             {FROM} WHERE {filter} ORDER BY n.id DESC LIMIT 50"
        ))
        .bind(&values)?
        .all()
        .await?
        .results::<Row>()?
        .into_iter()
        .map(parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(json!({ "notifications": notifications, "unread": unread })))
}

/// Marks one as read. Only the owner's row can change.
#[worker::send]
pub async fn read_one(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    check_origin(&env, &uri, &headers)?;

    env.d1("DB")?
        .prepare(
            "UPDATE notifications SET read_at = COALESCE(read_at, unixepoch())
             WHERE id = ?1 AND user_id = ?2 RETURNING id",
        )
        .bind(&[id.into(), user.id().into()])?
        .first::<i32>(Some("id"))
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Marks everything up to the newest one the screen showed, so later ones stay unread.
#[worker::send]
pub async fn read_all(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<ReadBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;

    env.d1("DB")?
        .prepare(
            "UPDATE notifications SET read_at = unixepoch()
             WHERE user_id = ?1 AND id <= ?2 AND read_at IS NULL",
        )
        .bind(&[user.id().into(), body.up_to.into()])?
        .run()
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
