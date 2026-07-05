use std::sync::{Arc, Mutex};
use anyhow::{Context, Result};
use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::StatusCode,
    response::Response,
    routing::{get, post},
    Router,
};
use chrono::{Local, Utc};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::{agent, config::Config, cost, db};

#[derive(Clone, Debug)]
pub enum ProxyEvent {
    NewRequest {
        agent: String,
        model: String,
        input_tokens: i64,
        output_tokens: i64,
        cost_usd: f64,
        timestamp: i64,
    },
    SessionUpdated {
        total_cost_usd: f64,
        total_input_tokens: i64,
        total_output_tokens: i64,
    },
}

pub struct ProxyState {
    pub db_conn: Arc<Mutex<rusqlite::Connection>>,
    pub session_id: Arc<Mutex<String>>,
    pub tx: broadcast::Sender<ProxyEvent>,
    pub config: Config,
    client: reqwest::Client,
}

pub fn new_state(conn: rusqlite::Connection, config: Config) -> (Arc<ProxyState>, broadcast::Receiver<ProxyEvent>) {
    let (tx, rx) = broadcast::channel(256);
    let state = Arc::new(ProxyState {
        db_conn: Arc::new(Mutex::new(conn)),
        session_id: Arc::new(Mutex::new(String::new())),
        tx,
        config,
        client: reqwest::Client::new(),
    });
    (state, rx)
}

pub async fn start_proxy(state: Arc<ProxyState>, port: u16) -> Result<()> {
    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/v1/messages", post(claude_handler))
        .route("/v1/chat/completions", post(openai_handler))
        .route("/v1beta/*rest", post(gemini_handler))
        .with_state(state);

    let addr = format!("127.0.0.1:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("failed to bind to {}", addr))?;
    axum::serve(listener, app)
        .await
        .context("proxy server error")
}

async fn health_handler() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({"status": "ok", "version": "0.1.0"}))
}

async fn claude_handler(State(state): State<Arc<ProxyState>>, req: Request) -> Response {
    do_proxy(state, req, "https://api.anthropic.com").await
}

async fn openai_handler(State(state): State<Arc<ProxyState>>, req: Request) -> Response {
    do_proxy(state, req, "https://api.openai.com").await
}

async fn gemini_handler(State(state): State<Arc<ProxyState>>, req: Request) -> Response {
    do_proxy(state, req, "https://generativelanguage.googleapis.com").await
}

async fn do_proxy(
    state: Arc<ProxyState>,
    req: Request,
    upstream_base: &str,
) -> Response {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_string();
    let query = parts
        .uri
        .query()
        .map(|q| format!("?{}", q))
        .unwrap_or_default();
    let upstream_url = format!("{}{}{}", upstream_base, path, query);

    let body_bytes = match to_bytes(body, 10 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return error_response(StatusCode::BAD_REQUEST, "failed to read request body"),
    };

    let detected_agent = agent::detect_agent(&path, &parts.headers, &body_bytes);

    let hop_by_hop: &[&str] = &[
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailers",
        "upgrade",
    ];

    let mut req_builder = state.client.post(&upstream_url);
    for (name, value) in &parts.headers {
        if !hop_by_hop.contains(&name.as_str()) {
            req_builder = req_builder.header(name.as_str(), value.clone());
        }
    }

    let upstream_resp = match req_builder.body(body_bytes.clone()).send().await {
        Ok(r) => r,
        Err(_) => return error_response(StatusCode::BAD_GATEWAY, "upstream request failed"),
    };

    let status = upstream_resp.status();
    let resp_headers = upstream_resp.headers().clone();
    let resp_bytes = match upstream_resp.bytes().await {
        Ok(b) => b,
        Err(_) => {
            return error_response(StatusCode::BAD_GATEWAY, "failed to read upstream response")
        }
    };

    // Non-blocking: parse tokens and write to DB without holding up the caller
    {
        let state = state.clone();
        let body_bytes = body_bytes.clone();
        let resp_bytes = resp_bytes.clone();
        let detected_agent = detected_agent.clone();
        tokio::spawn(async move {
            record_request(&state, &body_bytes, &resp_bytes, detected_agent).await;
        });
    }

    let mut builder = Response::builder().status(status);
    for (name, value) in &resp_headers {
        let n = name.as_str();
        if n != "transfer-encoding" && n != "content-length" {
            builder = builder.header(name, value);
        }
    }
    builder
        .body(Body::from(resp_bytes))
        .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "response build error"))
}

