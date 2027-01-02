use axum::{
    extract::{rejection::JsonRejection, State},
    http::{header, HeaderMap, Uri},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use worker::{wasm_bindgen::JsValue, D1Database, Env};

use crate::{
    auth::{verify_google_token, AuthError},
    error::ApiError,
};

const SESSION_SECONDS: i32 = 7 * 24 * 60 * 60;

#[derive(Deserialize)]
pub struct SignInBody {
    credential: String,
    reg_number: Option<String>,
}

/// The database row for the person signing in.
#[derive(Deserialize)]
pub(crate) struct UserRow {
    id: i32,
    role: String,
    name: String,
    email: String,
    google_sub: Option<String>,
    pub(crate) disabled: i32,
    school_id: i32,
    school_name: String,
    department_id: Option<i32>,
    department_name: Option<String>,
    reg_number: Option<String>,
    level: Option<i32>,
    closes_at: Option<i64>,
    demo: i32,
}

#[derive(Serialize)]
struct Named {
    id: i32,
    name: String,
}

/// The "User" object in docs/API.md.
#[derive(Serialize)]
pub(crate) struct User {
    id: i32,
    role: String,
    name: String,
    email: String,
    school: Named,
    department: Option<Named>,
    reg_number: Option<String>,
    level: Option<i32>,
    closes_at: Option<i64>,
    demo: bool,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        let department = match (row.department_id, row.department_name) {
            (Some(id), Some(name)) => Some(Named { id, name }),
            _ => None,
        };
        User {
            id: row.id,
            role: row.role,
            name: row.name,
            email: row.email,
            school: Named { id: row.school_id, name: row.school_name },
            department,
            reg_number: row.reg_number,
            level: row.level,
            closes_at: row.closes_at,
            demo: row.demo != 0,
        }
    }
}

pub(crate) const USER_SELECT: &str = "
SELECT u.id, u.role, u.name, u.email, u.google_sub, u.disabled,
       sc.id AS school_id, sc.name AS school_name,
       d.id AS department_id, d.name AS department_name,
       st.reg_number, st.level, d.closes_at,
       (dm.department_id IS NOT NULL) AS demo
FROM users u
JOIN schools sc ON sc.id = u.school_id
LEFT JOIN students st ON st.user_id = u.id
LEFT JOIN officers o ON o.user_id = u.id
LEFT JOIN departments d ON d.id = COALESCE(st.department_id, o.department_id)
LEFT JOIN demos dm ON dm.department_id = d.id";

/// Browsers send Origin on POST. It must be this app, or the dev server if configured.
pub(crate) fn check_origin(env: &Env, uri: &Uri, headers: &HeaderMap) -> Result<(), ApiError> {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::Forbidden)?;
    let own = match (uri.scheme_str(), uri.authority()) {
        (Some(scheme), Some(authority)) => format!("{scheme}://{authority}"),
        _ => return Err(ApiError::Forbidden),
    };
    let dev = env.var("DEV_ORIGIN").ok().map(|v| v.to_string());
    if origin == own || dev.as_deref() == Some(origin) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

#[worker::send]
pub async fn google(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
    body: Result<Json<SignInBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    check_origin(&env, &uri, &headers)?;
    limit_by_ip(&env, &headers, "SIGN_IN_LIMIT").await?;
    let Json(body) = body.map_err(|_| ApiError::InvalidInput)?;

    let client_id = env.var("GOOGLE_CLIENT_ID")?.to_string();
    let claims = verify_google_token(&body.credential, &client_id)
        .await
        .map_err(|error| match error {
            AuthError::InvalidToken => ApiError::InvalidToken,
            AuthError::KeysUnavailable => ApiError::ServerError,
        })?;

    let db = env.d1("DB")?;
    let user = db
        .prepare(format!("{USER_SELECT} WHERE u.email = ?1"))
        .bind(&[JsValue::from(claims.email.as_str())])?
        .first::<UserRow>(None)
        .await?
        .ok_or(ApiError::NotListed)?;

    if user.disabled != 0 {
        return Err(ApiError::AccountDisabled);
    }

    match &user.google_sub {
        // Signed in before: it must be the same Google account.
        Some(sub) if *sub == claims.sub => {}
        Some(_) => return Err(ApiError::NotListed),
        None => link_account(&db, &user, &claims.sub, body.reg_number.as_deref()).await?,
    }

    let cookie = create_session(&db, user.id).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(User::from(user))).into_response())
}

/// Slows down guessing. Counted per IP address.
pub(crate) async fn limit_by_ip(
    env: &Env,
    headers: &HeaderMap,
    binding: &str,
) -> Result<(), ApiError> {
    let ip = headers
        .get("cf-connecting-ip")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown");
    let outcome = env.rate_limiter(binding)?.limit(ip.to_string()).await?;
    if outcome.success {
        Ok(())
    } else {
        Err(ApiError::TooManyRequests)
    }
}

/// First sign-in: students prove their registration number, then we remember the account.
async fn link_account(
    db: &D1Database,
    user: &UserRow,
    sub: &str,
    reg_number: Option<&str>,
) -> Result<(), ApiError> {
    if user.role == "student" {
        let given = reg_number
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or(ApiError::RegNumberRequired)?;
        let listed = user.reg_number.as_deref().ok_or(ApiError::NotListed)?;
        if !given.eq_ignore_ascii_case(listed) {
            return Err(ApiError::NotListed);
        }
    }

    db.prepare("UPDATE users SET google_sub = ?1 WHERE id = ?2 AND google_sub IS NULL RETURNING id")
        .bind(&[JsValue::from(sub), JsValue::from(user.id)])?
        .first::<i32>(Some("id"))
        .await?
        .ok_or(ApiError::NotListed)?;
    Ok(())
}

/// Stores only the hash of a random token and returns the cookie that holds the token.
pub(crate) async fn create_session(db: &D1Database, user_id: i32) -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::ServerError)?;
    let token = to_hex(&bytes);

    db.prepare("DELETE FROM sessions WHERE user_id = ?1 AND expires_at <= unixepoch()")
        .bind(&[JsValue::from(user_id)])?
        .run()
        .await?;
    db.prepare(
        "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?1, ?2, unixepoch() + ?3)",
    )
    .bind(&[
        JsValue::from(hash_token(&token)),
        JsValue::from(user_id),
        JsValue::from(SESSION_SECONDS),
    ])?
    .run()
    .await?;

    Ok(format!(
        "session={token}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age={SESSION_SECONDS}"
    ))
}

pub fn hash_token(token: &str) -> String {
    to_hex(&Sha256::digest(token.as_bytes()))
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
impl User {
    /// Requires this role and returns the user's own department.
    pub(crate) fn department_for(&self, role: &str) -> Result<i32, ApiError> {
        match &self.department {
            Some(department) if self.role == role => Ok(department.id),
            _ => Err(ApiError::Forbidden),
        }
    }
}

impl User {
    pub(crate) fn is_demo(&self) -> bool {
        self.demo
    }

    pub(crate) fn id(&self) -> i32 {
        self.id
    }
}
