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
    AlreadyListed,
    CourseExists,
    NotFound,
    WindowClosed,
    OpenRequestExists,
    InvalidStatus,
    RegNumberRequired,
    InvalidToken,
    Forbidden,
    NotListed,
    AccountDisabled,
    ServerError,
    TooManyRequests,
    DraftLimit,
    AiUnavailable,
    DemoLimit,
    DemoRestricted,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        use ApiError::*;
        let (status, code, message) = match self {
            AlreadyListed => (StatusCode::CONFLICT, "already_listed", "That email or registration number is already listed."),
            CourseExists => (StatusCode::CONFLICT, "course_exists", "That course code is already listed."),
            NotFound => (StatusCode::NOT_FOUND, "not_found", "Not found."),
            WindowClosed => (StatusCode::FORBIDDEN, "window_closed", "The reporting window is closed."),
            OpenRequestExists => (StatusCode::CONFLICT, "open_request_exists", "You already have an open request for this course."),
            InvalidStatus => (StatusCode::CONFLICT, "invalid_status", "This cannot be done at this stage."),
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
            TooManyRequests => (StatusCode::TOO_MANY_REQUESTS, "too_many_requests", "Too many attempts. Wait a minute."),
            DraftLimit => (StatusCode::TOO_MANY_REQUESTS, "draft_limit", "No AI drafts left today. Write the letter yourself or try tomorrow."),
            AiUnavailable => (StatusCode::SERVICE_UNAVAILABLE, "ai_unavailable", "The AI draft is not available. Write the letter yourself."),
            DemoLimit => (StatusCode::TOO_MANY_REQUESTS, "demo_limit", "Too many demos today. Try again tomorrow."),
            DemoRestricted => (StatusCode::FORBIDDEN, "demo_restricted", "Adding students or changing emails is off in the demo."),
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
