use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    Json,
};
use serde::Deserialize;
use serde_json::Value;
use worker::{wasm_bindgen::JsValue, Env};

use crate::{
    error::ApiError,
    officer::{self, change},
    requests::detail,
    session::CurrentUser,
    sign_in::check_origin,
};

#[derive(Deserialize)]
pub struct Edit {
    #[serde(rename = "type")]
    kind: Option<String>,
    course_id: Option<i32>,
    reason: Option<String>,
    letter: Option<String>,
}

#[derive(Deserialize)]
pub struct Note {
    note: String,
}

fn note_from(body: Result<Json<Note>, JsonRejection>) -> Result<String, ApiError> {
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    let note = body.note.trim().to_owned();
    if note.is_empty() || note.len() > 2000 {
        return Err(ApiError::InvalidInput);
    }
    Ok(note)
}

#[worker::send]
pub async fn update(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
    body: Result<Json<Edit>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("student")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    let db = env.d1("DB")?;
    if detail(&db, id, user.id()).await?["status"] != "draft" {
        return Err(ApiError::InvalidStatus);
    }

    let reason = body.reason.as_deref().map(str::trim);
    let letter = body.letter.as_deref().map(str::trim);
    if body.kind.as_deref().is_some_and(|k| !matches!(k, "missing_result" | "result_review"))
        || reason.is_some_and(|r| r.is_empty() || r.len() > 2000)
        || letter.is_some_and(|l| l.len() > 5000)
    {
        return Err(ApiError::InvalidInput);
    }
    if let Some(course_id) = body.course_id {
        db.prepare(
            "SELECT id FROM courses WHERE id = ?1 AND department_id = ?2
             AND (hidden = 0 OR id = (SELECT course_id FROM requests WHERE id = ?3))",
        )
            .bind(&[course_id.into(), department.into(), id.into()])?
            .first::<Value>(None)
            .await?
            .ok_or(ApiError::NotFound)?;
    }

    let text = |v: Option<&str>| v.map_or(JsValue::NULL, JsValue::from);
    let saved = db
        .prepare(
            "UPDATE requests SET type = COALESCE(?3, type), course_id = COALESCE(?4, course_id),
               reason = COALESCE(?5, reason), letter = COALESCE(?6, letter),
               updated_at = unixepoch()
             WHERE id = ?1 AND student_id = ?2 AND status = 'draft'",
        )
        .bind(&[
            id.into(),
            user.id().into(),
            text(body.kind.as_deref()),
            body.course_id.map_or(JsValue::NULL, JsValue::from),
            text(reason),
            text(letter),
        ])?
        .run()
        .await;
    match saved {
        Ok(_) => Ok(Json(detail(&db, id, user.id()).await?)),
        Err(e) if e.to_string().contains("UNIQUE") => Err(ApiError::OpenRequestExists),
        Err(e) => Err(e.into()),
    }
}

#[worker::send]
pub async fn delete(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    check_origin(&env, &uri, &headers)?;
    user.department_for("student")?;
    let db = env.d1("DB")?;
    detail(&db, id, user.id()).await?;

    db.prepare(
        "DELETE FROM requests WHERE id = ?1 AND student_id = ?2 AND status = 'draft'
         RETURNING id",
    )
    .bind(&[id.into(), user.id().into()])?
    .first::<Value>(None)
    .await?
    .ok_or(ApiError::InvalidStatus)?;
    Ok(StatusCode::NO_CONTENT)
}

#[worker::send]
pub async fn withdraw(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("student")?;
    let db = env.d1("DB")?;
    detail(&db, id, user.id()).await?;

    let from = "'sent', 'seen', 'under_review', 'needs_info'";
    if !change(&db, id, department, user.id(), from, "withdrawn", None, "", vec![]).await? {
        return Err(ApiError::InvalidStatus);
    }
    Ok(Json(detail(&db, id, user.id()).await?))
}

#[worker::send]
pub async fn reply(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
    body: Result<Json<Note>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("student")?;
    let note = note_from(body)?;
    let db = env.d1("DB")?;
    detail(&db, id, user.id()).await?;

    let (from, to) = ("'needs_info'", "under_review");
    if !change(&db, id, department, user.id(), from, to, Some(&note), "", vec![]).await? {
        return Err(ApiError::InvalidStatus);
    }
    Ok(Json(detail(&db, id, user.id()).await?))
}

/// A withdrawn request becomes a new draft.
#[worker::send]
pub async fn copy(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    check_origin(&env, &uri, &headers)?;
    user.department_for("student")?;
    let db = env.d1("DB")?;
    if detail(&db, id, user.id()).await?["status"] != "withdrawn" {
        return Err(ApiError::InvalidStatus);
    }
    // A hidden course cannot get new requests.
    db.prepare(
        "SELECT c.id FROM requests r JOIN courses c ON c.id = r.course_id
         WHERE r.id = ?1 AND c.hidden = 0",
    )
    .bind(&[id.into()])?
    .first::<Value>(None)
    .await?
    .ok_or(ApiError::InvalidStatus)?;

    let inserted = db
        .prepare(
            "INSERT INTO requests
               (school_id, department_id, student_id, course_id, level, type, reason, letter)
             SELECT s.school_id, s.department_id, s.user_id, r.course_id, s.level, r.type,
               r.reason, r.letter
             FROM requests r
             JOIN students s ON s.user_id = r.student_id AND s.department_id = r.department_id
             JOIN departments d ON d.id = s.department_id
             WHERE r.id = ?1 AND r.student_id = ?2 AND d.closes_at > unixepoch()
             RETURNING id",
        )
        .bind(&[id.into(), user.id().into()])?
        .first::<i32>(Some("id"))
        .await;

    let new_id = match inserted {
        Ok(Some(new_id)) => new_id,
        Ok(None) => return Err(ApiError::WindowClosed),
        Err(e) if e.to_string().contains("UNIQUE") => return Err(ApiError::OpenRequestExists),
        Err(e) => return Err(e.into()),
    };
    Ok((StatusCode::CREATED, Json(detail(&db, new_id, user.id()).await?)))
}

#[worker::send]
pub async fn request_info(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
    body: Result<Json<Note>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let note = note_from(body)?;
    let db = env.d1("DB")?;
    officer::detail(&db, id, department).await?;

    let from = "'seen', 'under_review', 're_marking'";
    let to = "needs_info";
    if !change(&db, id, department, user.id(), from, to, Some(&note), "", vec![]).await? {
        return Err(ApiError::InvalidStatus);
    }
    Ok(Json(officer::detail(&db, id, department).await?))
}
