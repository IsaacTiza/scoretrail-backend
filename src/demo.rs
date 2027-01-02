//! "Try the demo": a private, temporary department with one officer and one student.
use axum::{
    extract::{rejection::JsonRejection, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use worker::{wasm_bindgen::JsValue, D1Database, Env};

use crate::{
    error::ApiError,
    session::CurrentUser,
    sign_in::{check_origin, create_session, limit_by_ip, User, UserRow, USER_SELECT},
};

const DEMOS_PER_DAY: u32 = 200;

#[derive(Deserialize)]
pub struct SwitchBody {
    role: String,
}

#[derive(Deserialize)]
struct Demo {
    student_id: i32,
    officer_id: i32,
}

/// Signs the visitor in as the student of a new demo.
#[worker::send]
pub async fn start(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    check_origin(&env, &uri, &headers)?;
    limit_by_ip(&env, &headers, "DEMO_LIMIT").await?;
    let db = env.d1("DB")?;

    // A failed cleanup must not stop a new visitor.
    if let Err(error) = delete_expired(&db).await {
        worker::console_error!("demo cleanup: {error}");
    }

    let today = db
        .prepare("SELECT COUNT(*) AS n FROM demos WHERE date(created_at, 'unixepoch') = date('now')")
        .first::<u32>(Some("n"))
        .await?
        .unwrap_or(0);
    if today >= DEMOS_PER_DAY {
        return Err(ApiError::DemoLimit);
    }

    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::ServerError)?;
    let tag: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    create(&db, &tag).await?;

    let student = db
        .prepare(format!("{USER_SELECT} WHERE u.email = ?1"))
        .bind(&[JsValue::from(format!("student-{tag}@demo.invalid"))])?
        .first::<UserRow>(None)
        .await?
        .ok_or(ApiError::ServerError)?;
    let user = User::from(student);
    let cookie = create_session(&db, user.id()).await?;
    Ok((StatusCode::CREATED, [(header::SET_COOKIE, cookie)], Json(user)).into_response())
}

/// Moves a demo visitor between the student and the officer of their own demo.
#[worker::send]
pub async fn switch(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    CurrentUser(user): CurrentUser,
    body: Result<Json<SwitchBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    check_origin(&env, &uri, &headers)?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;
    let db = env.d1("DB")?;

    // Found from the session's own user, so no other demo can be reached.
    let demo = db
        .prepare("SELECT student_id, officer_id FROM demos WHERE student_id = ?1 OR officer_id = ?1")
        .bind(&[user.id().into()])?
        .first::<Demo>(None)
        .await?
        .ok_or(ApiError::Forbidden)?;
    let target = match body.role.as_str() {
        "student" => demo.student_id,
        "officer" => demo.officer_id,
        _ => return Err(ApiError::InvalidInput),
    };

    let row = db
        .prepare(format!("{USER_SELECT} WHERE u.id = ?1"))
        .bind(&[target.into()])?
        .first::<UserRow>(None)
        .await?
        .ok_or(ApiError::ServerError)?;
    let cookie = create_session(&db, target).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(User::from(row))).into_response())
}

const DEPARTMENT: &str = "d.name = 'Computer Science demo ' || ?1";
const STUDENT: &str = "s.email = 'student-' || ?1 || '@demo.invalid'";
const OFFICER: &str = "o.email = 'officer-' || ?1 || '@demo.invalid'";

