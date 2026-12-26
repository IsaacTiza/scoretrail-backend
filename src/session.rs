use axum::{
    extract::{FromRequestParts, State},
    http::{header, request::Parts, HeaderMap, StatusCode, Uri},
    response::IntoResponse,
    Json,
};
use worker::{send::SendFuture, wasm_bindgen::JsValue, Env};

use crate::{
    error::ApiError,
    sign_in::{check_origin, hash_token, User, UserRow, USER_SELECT},
};

/// The signed-in user. Add it to a handler's arguments to require sign-in.
pub struct CurrentUser(pub User);

impl FromRequestParts<Env> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, env: &Env) -> Result<Self, ApiError> {
        let token = session_token(&parts.headers)
            .ok_or(ApiError::NotSignedIn)?
            .to_owned();
        let env = env.clone();

        SendFuture::new(async move {
            let sql = format!(
                "{USER_SELECT} WHERE u.id = (SELECT user_id FROM sessions \
                 WHERE token_hash = ?1 AND expires_at > unixepoch())"
            );
            let row = env
                .d1("DB")?
                .prepare(sql)
                .bind(&[JsValue::from(hash_token(&token))])?
                .first::<UserRow>(None)
                .await?
                .ok_or(ApiError::NotSignedIn)?;

            if row.disabled != 0 {
                return Err(ApiError::AccountDisabled);
            }
            Ok(CurrentUser(User::from(row)))
        })
        .await
    }
}

/// Finds `session=...` in the Cookie header.
fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix("session="))
        .filter(|token| !token.is_empty())
}

pub async fn me(CurrentUser(user): CurrentUser) -> Json<User> {
    Json(user)
}

#[worker::send]
pub async fn logout(
    State(env): State<Env>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    check_origin(&env, &uri, &headers)?;

    if let Some(token) = session_token(&headers) {
        env.d1("DB")?
            .prepare("DELETE FROM sessions WHERE token_hash = ?1")
            .bind(&[JsValue::from(hash_token(token))])?
            .run()
            .await?;
    }

    let cleared = "session=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0";
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared)]))
}