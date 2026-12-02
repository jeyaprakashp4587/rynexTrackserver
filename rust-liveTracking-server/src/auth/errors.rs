use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthErrorCode {
    #[serde(rename = "AUTH_TOKEN_MISSING")]
    TokenMissing,
    #[serde(rename = "AUTH_TOKEN_INVALID")]
    TokenInvalid,
    #[serde(rename = "AUTH_TOKEN_EXPIRED")]
    TokenExpired,
    #[serde(rename = "AUTH_UNAUTHORIZED")]
    Unauthorized,
    #[serde(rename = "AUTH_SIGNATURE_INVALID")]
    SignatureInvalid,
    #[serde(rename = "AUTHENTICATION_REQUIRED")]
    AuthenticationRequired,
    #[serde(rename = "RATE_LIMIT_EXCEEDED")]
    RateLimitExceeded,
}

impl AuthErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TokenMissing => "AUTH_TOKEN_MISSING",
            Self::TokenInvalid => "AUTH_TOKEN_INVALID",
            Self::TokenExpired => "AUTH_TOKEN_EXPIRED",
            Self::Unauthorized => "AUTH_UNAUTHORIZED",
            Self::SignatureInvalid => "AUTH_SIGNATURE_INVALID",
            Self::AuthenticationRequired => "AUTHENTICATION_REQUIRED",
            Self::RateLimitExceeded => "RATE_LIMIT_EXCEEDED",
        }
    }

    pub fn http_status(&self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::FORBIDDEN,
            Self::RateLimitExceeded => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::UNAUTHORIZED,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Error)]
pub enum AuthError {
    #[error("Authentication token missing")]
    MissingToken,
    #[error("Authentication token expired")]
    ExpiredToken,
    #[error("Invalid token signature")]
    InvalidSignature,
    #[error("Invalid authentication token: {0}")]
    InvalidToken(String),
    #[error("Unauthorized: insufficient permissions")]
    Unauthorized(String),
    #[error("Authentication required")]
    AuthenticationRequired,
    #[error("Rate limit exceeded")]
    RateLimitExceeded,
}

impl AuthError {
    pub fn code(&self) -> AuthErrorCode {
        match self {
            Self::MissingToken => AuthErrorCode::TokenMissing,
            Self::ExpiredToken => AuthErrorCode::TokenExpired,
            Self::InvalidSignature => AuthErrorCode::SignatureInvalid,
            Self::InvalidToken(_) => AuthErrorCode::TokenInvalid,
            Self::Unauthorized(_) => AuthErrorCode::Unauthorized,
            Self::AuthenticationRequired => AuthErrorCode::AuthenticationRequired,
            Self::RateLimitExceeded => AuthErrorCode::RateLimitExceeded,
        }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let code = self.code();
        (
            code.http_status(),
            Json(json!({
                "success": false,
                "code": code.as_str(),
                "error": self.to_string()
            })),
        )
            .into_response()
    }
}
