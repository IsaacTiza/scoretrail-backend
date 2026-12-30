use axum::{
    extract::{rejection::JsonRejection, rejection::QueryRejection, Path, Query, State},
    http::{HeaderMap, Uri},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use worker::{send::SendFuture, wasm_bindgen::JsValue, D1Database, Env};

use crate::{
    error::ApiError,
    requests::{parse, Row, DETAIL_EXTRA, FROM_REQUESTS, REQUEST_JSON},
    session::CurrentUser,
    sign_in::check_origin,
};

/// Officers never see drafts or withdrawn requests, or other departments.
const VISIBLE: &str = "r.department_id = ?1 AND r.status NOT IN ('draft', 'withdrawn')";

#[derive(Deserialize)]
pub struct ListQuery {
    tab: Option<String>,
    level: Option<i32>,
    #[serde(rename = "type")]
    kind: Option<String>,
    course_id: Option<i32>,
    q: Option<String>,
    page: Option<u32>,
}

#[derive(Deserialize)]
pub struct StatusBody {
    status: String,
}

#[derive(Deserialize)]
pub struct CloseBody {
    verdict: String,
    verdict_note: Option<String>,
    corrected_score: Option<i32>,
}

fn text(value: Option<&str>) -> JsValue {
    value.map_or(JsValue::NULL, JsValue::from)
}

fn number(value: Option<i32>) -> JsValue {
    value.map_or(JsValue::NULL, JsValue::from)
}

pub(crate) async fn detail(db: &D1Database, id: i32, department: i32) -> Result<Value, ApiError> {
    let sql = format!(
        "SELECT {REQUEST_JSON}{DETAIL_EXTRA}) AS data {FROM_REQUESTS}
         WHERE {VISIBLE} AND r.id = ?2"
    );
    let row = db
        .prepare(sql)
        .bind(&[department.into(), id.into()])?
        .first::<Row>(None)
        .await?
        .ok_or(ApiError::NotFound)?;
    parse(row)
}

/// One status change plus its history row, in one transaction.
/// `from` and `to` are fixed strings from this file, never user input.
/// `extra` sets more columns using ?3 onwards.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn change(
    db: &D1Database,
    id: i32,
    department: i32,
    actor: i32,
    from: &str,
    to: &str,
    note: Option<&str>,
    extra: &str,
    values: Vec<JsValue>,
) -> Result<bool, ApiError> {
    let filter = format!("id = ?1 AND department_id = ?2 AND status IN ({from})");

    let mut update_values: Vec<JsValue> = vec![id.into(), department.into()];
    update_values.extend(values);

    let results = db
        .batch(vec![
            db.prepare(format!(
                "INSERT INTO request_events (request_id, actor_id, from_status, to_status, note)
                 SELECT id, ?3, status, '{to}', ?4 FROM requests WHERE {filter}"
            ))
            .bind(&[id.into(), department.into(), actor.into(), text(note)])?,
            db.prepare(format!(
                "UPDATE requests SET status = '{to}', updated_at = unixepoch(){extra}
                 WHERE {filter}"
            ))
            .bind(&update_values)?,
        ])
        .await?;

    let changed = match results.get(1) {
        Some(result) => result.meta()?.and_then(|meta| meta.changes).unwrap_or(0),
        None => 0,
    };
    Ok(changed > 0)
}

