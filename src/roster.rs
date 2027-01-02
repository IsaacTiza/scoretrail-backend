//! The officer's reporting window and student list.
use axum::{
    extract::{rejection::JsonRejection, rejection::QueryRejection, Path, Query, State},
    http::{HeaderMap, StatusCode, Uri},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use worker::{wasm_bindgen::JsValue, D1Database, Env};

use crate::{
    error::ApiError,
    requests::{parse, Row},
    session::CurrentUser,
    sign_in::check_origin,
};

const STUDENT_JSON: &str = "json_object('id', u.id, 'name', u.name, 'email', u.email,
  'reg_number', s.reg_number, 'level', s.level,
  'signed_in', json(iif(u.google_sub IS NULL, 'false', 'true')),
  'disabled', json(iif(u.disabled = 0, 'false', 'true')))";

#[derive(Deserialize)]
pub struct Window {
    closes_at: Value,
}

#[derive(Deserialize)]
pub struct ListQuery {
    level: Option<i32>,
    q: Option<String>,
    page: Option<u32>,
}

#[derive(Deserialize)]
pub struct NewStudent {
    name: String,
    email: String,
    reg_number: String,
    level: i32,
}

#[derive(Deserialize, Default)]
pub struct Edit {
    name: Option<String>,
    email: Option<String>,
    reg_number: Option<String>,
    level: Option<i32>,
    disabled: Option<bool>,
}

#[derive(Deserialize)]
pub struct MoveUp {
    final_level: i32,
}

fn text(value: Option<&str>) -> JsValue {
    value.map_or(JsValue::NULL, JsValue::from)
}

/// Trims a field and checks its length.
pub(crate) fn clean(value: &str, max: usize) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.len() > max {
        return Err(ApiError::InvalidInput);
    }
    Ok(value.to_owned())
}

fn clean_email(value: &str) -> Result<String, ApiError> {
    let email = clean(value, 254)?.to_ascii_lowercase();
    if !email.contains('@') || email.contains(char::is_whitespace) {
        return Err(ApiError::InvalidInput);
    }
    Ok(email)
}

pub(crate) fn check_level(level: i32) -> Result<i32, ApiError> {
    if !(100..=900).contains(&level) || level % 100 != 0 {
        return Err(ApiError::InvalidInput);
    }
    Ok(level)
}

fn write_error(error: worker::Error) -> ApiError {
    if error.to_string().contains("UNIQUE") {
        ApiError::AlreadyListed
    } else {
        error.into()
    }
}

/// Loads one student, only if they are in this department.
async fn student(db: &D1Database, id: i32, department: i32) -> Result<Value, ApiError> {
    let row = db
        .prepare(format!(
            "SELECT {STUDENT_JSON} AS data FROM students s JOIN users u ON u.id = s.user_id
             WHERE s.user_id = ?1 AND s.department_id = ?2"
        ))
        .bind(&[id.into(), department.into()])?
        .first::<Row>(None)
        .await?
        .ok_or(ApiError::NotFound)?;
    parse(row)
}

async fn save(db: &D1Database, id: i32, department: i32, edit: Edit) -> Result<Value, ApiError> {
    let current = student(db, id, department).await?;
    let name = edit.name.as_deref().map(|v| clean(v, 200)).transpose()?;
    let email = edit.email.as_deref().map(clean_email).transpose()?;
    let reg = edit.reg_number.as_deref().map(|v| clean(v, 50)).transpose()?;
    let level = edit.level.map(check_level).transpose()?;

    let new_email = email.as_deref().is_some_and(|e| {
        !current["email"].as_str().is_some_and(|old| old.eq_ignore_ascii_case(e))
    });

    let mut statements = vec![
        // A new email unlinks the old Google account.
        db.prepare(
            "UPDATE users SET name = COALESCE(?2, name),
               google_sub = iif(?3 IS NOT NULL AND ?3 <> email, NULL, google_sub),
               email = COALESCE(?3, email), disabled = COALESCE(?4, disabled)
             WHERE id = ?1",
        )
        .bind(&[
            id.into(),
            text(name.as_deref()),
            text(email.as_deref()),
            edit.disabled.map_or(JsValue::NULL, |d| JsValue::from(i32::from(d))),
        ])?,
        db.prepare(
            "UPDATE students SET reg_number = COALESCE(?2, reg_number),
               level = COALESCE(?3, level) WHERE user_id = ?1",
        )
        .bind(&[
            id.into(),
            text(reg.as_deref()),
            level.map_or(JsValue::NULL, JsValue::from),
        ])?,
    ];
    if new_email || edit.disabled == Some(true) {
        statements.push(
            db.prepare("DELETE FROM sessions WHERE user_id = ?1").bind(&[id.into()])?,
        );
    }
    db.batch(statements).await.map_err(write_error)?;
    student(db, id, department).await
}

