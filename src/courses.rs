use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use worker::{wasm_bindgen::JsValue, Env};

use crate::{error::ApiError, session::CurrentUser};

#[derive(Serialize, Deserialize)]
struct Course {
    id: i32,
    code: String,
    title: String,
    level: i32,
}

/// GET /api/courses: every course in the signed-in student's department.
#[worker::send]
pub async fn list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Value>, ApiError> {
    let department_id = user.department_for("student")?;

    let courses = env
        .d1("DB")?
        .prepare(
            "SELECT id, code, title, level FROM courses
             WHERE department_id = ?1 ORDER BY level, code",
        )
        .bind(&[JsValue::from(department_id)])?
        .all()
        .await?
        .results::<Course>()?;

    Ok(Json(json!({ "courses": courses })))
}
