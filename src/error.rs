use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// Every error the API returns, matching the table in docs/API.md.
#[derive(Debug)]
pub enum ApiError {
    InvalidInput,
    NotSignedIn,
    RegNumberRequired,
    InvalidToken,
    Forbidden,
    NotListed,
    AccountDisabled,
    ServerError,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        use ApiError::*;
        let (status, code, message) = match self {
            InvalidInput => (
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "The request is not valid.",
            ),
            RegNumberRequired => (
                StatusCode::BAD_REQUEST,
                "reg_number_required",
                "Enter your registration number.",
            ),
            InvalidToken => (
                StatusCode::UNAUTHORIZED,
                "invalid_token",
                "Sign-in failed. Try again.",
            ),
            Forbidden => (
                StatusCode::FORBIDDEN,
                "forbidden",
                "This request is not allowed.",
            ),
            NotListed => (
                StatusCode::FORBIDDEN,
                "not_listed",
                "Visit your exams officer.",
            ),
            AccountDisabled => (
                StatusCode::FORBIDDEN,
                "account_disabled",
                "This account is disabled.",
            ),
            ServerError => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "Something went wrong.",
            ),
            NotSignedIn => (
                StatusCode::UNAUTHORIZED,
                "not_signed_in",
                "Sign in to continue.",
            ),
        };
        (
            status,
            Json(json!({ "error": { "code": code, "message": message } })),
        )
            .into_response()
    }
}

/// Lets `?` turn database and runtime errors into a 500, and logs the cause.
impl From<worker::Error> for ApiError {
    fn from(error: worker::Error) -> Self {
        worker::console_error!("worker error: {error}");
        ApiError::ServerError
    }
}
