//! Courses: students pick from them, officers manage their department's list.
use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use worker::{wasm_bindgen::JsValue, Env};

use crate::{
    error::ApiError,
    requests::{parse, Row},
    roster::{check_level, clean},
    session::CurrentUser,
    sign_in::check_origin,
};

const COURSE_JSON: &str = "json_object('id', id, 'code', code, 'title', title, 'level', level,
  'hidden', json(iif(hidden = 0, 'false', 'true')))";

#[derive(Serialize, Deserialize)]
struct Course {
    id: i32,
    code: String,
    title: String,
    level: i32,
}

#[derive(Deserialize)]
pub struct NewCourse {
    code: String,
    title: String,
    level: i32,
}

#[derive(Deserialize)]
pub struct Edit {
    code: Option<String>,
    title: Option<String>,
    level: Option<i32>,
    hidden: Option<bool>,
}

fn write_error(error: worker::Error) -> ApiError {
    if error.to_string().contains("UNIQUE") {
        ApiError::CourseExists
    } else {
        error.into()
    }
}

/// GET /api/courses: visible courses in the signed-in student's department.
#[worker::send]
pub async fn list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Value>, ApiError> {
    let department = user.department_for("student")?;

    let courses = env
        .d1("DB")?
        .prepare(
            "SELECT id, code, title, level FROM courses
             WHERE department_id = ?1 AND hidden = 0 ORDER BY level, code",
        )
        .bind(&[department.into()])?
        .all()
        .await?
        .results::<Course>()?;

    Ok(Json(json!({ "courses": courses })))
}

/// Every course in the officer's department, hidden ones included.
#[worker::send]
pub async fn officer_list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Value>, ApiError> {
    let department = user.department_for("officer")?;

    let courses = env
        .d1("DB")?
        .prepare(format!(
            "SELECT {COURSE_JSON} AS data FROM courses
             WHERE department_id = ?1 ORDER BY level, code"
        ))
        .bind(&[department.into()])?
        .all()
        .await?
        .results::<Row>()?
        .into_iter()
        .map(parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(json!({ "courses": courses })))
}

#[worker::send]
pub async fn add(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<NewCourse>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;

    let code = clean(&body.code, 20)?;
    let title = clean(&body.title, 200)?;
    let level = check_level(body.level)?;

    let row = env
        .d1("DB")?
        .prepare(format!(
            "INSERT INTO courses (department_id, code, title, level)
             VALUES (?1, ?2, ?3, ?4) RETURNING {COURSE_JSON} AS data"
        ))
        .bind(&[
            department.into(),
            code.as_str().into(),
            title.as_str().into(),
            level.into(),
        ])?
        .first::<Row>(None)
        .await
        .map_err(write_error)?
        .ok_or(ApiError::ServerError)?;

    Ok((StatusCode::CREATED, Json(parse(row)?)))
}

/// Courses are hidden, never deleted, so old requests keep their course.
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

    let code = body.code.as_deref().map(|v| clean(v, 20)).transpose()?;
    let title = body.title.as_deref().map(|v| clean(v, 200)).transpose()?;
    let level = body.level.map(check_level).transpose()?;
    let text = |v: Option<&str>| v.map_or(JsValue::NULL, JsValue::from);

    let row = env
        .d1("DB")?
        .prepare(format!(
            "UPDATE courses SET code = COALESCE(?3, code), title = COALESCE(?4, title),
               level = COALESCE(?5, level), hidden = COALESCE(?6, hidden)
             WHERE id = ?1 AND department_id = ?2 RETURNING {COURSE_JSON} AS data"
        ))
        .bind(&[
            id.into(),
            department.into(),
            text(code.as_deref()),
            text(title.as_deref()),
            level.map_or(JsValue::NULL, JsValue::from),
            body.hidden.map_or(JsValue::NULL, |h| JsValue::from(i32::from(h))),
        ])?
        .first::<Row>(None)
        .await
        .map_err(write_error)?
        .ok_or(ApiError::NotFound)?;

    Ok(Json(parse(row)?))
}
