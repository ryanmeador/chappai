use anyhow::{Context, Result, bail};
use std::time::Duration;
use ureq::Agent;

pub struct HttpClient {
    agent: Agent,
}

pub struct HttpResponse {
    pub status: u16,
    pub etag: Option<String>,
    pub body: String,
}

impl HttpClient {
    pub fn new(timeout: Duration) -> Self {
        let config = Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build();
        Self {
            agent: config.into(),
        }
    }

    pub fn get(&self, url: &str) -> Result<HttpResponse> {
        let response = self
            .agent
            .get(url)
            .call()
            .with_context(|| format!("GET {url}"))?;
        response_parts(response)
    }

    pub fn get_status(&self, url: &str) -> Result<u16> {
        let response = self
            .agent
            .get(url)
            .call()
            .with_context(|| format!("GET {url}"))?;
        Ok(response.status().as_u16())
    }

    pub fn send_json(
        &self,
        method: &str,
        url: &str,
        payload: &str,
        etag: Option<&str>,
    ) -> Result<HttpResponse> {
        let mut request = match method {
            "PATCH" => self.agent.patch(url),
            "POST" => self.agent.post(url),
            "PUT" => self.agent.put(url),
            _ => bail!("unsupported HTTP method {method}"),
        }
        .header("Content-Type", "application/json");
        if let Some(etag) = etag {
            request = request.header("If-Match", etag);
        }
        let response = request
            .send(payload.as_bytes())
            .with_context(|| format!("{method} {url}"))?;
        response_parts(response)
    }
}

fn response_parts(mut response: ureq::http::Response<ureq::Body>) -> Result<HttpResponse> {
    let status = response.status().as_u16();
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = response
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .context("read HTTP response body")?;
    Ok(HttpResponse { status, etag, body })
}