#[worker::send]
pub async fn list(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let department = user.department_for("officer")?;
    let Query(query) = query.map_err(|_| ApiError::InvalidInput)?;

    if !matches!(query.tab.as_deref(), None | Some("pending" | "in_progress" | "closed"))
        || !matches!(query.kind.as_deref(), None | Some("missing_result" | "result_review"))
    {
        return Err(ApiError::InvalidInput);
    }
    let page = query.page.unwrap_or(1).clamp(1, 100_000);
    let search = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());

    let filter = format!(
        "{VISIBLE}
         AND (?2 IS NULL
           OR (?2 = 'pending' AND r.status IN ('sent', 'seen'))
           OR (?2 = 'in_progress' AND r.status IN ('under_review', 're_marking', 'needs_info'))
           OR (?2 = 'closed' AND r.status = 'closed'))
         AND (?3 IS NULL OR r.level = ?3)
         AND (?4 IS NULL OR r.type = ?4)
         AND (?5 IS NULL OR r.course_id = ?5)
         AND (?6 IS NULL OR instr(lower(u.name), lower(?6)) > 0
           OR instr(lower(s.reg_number), lower(?6)) > 0)"
    );
    let values: [JsValue; 6] = [
        department.into(),
        text(query.tab.as_deref()),
        number(query.level),
        text(query.kind.as_deref()),
        number(query.course_id),
        text(search),
    ];

    let db = env.d1("DB")?;
    let total = db
        .prepare(format!("SELECT COUNT(*) AS total {FROM_REQUESTS} WHERE {filter}"))
        .bind(&values)?
        .first::<u32>(Some("total"))
        .await?
        .unwrap_or(0);

    let offset = (page - 1) * 50;
    let requests = db
        .prepare(format!(
            "SELECT {REQUEST_JSON}) AS data {FROM_REQUESTS} WHERE {filter}
             ORDER BY r.submitted_at, r.id LIMIT 50 OFFSET {offset}"
        ))
        .bind(&values)?
        .all()
        .await?
        .results::<Row>()?
        .into_iter()
        .map(parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(json!({ "requests": requests, "total": total, "page": page })))
}

pub async fn get_one(
    State(env): State<Env>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    let department = user.department_for("officer")?;
    SendFuture::new(async move { detail(&env.d1("DB")?, id, department).await.map(Json) }).await
}

/// Marks a sent request as seen. Any other status is left as it is.
#[worker::send]
pub async fn open(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let db = env.d1("DB")?;

    change(&db, id, department, user.id(), "'sent'", "seen", None, "", vec![]).await?;
    Ok(Json(detail(&db, id, department).await?))
}

#[worker::send]
pub async fn set_status(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
    body: Result<Json<StatusBody>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    let db = env.d1("DB")?;
    let current = detail(&db, id, department).await?;

    let (from, to) = match body.status.as_str() {
        "under_review" => ("'seen'", "under_review"),
        "re_marking" if current["type"] == "result_review" => ("'under_review'", "re_marking"),
        "re_marking" => return Err(ApiError::InvalidStatus),
        _ => return Err(ApiError::InvalidInput),
    };

    if !change(&db, id, department, user.id(), from, to, None, "", vec![]).await? {
        return Err(ApiError::InvalidStatus);
    }
    Ok(Json(detail(&db, id, department).await?))
}

#[worker::send]
pub async fn close(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i32>,
    body: Result<Json<CloseBody>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let department = user.department_for("officer")?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    let db = env.d1("DB")?;
    let current = detail(&db, id, department).await?;

    let verdict = body.verdict.as_str();
    let note = body.verdict_note.as_deref().map(str::trim).filter(|n| !n.is_empty());
    let score = body.corrected_score;

    let fits = match verdict {
        "declined" => true,
        "found_recorded" | "not_found" => current["type"] == "missing_result",
        "no_error" | "score_corrected" | "remarked_changed" | "remarked_unchanged" => {
            current["type"] == "result_review"
        }
        _ => false,
    };
    let needs_note = matches!(verdict, "not_found" | "declined");
    let needs_score = matches!(verdict, "score_corrected" | "remarked_changed");

    if !fits
        || (needs_note && note.is_none())
        || note.is_some_and(|n| n.len() > 2000)
        || needs_score != score.is_some()
        || score.is_some_and(|s| !(0..=100).contains(&s))
    {
        return Err(ApiError::InvalidInput);
    }

    let closed = change(
        &db,
        id,
        department,
        user.id(),
        "'seen', 'under_review', 're_marking'",
        "closed",
        note,
        ", closed_at = unixepoch(), verdict = ?3, verdict_note = ?4, corrected_score = ?5",
        vec![verdict.into(), text(note), number(score)],
    )
    .await?;

    if !closed {
        return Err(ApiError::InvalidStatus);
    }
    Ok(Json(detail(&db, id, department).await?))
}
