use futures_util::StreamExt;
use reqwest::{Response, StatusCode};

use crate::error::{QuesadillaError, Result};

const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const UNKNOWN_ERROR_CODE: &str = "unknown";

#[derive(Debug, serde::Deserialize)]
struct ApiErrorBody {
    code: Option<String>,
    message: Option<String>,
}

pub(crate) async fn read_api_response(
    response: Response,
    method: &str,
    route: &'static str,
) -> Result<Vec<u8>> {
    let status = response.status();
    let body = read_response_body(response).await?;
    if status.is_success() {
        return Ok(body);
    }
    let context = ErrorContext {
        method,
        route,
        status,
    };
    Err(matador_api_error(context, &body))
}

struct ErrorContext<'a> {
    method: &'a str,
    route: &'static str,
    status: StatusCode,
}

struct ErrorText {
    code: String,
    message: String,
}

fn matador_api_error(context: ErrorContext<'_>, body: &[u8]) -> QuesadillaError {
    let text = extract_error_text(body, context.status);
    QuesadillaError::MatadorApi {
        method: context.method.to_owned(),
        route: context.route,
        status: context.status.as_u16(),
        code: sanitize_error_text(text.code),
        message: sanitize_error_text(text.message),
    }
}

fn extract_error_text(body: &[u8], status: StatusCode) -> ErrorText {
    let error_body = serde_json::from_slice::<ApiErrorBody>(body).ok();
    let fallback = fallback_error_text(body, status);
    match error_body {
        Some(error) => ErrorText {
            code: error.code.unwrap_or_else(|| UNKNOWN_ERROR_CODE.to_owned()),
            message: error.message.unwrap_or(fallback),
        },
        None => ErrorText {
            code: UNKNOWN_ERROR_CODE.to_owned(),
            message: fallback,
        },
    }
}

async fn read_response_body(response: Response) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|error| error.without_url())?;
        if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
            return Err(QuesadillaError::ResponseBodyTooLarge {
                limit: MAX_RESPONSE_BYTES,
            });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn fallback_error_text(body: &[u8], status: StatusCode) -> String {
    if body.is_empty() {
        return status.canonical_reason().unwrap_or("HTTP error").to_owned();
    }
    let length = body.len().min(200);
    String::from_utf8_lossy(&body[..length]).into_owned()
}

fn sanitize_error_text(value: String) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}
