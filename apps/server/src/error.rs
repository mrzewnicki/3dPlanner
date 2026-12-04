use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use shared::ApiError;
use std::fmt;
use storage::StorageError;
use tracing::error;

#[derive(Debug)]
pub struct AppError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl AppError {
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal",
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request",
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: message.into(),
        }
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: "conflict",
            message: message.into(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            error!(code = self.code, message = %self.message, "request failed");
        }
        let body = ApiError::new(self.code, self.message);
        (self.status, Json(body)).into_response()
    }
}

impl From<crate::config::ConfigError> for AppError {
    fn from(value: crate::config::ConfigError) -> Self {
        Self::bad_request(value.to_string())
    }
}

impl From<StorageError> for AppError {
    fn from(value: StorageError) -> Self {
        match value {
            StorageError::NotFound(msg) => Self::not_found(msg),
            StorageError::Conflict(msg) => Self::conflict(msg),
            StorageError::Validation(msg) => Self::bad_request(msg),
            StorageError::Backend(msg) => Self::internal(msg),
        }
    }
}

impl From<persistence::PersistenceError> for AppError {
    fn from(value: persistence::PersistenceError) -> Self {
        Self::internal(value.to_string())
    }
}

impl From<ai::AiError> for AppError {
    fn from(value: ai::AiError) -> Self {
        match value {
            ai::AiError::Disabled(msg) => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "ai_disabled",
                message: msg,
            },
            ai::AiError::Unavailable(msg) => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "ai_unavailable",
                message: msg,
            },
            ai::AiError::InvalidRequest(msg)
            | ai::AiError::Validation(msg)
            | ai::AiError::UnsupportedMedia(msg) => Self::bad_request(msg),
            ai::AiError::JobNotFound(msg) => Self::not_found(msg),
            ai::AiError::Timeout(msg) => Self {
                status: StatusCode::GATEWAY_TIMEOUT,
                code: "ai_timeout",
                message: msg,
            },
            ai::AiError::Provider(msg) => Self {
                status: StatusCode::BAD_GATEWAY,
                code: "ai_provider",
                message: msg,
            },
        }
    }
}

impl From<product::ProductError> for AppError {
    fn from(value: product::ProductError) -> Self {
        match value {
            product::ProductError::InvalidUrl(msg)
            | product::ProductError::Incomplete(msg)
            | product::ProductError::Parse(msg)
            | product::ProductError::UnsupportedContent(msg) => Self::bad_request(msg),
            product::ProductError::Blocked(msg) => Self {
                status: StatusCode::FORBIDDEN,
                code: "ssrf_blocked",
                message: msg,
            },
            product::ProductError::TooLarge(max) => {
                Self::bad_request(format!("response too large (max {max} bytes)"))
            }
            product::ProductError::Timeout(msg) => Self {
                status: StatusCode::GATEWAY_TIMEOUT,
                code: "product_timeout",
                message: msg,
            },
            product::ProductError::Fetch(msg) => Self {
                status: StatusCode::BAD_GATEWAY,
                code: "product_fetch",
                message: msg,
            },
        }
    }
}