/// Everything in one transaction. Notifications come from the history rows.
async fn create(db: &D1Database, tag: &str) -> Result<(), ApiError> {
    let mut sql = vec![
        "INSERT INTO departments (school_id, faculty_id, name, closes_at)
         SELECT f.school_id, f.id, 'Computer Science demo ' || ?1, unixepoch() + 172800
         FROM faculties f JOIN schools sc ON sc.id = f.school_id
         WHERE sc.name = 'ScoreTrail Demo'"
            .to_string(),
    ];
    for (role, name) in [("officer", "Demo Officer"), ("student", "Demo Student")] {
        sql.push(format!(
            "INSERT INTO users (school_id, role, email, name)
             SELECT d.school_id, '{role}', '{role}-' || ?1 || '@demo.invalid', '{name}'
             FROM departments d WHERE {DEPARTMENT}"
        ));
    }
    sql.push(format!(
        "INSERT INTO officers (user_id, school_id, department_id)
         SELECT o.id, d.school_id, d.id FROM users o, departments d WHERE {OFFICER} AND {DEPARTMENT}"
    ));
    sql.push(format!(
        "INSERT INTO students (user_id, school_id, department_id, reg_number, level)
         SELECT s.id, d.school_id, d.id, 'DEMO-' || ?1, 300
         FROM users s, departments d WHERE {STUDENT} AND {DEPARTMENT}"
    ));
    sql.push(format!(
        "INSERT INTO demos (department_id, student_id, officer_id)
         SELECT d.id, s.id, o.id FROM departments d, users s, users o
         WHERE {DEPARTMENT} AND {STUDENT} AND {OFFICER}"
    ));
    for (code, title) in [
        ("CSC301", "Operating Systems"),
        ("CSC303", "Database Systems"),
        ("CSC305", "Computer Networks"),
        ("CSC307", "Software Engineering"),
    ] {
        sql.push(format!(
            "INSERT INTO courses (department_id, code, title, level)
             SELECT d.id, '{code}', '{title}', 300 FROM departments d WHERE {DEPARTMENT}"
        ));
    }

    // Three sample requests: new, waiting for the student, and closed.
    // CSC307 is left free for the visitor.
    for (code, kind, status, verdict, reason) in [
        ("CSC301", "missing_result", "sent", "NULL", "I sat the exam but no score appears on my result sheet."),
        ("CSC303", "result_review", "needs_info", "NULL", "My score is much lower than I expected from my answers."),
        ("CSC305", "missing_result", "closed", "'found_recorded'", "My result was not on the published list."),
    ] {
        sql.push(format!(
            "INSERT INTO requests (school_id, department_id, student_id, course_id, level, type,
               reason, letter, status, verdict, submitted_at, closed_at)
             SELECT d.school_id, d.id, s.id, c.id, 300, '{kind}', '{reason}',
               'Dear Exams Officer,' || char(10) || char(10) || '{reason}' || char(10) || char(10)
                 || 'Yours faithfully,' || char(10) || 'Demo Student',
               '{status}', {verdict}, unixepoch() - 3600,
               iif('{status}' = 'closed', unixepoch(), NULL)
             FROM departments d, users s, courses c
             WHERE {DEPARTMENT} AND {STUDENT} AND c.department_id = d.id AND c.code = '{code}'"
        ));
    }

    // History: (course, from, to, actor, note)
    for (code, from, to, actor, note) in [
        ("CSC305", "draft", "sent", STUDENT, "NULL"),
        ("CSC305", "sent", "seen", OFFICER, "NULL"),
        ("CSC305", "seen", "closed", OFFICER, "NULL"),
        ("CSC303", "draft", "sent", STUDENT, "NULL"),
        ("CSC303", "sent", "seen", OFFICER, "NULL"),
        ("CSC303", "seen", "needs_info", OFFICER, "'Which question do you think was not marked?'"),
        ("CSC301", "draft", "sent", STUDENT, "NULL"),
    ] {
        let alias = if actor == STUDENT { "s" } else { "o" };
        sql.push(format!(
            "INSERT INTO request_events (request_id, actor_id, from_status, to_status, note)
             SELECT r.id, {alias}.id, '{from}', '{to}', {note}
             FROM requests r JOIN courses c ON c.id = r.course_id
             JOIN departments d ON d.id = r.department_id, users {alias}
             WHERE {DEPARTMENT} AND {actor} AND c.code = '{code}'"
        ));
    }

    let tag = [JsValue::from(tag)];
    let statements = sql
        .into_iter()
        .map(|statement| db.prepare(statement).bind(&tag))
        .collect::<Result<Vec<_>, _>>()?;
    db.batch(statements).await?;
    Ok(())
}

#[derive(Deserialize)]
struct Expired {
    department_id: i32,
}

/// Removes up to 3 demos older than a day, children before parents.
async fn delete_expired(db: &D1Database) -> Result<(), worker::Error> {
    const USERS: &str = "(SELECT student_id FROM demos WHERE department_id = ?1
        UNION SELECT officer_id FROM demos WHERE department_id = ?1)";
    const REQUESTS: &str = "(SELECT id FROM requests WHERE department_id = ?1)";

    let expired = db
        .prepare("SELECT department_id FROM demos WHERE created_at < unixepoch() - 86400 LIMIT 3")
        .all()
        .await?
        .results::<Expired>()?;

    for demo in expired {
        // The demos row is needed to find the users, so their ids are read first.
        let ids = db
            .prepare("SELECT student_id, officer_id FROM demos WHERE department_id = ?1")
            .bind(&[demo.department_id.into()])?
            .first::<Demo>(None)
            .await?;
        let Some(ids) = ids else { continue };
        let department = [JsValue::from(demo.department_id)];
        let users = [JsValue::from(ids.student_id), JsValue::from(ids.officer_id)];

        let mut statements = Vec::new();
        for sql in [
            format!("DELETE FROM notifications WHERE request_id IN {REQUESTS} OR user_id IN {USERS}"),
            format!("DELETE FROM request_events WHERE request_id IN {REQUESTS}"),
            "DELETE FROM requests WHERE department_id = ?1".to_string(),
            format!("DELETE FROM ai_drafts WHERE user_id IN {USERS}"),
            format!("DELETE FROM sessions WHERE user_id IN {USERS}"),
            "DELETE FROM officers WHERE department_id = ?1".to_string(),
            "DELETE FROM students WHERE department_id = ?1".to_string(),
            "DELETE FROM demos WHERE department_id = ?1".to_string(),
        ] {
            statements.push(db.prepare(sql).bind(&department)?);
        }
        statements.push(db.prepare("DELETE FROM users WHERE id IN (?1, ?2)").bind(&users)?);
        for sql in [
            "DELETE FROM courses WHERE department_id = ?1",
            "DELETE FROM departments WHERE id = ?1",
        ] {
            statements.push(db.prepare(sql).bind(&department)?);
        }
        db.batch(statements).await?;
    }
    Ok(())
}
