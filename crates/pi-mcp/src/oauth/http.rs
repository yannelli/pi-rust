//! HTTP requests of the OAuth flow, bounded by a timeout and cancellable.

use std::time::Duration;

use reqwest::RequestBuilder;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::error::OAuthError;
use crate::transport::http::read_body_limited;

/// Limit of a response body. Metadata, registration and token responses are a few KiB.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// The HTTP client of an OAuth flow. Every request stops when `cancel` fires.
#[derive(Clone)]
pub struct OAuthHttp {
    pub client: reqwest::Client,
    /// Limit of each request, including its body.
    pub timeout: Option<Duration>,
    pub cancel: Option<CancellationToken>,
}

impl Default for OAuthHttp {
    fn default() -> Self {
        Self::new(pi_ai::http_client().clone())
    }
}

/// A response with its whole body.
pub(crate) struct OAuthResponse {
    pub status: u16,
    pub text: String,
}

impl OAuthResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Result<Value, OAuthError> {
        serde_json::from_str(&self.text).map_err(|error| OAuthError::other(format!("Invalid JSON response: {error}")))
    }
}

impl OAuthHttp {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client, timeout: None, cancel: None }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn with_cancel(mut self, cancel: CancellationToken) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(CancellationToken::is_cancelled)
    }

    pub(crate) async fn execute(&self, mut request: RequestBuilder) -> Result<OAuthResponse, OAuthError> {
        if let Some(timeout) = self.timeout {
            request = request.timeout(timeout);
        }
        let work = async {
            let mut response = request.send().await.map_err(map_error)?;
            let status = response.status().as_u16();
            let (body, exceeded) = read_body_limited(&mut response, MAX_RESPONSE_BYTES, map_error).await?;
            if exceeded {
                return Err(OAuthError::other(format!("OAuth response exceeds {MAX_RESPONSE_BYTES} bytes")));
            }
            Ok(OAuthResponse { status, text: String::from_utf8_lossy(&body).into_owned() })
        };
        match &self.cancel {
            None => work.await,
            Some(cancel) => tokio::select! {
                result = work => result,
                _ = cancel.cancelled() => Err(OAuthError::Aborted),
            },
        }
    }
}

fn map_error(error: reqwest::Error) -> OAuthError {
    if error.is_timeout() {
        OAuthError::other("The operation was aborted due to timeout")
    } else {
        OAuthError::from_reqwest(error)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// Answers one request with a chunked body of `len` bytes and returns its URL.
    async fn serve_body(len: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request).await;
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n";
            let _ = socket.write_all(head.as_bytes()).await;
            let chunk = vec![b' '; 64 * 1024];
            let mut left = len;
            while left > 0 {
                let size = left.min(chunk.len());
                let frame = [format!("{size:x}\r\n").as_bytes(), &chunk[..size], b"\r\n"].concat();
                if socket.write_all(&frame).await.is_err() {
                    return;
                }
                left -= size;
            }
            let _ = socket.write_all(b"0\r\n\r\n").await;
        });
        url
    }

    fn client() -> OAuthHttp {
        OAuthHttp::new(reqwest::Client::builder().no_proxy().build().unwrap())
    }

    #[tokio::test]
    async fn a_response_over_the_limit_fails_without_reading_it_whole() {
        let url = serve_body(MAX_RESPONSE_BYTES + 1).await;
        let http = client();
        let error = http.execute(http.client.get(url)).await.err().expect("an oversized body fails");
        assert!(error.to_string().contains(&format!("exceeds {MAX_RESPONSE_BYTES} bytes")), "{error}");
    }

    #[tokio::test]
    async fn a_response_at_the_limit_is_read() {
        let url = serve_body(MAX_RESPONSE_BYTES).await;
        let http = client();
        let response = http.execute(http.client.get(url)).await.expect("a body at the limit is read");
        assert!(response.ok());
        assert_eq!(response.text.len(), MAX_RESPONSE_BYTES);
    }
}
