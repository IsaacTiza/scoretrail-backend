use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use worker::{send::SendFuture, wasm_bindgen::JsValue, D1Database, Env};

use crate::{error::ApiError, session::CurrentUser, sign_in::check_origin};

/// One row shaped like the contract's Request, built as JSON by SQLite.
pub(crate) const REQUEST_JSON: &str = "json_object(
  'id', r.id, 'type', r.type, 'status', r.status,
  'course', json_object('id', c.id, 'code', c.code, 'title', c.title, 'level', c.level),
  'student', json_object('name', u.name, 'reg_number', s.reg_number),
  'level', r.level, 'verdict', r.verdict, 'verdict_note', r.verdict_note,
  'corrected_score', r.corrected_score, 'created_at', r.created_at,
  'updated_at', r.updated_at, 'submitted_at', r.submitted_at, 'closed_at', r.closed_at";

pub(crate) const DETAIL_EXTRA: &str = ", 'reason', r.reason, 'letter', r.letter,
  'officers', (SELECT json_group_array(json_object('name', ou.name, 'email', ou.email))
    FROM officers o JOIN users ou ON ou.id = o.user_id
    WHERE o.department_id = r.department_id AND ou.disabled = 0),
  'events', (SELECT json_group_array(json_object('from_status', e.from_status,
      'to_status', e.to_status, 'actor_name', a.name, 'note', e.note,
      'created_at', e.created_at) ORDER BY e.id)
    FROM request_events e JOIN users a ON a.id = e.actor_id
    WHERE e.request_id = r.id)";

pub(crate) const FROM_REQUESTS: &str = "FROM requests r
  JOIN courses c ON c.id = r.course_id
  JOIN students s ON s.user_id = r.student_id
  JOIN users u ON u.id = r.student_id";

#[derive(Deserialize)]
pub struct NewRequest {
    #[serde(rename = "type")]
    kind: String,
    course_id: i32,
    reason: String,
    #[serde(default)]
    letter: String,
}

#[derive(Deserialize)]
pub(crate) struct Row {
    data: String,
}

pub(crate) fn parse(row: Row) -> Result<Value, ApiError> {
    serde_json::from_str(&row.data).map_err(|_| ApiError::ServerError)
}

/// Loads one request, only if it belongs to this student.
pub(crate) async fn detail(db: &D1Database, id: i32, student_id: i32) -> Result<Value, ApiError> {
    let sql = format!(
        "SELECT {REQUEST_JSON}{DETAIL_EXTRA}) AS data {FROM_REQUESTS}
         WHERE r.id = ?1 AND r.student_id = ?2"
    );
    let row = db
        .prepare(sql)
        .bind(&[id.into(), student_id.into()])?
        .first::<Row>(None)
        .await?
        .ok_or(ApiError::NotFound)?;
    parse(row)
}

#[worker::send]
pub async fn list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Value>, ApiError> {
    user.department_for("student")?;

    let sql = format!(
        "SELECT {REQUEST_JSON}) AS data {FROM_REQUESTS}
         WHERE r.student_id = ?1 ORDER BY r.id DESC"
    );
    let requests = env
        .d1("DB")?
        .prepare(sql)
        .bind(&[user.id().into()])?
        .all()
        .await?
        .results::<Row>()?
        .into_iter()
        .map(parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(json!({ "requests": requests })))
}

pub async fn get_one(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    user.department_for("student")?;
    SendFuture::new(async move { detail(&env.d1("DB")?, id, user.id()).await.map(Json) }).await
}

#[worker::send]
pub async fn create(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<NewRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department_id = user.department_for("student")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;

    let reason = body.reason.trim();
    let letter = body.letter.trim();
    if !matches!(body.kind.as_str(), "missing_result" | "result_review")
        || reason.is_empty()
        || reason.len() > 2000
        || letter.len() > 5000
    {
        return Err(ApiError::InvalidInput);
    }

    let db = env.d1("DB")?;

    // The course must be in the student's own department.
    db.prepare("SELECT id FROM courses WHERE id = ?1 AND department_id = ?2 AND hidden = 0")
        .bind(&[body.course_id.into(), department_id.into()])?
        .first::<Value>(None)
        .await?
        .ok_or(ApiError::NotFound)?;

    let inserted = db
        .prepare(
            "INSERT INTO requests
               (school_id, department_id, student_id, course_id, level, type, reason, letter)
             SELECT s.school_id, s.department_id, s.user_id, ?2, s.level, ?3, ?4, ?5
             FROM students s JOIN departments d ON d.id = s.department_id
             WHERE s.user_id = ?1 AND d.closes_at > unixepoch()
             RETURNING id",
        )
        .bind(&[
            user.id().into(),
            body.course_id.into(),
            JsValue::from(body.kind.as_str()),
            JsValue::from(reason),
            JsValue::from(letter),
        ])?
        .first::<i32>(Some("id"))
        .await;

    let id = match inserted {
        Ok(Some(id)) => id,
        Ok(None) => return Err(ApiError::WindowClosed),
        Err(e) if e.to_string().contains("UNIQUE") => return Err(ApiError::OpenRequestExists),
        Err(e) => return Err(e.into()),
    };

    Ok((StatusCode::CREATED, Json(detail(&db, id, user.id()).await?)))
}

/// Draft to sent. The letter cannot be edited after this.
#[worker::send]
pub async fn submit(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    user.department_for("student")?;
    let db = env.d1("DB")?;
    if detail(&db, id, user.id()).await?["status"] != "draft" {
        return Err(ApiError::InvalidStatus);
    }

    const CAN_SUBMIT: &str = "id = ?1 AND student_id = ?2 AND status = 'draft' AND letter <> ''
        AND EXISTS (SELECT 1 FROM departments d
          WHERE d.id = requests.department_id AND d.closes_at > unixepoch())";
    let values: [JsValue; 2] = [id.into(), user.id().into()];

    // A batch is one transaction: the history row and the change happen together.
    db.batch(vec![
        db.prepare(format!(
            "INSERT INTO request_events (request_id, actor_id, from_status, to_status)
             SELECT id, student_id, 'draft', 'sent' FROM requests WHERE {CAN_SUBMIT}"
        ))
        .bind(&values)?,
        db.prepare(format!(
            "UPDATE requests SET status = 'sent', submitted_at = unixepoch(),
             updated_at = unixepoch() WHERE {CAN_SUBMIT}"
        ))
        .bind(&values)?,
    ])
    .await?;

    let request = detail(&db, id, user.id()).await?;
    // Still a draft means nothing changed: say why.
    if request["status"] == "draft" {
        return Err(if request["letter"] == "" {
            ApiError::InvalidInput
        } else {
            ApiError::WindowClosed
        });
    }
    Ok(Json(request))
}