#[worker::send]
pub async fn set_window(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<Window>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;

    let closes_at = match &body.closes_at {
        Value::Null => None,
        value => {
            let now = worker::Date::now().as_millis() / 1000;
            let time = value.as_u64().filter(|t| *t > now && *t < 4_000_000_000);
            Some(time.ok_or(ApiError::InvalidInput)?)
        }
    };

    env.d1("DB")?
        .prepare("UPDATE departments SET closes_at = ?2 WHERE id = ?1")
        .bind(&[
            department.into(),
            closes_at.map_or(JsValue::NULL, |t| JsValue::from(t as f64)),
        ])?
        .run()
        .await?;
    Ok(Json(json!({ "closes_at": closes_at })))
}

#[worker::send]
pub async fn list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let department = user.department_for("officer")?;
    let Query(query) = query.map_err(|_| ApiError::InvalidInput)?;
    let page = query.page.unwrap_or(1).clamp(1, 100_000);
    let search = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());

    let filter = "FROM students s JOIN users u ON u.id = s.user_id
        WHERE s.department_id = ?1 AND (?2 IS NULL OR s.level = ?2)
        AND (?3 IS NULL OR instr(lower(u.name), lower(?3)) > 0
          OR instr(lower(s.reg_number), lower(?3)) > 0)";
    let values: [JsValue; 3] = [
        department.into(),
        query.level.map_or(JsValue::NULL, JsValue::from),
        text(search),
    ];

    let db = env.d1("DB")?;
    let total = db
        .prepare(format!("SELECT COUNT(*) AS total {filter}"))
        .bind(&values)?
        .first::<u32>(Some("total"))
        .await?
        .unwrap_or(0);

    let offset = (page - 1) * 50;
    let students = db
        .prepare(format!(
            "SELECT {STUDENT_JSON} AS data {filter}
             ORDER BY s.level, s.reg_number LIMIT 50 OFFSET {offset}"
        ))
        .bind(&values)?
        .all()
        .await?
        .results::<Row>()?
        .into_iter()
        .map(parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(json!({ "students": students, "total": total, "page": page })))
}

#[worker::send]
pub async fn add(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<NewStudent>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;

    if user.is_demo() {
        return Err(ApiError::DemoRestricted);
    }
    let name = clean(&body.name, 200)?;
    let email = clean_email(&body.email)?;
    let reg = clean(&body.reg_number, 50)?;
    let level = check_level(body.level)?;

    let db = env.d1("DB")?;
    // One transaction: if either insert fails, neither is kept.
    db.batch(vec![
        db.prepare(
            "INSERT INTO users (school_id, role, email, name)
             SELECT school_id, 'student', ?2, ?3 FROM officers WHERE user_id = ?1",
        )
        .bind(&[user.id().into(), email.as_str().into(), name.as_str().into()])?,
        db.prepare(
            "INSERT INTO students (user_id, school_id, department_id, reg_number, level)
             SELECT u.id, u.school_id, o.department_id, ?3, ?4
             FROM users u JOIN officers o ON o.user_id = ?1 WHERE u.email = ?2",
        )
        .bind(&[
            user.id().into(),
            email.as_str().into(),
            reg.as_str().into(),
            level.into(),
        ])?,
    ])
    .await
    .map_err(write_error)?;

    let id = db
        .prepare("SELECT id FROM users WHERE email = ?1")
        .bind(&[email.as_str().into()])?
        .first::<i32>(Some("id"))
        .await?
        .ok_or(ApiError::ServerError)?;
    Ok((StatusCode::CREATED, Json(student(&db, id, department).await?)))
}

#[worker::send]
pub async fn edit(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
    body: Result<Json<Edit>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    if user.is_demo() && body.email.is_some() {
        return Err(ApiError::DemoRestricted);
    }
    Ok(Json(save(&env.d1("DB")?, id, department, body).await?))
}

/// Removing disables the account, so request history is kept.
#[worker::send]
pub async fn remove(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let edit = Edit { disabled: Some(true), ..Edit::default() };
    save(&env.d1("DB")?, id, department, edit).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves every active student below the final level up by one level.
#[worker::send]
pub async fn move_up(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<MoveUp>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    let final_level = check_level(body.final_level)?;

    let result = env
        .d1("DB")?
        .prepare(
            "UPDATE students SET level = level + 100
             WHERE department_id = ?1 AND level < ?2
               AND user_id IN (SELECT id FROM users WHERE disabled = 0)",
        )
        .bind(&[department.into(), final_level.into()])?
        .run()
        .await?;
    let moved = result.meta()?.and_then(|meta| meta.changes).unwrap_or(0);
    Ok(Json(json!({ "moved": moved })))
}
