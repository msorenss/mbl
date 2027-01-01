use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use mbl_core::Error;
use serde_json::json;

/// HTTP wrapper around the domain error (IMPLEMENTATION.md Appendix A.1).
#[derive(Debug)]
pub struct ApiError(pub Error);

/// Why the server could not do what was asked, for the log that administrators read.
#[derive(Debug, Clone)]
pub(crate) struct FailureReason(pub String);

impl From<Error> for ApiError {
    fn from(err: Error) -> Self {
        Self(err)
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        Self(err.into())
    }
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match &self.0 {
            Error::NotFound => StatusCode::NOT_FOUND,
            Error::Unauthorized => StatusCode::UNAUTHORIZED,
            Error::Forbidden => StatusCode::FORBIDDEN,
            Error::Conflict(_) => StatusCode::CONFLICT,
            Error::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Error::External(_) | Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Error::TooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            Error::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Error::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let message = match &self.0 {
            Error::Internal(source) => {
                tracing::error!(error = %source, "internal error");
                "internal server error".to_owned()
            }
            other => other.to_string(),
        };
        let body = json!({ "error": { "code": self.0.code(), "message": message } });
        let mut response = (status, Json(body)).into_response();
        if let Error::Unavailable(reason) = &self.0 {
            response.extensions_mut().insert(FailureReason(reason.clone()));
        }
        if let Error::RateLimited { retry_after_secs } = self.0 {
            response.headers_mut().insert(header::RETRY_AFTER, retry_after_secs.into());
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_status_codes() {
        assert_eq!(ApiError(Error::NotFound).status(), StatusCode::NOT_FOUND);
        assert_eq!(
            ApiError(Error::Validation("x".into())).status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            ApiError(Error::internal(std::io::Error::other("secret"))).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn the_log_gets_the_reason_for_what_is_unavailable_only() {
        let reason = |error: Error| {
            ApiError(error).into_response().extensions().get::<FailureReason>().map(|r| r.0.clone())
        };
        assert_eq!(reason(Error::Unavailable("no answer".into())).as_deref(), Some("no answer"));
        assert!(reason(Error::Validation("a title".into())).is_none());
    }
}