async fn record_request(
    state: &ProxyState,
    _req_body: &bytes::Bytes,
    resp_body: &bytes::Bytes,
    agent: agent::Agent,
) {
    if let agent::Agent::Unknown(_) = &agent {
        tracing::warn!("{} agent — skipping token record", agent.display_name());
        return;
    }

    if !cost::is_agent_tracked(agent.as_str(), &state.config) {
        return;
    }

    let usage = match &agent {
        agent::Agent::ClaudeCode => cost::parse_anthropic_response(resp_body),
        agent::Agent::Codex => cost::parse_openai_response(resp_body),
        agent::Agent::GeminiCli => cost::parse_gemini_response(resp_body),
        agent::Agent::Unknown(_) => unreachable!(),
    };

    let Some(mut usage) = usage else {
        tracing::warn!(
            "failed to parse token usage for agent: {}",
            agent.display_name()
        );
        return;
    };

    usage.cost_usd = cost::calculate_cost_with_config(
        usage.input_tokens,
        usage.output_tokens,
        agent.as_str(),
        &state.config,
    );

    let session_id = state.session_id.lock().unwrap().clone();
    if session_id.is_empty() {
        return;
    }

    let timestamp = Utc::now().timestamp();
    let today = Local::now().format("%Y-%m-%d").to_string();

    let record = db::Request {
        id: Uuid::new_v4().to_string(),
        session_id: session_id.clone(),
        agent: agent.as_str().to_string(),
        model: usage.model.clone(),
        timestamp,
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        cost_usd: usage.cost_usd,
    };

    if let Ok(conn) = state.db_conn.lock() {
        let _ = db::insert_request(&conn, &record);
        let _ = db::update_session_totals(
            &conn,
            &session_id,
            usage.input_tokens,
            usage.output_tokens,
            usage.cost_usd,
        );
        let _ = db::upsert_daily_total(
            &conn,
            &today,
            agent.as_str(),
            usage.input_tokens,
            usage.output_tokens,
            usage.cost_usd,
        );
    }

    let _ = state.tx.send(ProxyEvent::NewRequest {
        agent: agent.as_str().to_string(),
        model: usage.model.clone(),
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        cost_usd: usage.cost_usd,
        timestamp,
    });

    let _ = state.tx.send(ProxyEvent::SessionUpdated {
        total_cost_usd: usage.cost_usd,
        total_input_tokens: usage.input_tokens,
        total_output_tokens: usage.output_tokens,
    });
}

fn error_response(status: StatusCode, msg: &str) -> Response {
    Response::builder()
        .status(status)
        .body(Body::from(msg.to_string()))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn test_proxy_state_creation() {
        let conn = Connection::open_in_memory().expect("in-memory db");
        let (state, _rx) = new_state(conn, crate::config::Config::default());
        let session_id = state.session_id.lock().unwrap();
        assert!(session_id.is_empty());
    }

    #[tokio::test]
    async fn test_health_endpoint() {
        let conn = Connection::open_in_memory().expect("in-memory db");
        let (state, _rx) = new_state(conn, crate::config::Config::default());

        tokio::spawn(async move {
            start_proxy(state, 17878).await.ok();
        });

        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

        let resp = reqwest::Client::new()
            .get("http://127.0.0.1:17878/health")
            .send()
            .await
            .expect("health request failed");

        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = resp.json().await.expect("json parse");
        assert_eq!(body["status"], "ok");
        assert_eq!(body["version"], "0.1.0");
    }
}



