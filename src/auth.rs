use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use std::sync::Mutex;
use worker::{Date, Fetch};

const GOOGLE_KEYS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";

#[derive(Debug, Deserialize)]
pub struct GoogleClaims {
    pub sub: String,
    pub email: String,
    pub email_verified: bool,
    pub name: Option<String>,
}

#[derive(Debug)]
pub enum AuthError {
    /// We could not get Google's public keys. Our problem, not the user's.
    KeysUnavailable,
    /// The token is forged, expired, meant for another app, or unverified.
    InvalidToken,
}

pub async fn verify_google_token(token: &str, client_id: &str) -> Result<GoogleClaims, AuthError> {
    let kid = decode_header(token)
        .ok()
        .and_then(|header| header.kid)
        .ok_or(AuthError::InvalidToken)?;
    let keys = google_keys(&kid).await?;
    verify_with_keys(token, &keys, client_id)
}

/// Google's keys, remembered for as long as this Worker instance lives.
static KEYS: Mutex<Option<(u64, JwkSet)>> = Mutex::new(None);
const KEYS_TTL_MS: u64 = 60 * 60 * 1000;
/// An unknown key ID triggers a refetch at most this often.
const REFRESH_GAP_MS: u64 = 60 * 1000;

async fn google_keys(kid: &str) -> Result<JwkSet, AuthError> {
    let now = Date::now().as_millis();
    if let Ok(cache) = KEYS.lock() {
        if let Some((fetched_at, keys)) = cache.as_ref() {
            let age = now.saturating_sub(*fetched_at);
            if age < KEYS_TTL_MS && (keys.find(kid).is_some() || age < REFRESH_GAP_MS) {
                return Ok(keys.clone());
            }
        }
    }
    let keys = fetch_google_keys().await?;
    if let Ok(mut cache) = KEYS.lock() {
        *cache = Some((now, keys.clone()));
    }
    Ok(keys)
}

async fn fetch_google_keys() -> Result<JwkSet, AuthError> {
    let url = GOOGLE_KEYS_URL
        .parse()
        .map_err(|_| AuthError::KeysUnavailable)?;
    let mut response = Fetch::Url(url)
        .send()
        .await
        .map_err(|_| AuthError::KeysUnavailable)?;
    if response.status_code() != 200 {
        return Err(AuthError::KeysUnavailable);
    }
    response
        .json::<JwkSet>()
        .await
        .map_err(|_| AuthError::KeysUnavailable)
}

fn verify_with_keys(token: &str, keys: &JwkSet, client_id: &str) -> Result<GoogleClaims, AuthError> {
    let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
    let kid = header.kid.ok_or(AuthError::InvalidToken)?;
    let jwk = keys.find(&kid).ok_or(AuthError::InvalidToken)?;
    let key = DecodingKey::from_jwk(jwk).map_err(|_| AuthError::InvalidToken)?;

    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_audience(&[client_id]);
    validation.set_issuer(&["https://accounts.google.com", "accounts.google.com"]);
    validation.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);

    let claims = decode::<GoogleClaims>(token, &key, &validation)
        .map_err(|_| AuthError::InvalidToken)?
        .claims;

    if !claims.email_verified {
        return Err(AuthError::InvalidToken);
    }
    Ok(claims)
}