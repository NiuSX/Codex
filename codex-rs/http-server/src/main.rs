#![recursion_limit = "256"]

//! RESTful HTTP + SSE front door for the Codex agent backend.
//!
//! The process embeds the same `app-server` runtime used by the CLI, but
//! exposes a small resource-oriented API instead of JSON-RPC over stdio or
//! WebSocket:
//!
//! - `POST   /v1/threads`
//! - `GET    /v1/threads/{thread_id}`
//! - `DELETE /v1/threads/{thread_id}`
//! - `POST   /v1/threads/{thread_id}/turns`
//! - `POST   /v1/threads/{thread_id}/turns/{turn_id}/interrupt`
//! - `GET    /v1/threads/{thread_id}/events` (SSE)
//! - `GET    /v1/events` (SSE, all threads)
//!
//! Requests are translated into `app-server` RPCs internally. Server
//! notifications are fanned out to all SSE subscribers.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering;

use anyhow::Context;
use axum::Json;
use axum::Router;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::Request;
use axum::extract::State;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::response::sse::Event;
use axum::response::sse::KeepAlive;
use axum::response::sse::Sse;
use axum::routing::get;
use axum::routing::post;
use clap::Parser;
use codex_app_server_client::DEFAULT_IN_PROCESS_CHANNEL_CAPACITY;
use codex_app_server_client::EmbeddedNetworkPolicy;
use codex_app_server_client::EnvironmentManager;
use codex_app_server_client::ExecServerRuntimeOptions;
use codex_app_server_client::InProcessAppServerClient;
use codex_app_server_client::InProcessAppServerRequestHandle;
use codex_app_server_client::InProcessClientStartArgs;
use codex_app_server_client::InProcessServerEvent;
use codex_app_server_client::TypedRequestError;
use codex_app_server_protocol::AskForApproval as ApiAskForApproval;
use codex_app_server_protocol::ClientRequest;
use codex_app_server_protocol::JSONRPCErrorError;
use codex_app_server_protocol::RequestId;
use codex_app_server_protocol::ServerNotification;
use codex_app_server_protocol::ServerRequest;
use codex_app_server_protocol::ThreadDeleteParams;
use codex_app_server_protocol::ThreadDeleteResponse;
use codex_app_server_protocol::ThreadReadParams;
use codex_app_server_protocol::ThreadReadResponse;
use codex_app_server_protocol::ThreadStartParams;
use codex_app_server_protocol::ThreadStartResponse;
use codex_app_server_protocol::TurnInterruptParams;
use codex_app_server_protocol::TurnInterruptResponse;
use codex_app_server_protocol::TurnStartParams;
use codex_app_server_protocol::TurnStartResponse;
use codex_app_server_protocol::UserInput;
use codex_arg0::Arg0DispatchPaths;
use codex_config::CloudConfigBundleLoader;
use codex_config::LoaderOverrides;
use codex_core::config::ConfigBuilder;
use codex_core::config::ConfigOverrides;
use codex_core::init_state_db;
use codex_feedback::CodexFeedback;
use codex_protocol::protocol::AskForApproval as CoreAskForApproval;
use codex_protocol::protocol::SessionSource;
use futures::StreamExt;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use tokio::sync::broadcast;
use tokio::sync::oneshot;
use tokio_stream::wrappers::BroadcastStream;
use tracing::info;
use tracing::warn;
use tracing_subscriber::EnvFilter;

const APPROVAL_UNSUPPORTED_MESSAGE: &str =
    "approval and elicitation requests are not supported by this HTTP server";

#[derive(Debug, Parser)]
#[command(name = "codex-http-server", version)]
struct Args {
    /// Address to bind the HTTP server to.
    #[arg(long, env = "CODEX_HTTP_BIND", default_value = "127.0.0.1:8787")]
    bind: SocketAddr,

    /// Override the Codex home directory.
    #[arg(long, env = "CODEX_HOME")]
    codex_home: Option<PathBuf>,

    /// Default working directory for new threads.
    #[arg(long)]
    cwd: Option<PathBuf>,

    /// Default model for new threads.
    #[arg(long)]
    model: Option<String>,
}

#[derive(Clone)]
struct AppState {
    client: InProcessAppServerRequestHandle,
    events: broadcast::Sender<EventFrame>,
    next_request_id: Arc<AtomicI64>,
}

impl AppState {
    fn next_request_id(&self) -> RequestId {
        RequestId::Integer(self.next_request_id.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventFrame {
    method: String,
    thread_id: Option<String>,
    params: Value,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "invalid_request",
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: message.into(),
        }
    }

    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "backend_unavailable",
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
            message: message.into(),
        }
    }

    fn from_typed(err: TypedRequestError) -> Self {
        match err {
            TypedRequestError::Transport { method, source } => {
                Self::unavailable(format!("{method} transport error: {source}"))
            }
            TypedRequestError::Server { method, source } => {
                let message = format!("{method} failed: {}", source.message);
                if source.message.to_ascii_lowercase().contains("not found") {
                    Self::not_found(message)
                } else {
                    Self::bad_request(message)
                }
            }
            TypedRequestError::Deserialize { method, source } => {
                Self::internal(format!("{method} response decode failed: {source}"))
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": {
                    "code": self.code,
                    "message": self.message,
                }
            })),
        )
            .into_response()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateThreadRequest {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    ephemeral: Option<bool>,
    #[serde(default, alias = "approval_policy")]
    approval_policy: Option<ApiAskForApproval>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateTurnRequest {
    #[serde(default)]
    input: Option<TurnInput>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default, alias = "approval_policy")]
    approval_policy: Option<ApiAskForApproval>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TurnInput {
    Text(String),
    Items(Vec<UserInput>),
}

#[derive(Debug, Default, Deserialize)]
struct ReadThreadQuery {
    #[serde(default, alias = "includeTurns")]
    include_turns: bool,
}

fn main() -> anyhow::Result<()> {
    codex_arg0::arg0_dispatch_or_else(|arg0_paths| async move { run(arg0_paths).await })
}

async fn run(arg0_paths: Arg0DispatchPaths) -> anyhow::Result<()> {
    init_tracing();
    let Args {
        bind,
        codex_home,
        cwd,
        model,
    } = Args::parse();

    let codex_home = match codex_home {
        Some(path) => path,
        None => codex_core::config::find_codex_home()?.to_path_buf(),
    };

    let overrides = ConfigOverrides {
        model,
        cwd,
        approval_policy: Some(CoreAskForApproval::Never),
        ..Default::default()
    };

    let config = ConfigBuilder::default()
        .codex_home(codex_home)
        .harness_overrides(overrides)
        .build()
        .await
        .context("failed to load Codex configuration")?;

    let current_exe = arg0_paths
        .codex_self_exe
        .clone()
        .context("failed to resolve current executable")?;
    let local_runtime_paths =
        ExecServerRuntimeOptions::new(current_exe, arg0_paths.codex_linux_sandbox_exe.clone())
    .context("failed to initialize local exec-server runtime options")?;
    let embedded_network_policy = EmbeddedNetworkPolicy::default();
    let environment_manager = EnvironmentManager::from_codex_home(
        config.codex_home.clone(),
        Some(local_runtime_paths),
        embedded_network_policy.bind(config.http_client_factory()),
    )
    .await
    .map_err(|err| anyhow::anyhow!("failed to initialize environment manager: {err}"))?;

    let state_db = init_state_db(&config).await;
    let loader_overrides = LoaderOverrides {
        default_cwd: Some(config.cwd.clone()),
        ..Default::default()
    };

    let start_args = InProcessClientStartArgs {
        required_human_approval: false,
        arg0_paths,
        config: Arc::new(config),
        cli_overrides: Vec::new(),
        loader_overrides,
        strict_config: false,
        cloud_config_bundle: CloudConfigBundleLoader::default(),
        embedded_network_policy,
        feedback: CodexFeedback::new(),
        log_db: None,
        state_db,
        environment_manager: Arc::new(environment_manager),
        config_warnings: Vec::new(),
        session_source: SessionSource::Custom("http".to_string()),
        enable_codex_api_key_env: true,
        client_name: "codex-http-server".to_string(),
        client_version: env!("CARGO_PKG_VERSION").to_string(),
        experimental_api: true,
        mcp_server_openai_form_elicitation: false,
        opt_out_notification_methods: Vec::new(),
        channel_capacity: DEFAULT_IN_PROCESS_CHANNEL_CAPACITY,
    };

    let client = InProcessAppServerClient::start(start_args)
        .await
        .context("failed to start embedded app-server")?;
    let client_handle = client.request_handle();
    let (events_tx, _) = broadcast::channel::<EventFrame>(1024);
    let state = AppState {
        client: client_handle,
        events: events_tx.clone(),
        next_request_id: Arc::new(AtomicI64::new(1)),
    };
    let (shutdown_tx, event_loop) = spawn_event_loop(client, events_tx);

    let app = router(state);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .with_context(|| format!("failed to bind HTTP server to {bind}"))?;
    info!(address = %bind, "codex-http-server listening");

    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await;

    let _ = shutdown_tx.send(());
    let _ = event_loop.await;
    serve_result.context("HTTP server failed")?;
    Ok(())
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/v1/threads", post(create_thread))
        .route(
            "/v1/threads/{thread_id}",
            get(get_thread).delete(delete_thread),
        )
        .route("/v1/threads/{thread_id}/turns", post(create_turn))
        .route(
            "/v1/threads/{thread_id}/turns/{turn_id}/interrupt",
            post(interrupt_turn),
        )
        .route(
            "/v1/threads/{thread_id}/events",
            get(stream_thread_events),
        )
        .route("/v1/events", get(stream_all_events))
        .with_state(state)
        .layer(axum::middleware::from_fn(cors))
}

async fn cors(request: Request, next: Next) -> Response {
    if request.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        add_cors_headers(&mut response);
        return response;
    }

    let mut response = next.run(request).await;
    add_cors_headers(&mut response);
    response
}

fn add_cors_headers(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type, authorization"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("location"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("86400"),
    );
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .try_init();
}

fn spawn_event_loop(
    mut client: InProcessAppServerClient,
    events: broadcast::Sender<EventFrame>,
) -> (oneshot::Sender<()>, tokio::task::JoinHandle<()>) {
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let handle = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                event = client.next_event() => {
                    let Some(event) = event else {
                        break;
                    };
                    match event {
                        InProcessServerEvent::ServerNotification(notification) => {
                            if let Some(frame) = notification_to_frame(notification.as_ref()) {
                                let _ = events.send(frame);
                            }
                        }
                        InProcessServerEvent::ServerRequest(request) => {
                            let request_id = request.id().clone();
                            if let Some(frame) = server_request_to_frame(request.as_ref()) {
                                let _ = events.send(frame);
                            }
                            let error = JSONRPCErrorError {
                                code: -32000,
                                message: APPROVAL_UNSUPPORTED_MESSAGE.to_string(),
                                data: None,
                            };
                            if let Err(err) =
                                client.reject_server_request(request_id, error).await
                            {
                                warn!(%err, "failed to reject unsupported app-server request");
                            }
                        }
                        InProcessServerEvent::Lagged { skipped } => {
                            let _ = events.send(EventFrame {
                                method: "transport/lagged".to_string(),
                                thread_id: None,
                                params: json!({ "skipped": skipped }),
                            });
                        }
                    }
                }
            }
        }
        if let Err(err) = client.shutdown().await {
            warn!(%err, "embedded app-server shutdown failed");
        }
    });
    (shutdown_tx, handle)
}

fn notification_to_frame(notification: &ServerNotification) -> Option<EventFrame> {
    let value = serde_json::to_value(notification).ok()?;
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("server/notification")
        .to_string();
    let params = value.get("params").cloned().unwrap_or(Value::Null);
    let thread_id = find_thread_id(&params);
    Some(EventFrame {
        method,
        thread_id,
        params,
    })
}

fn server_request_to_frame(request: &ServerRequest) -> Option<EventFrame> {
    let value = serde_json::to_value(request).ok()?;
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("server/request")
        .to_string();
    let params = value.get("params").cloned().unwrap_or(Value::Null);
    let thread_id = find_thread_id(&params);
    Some(EventFrame {
        method,
        thread_id,
        params,
    })
}

fn find_thread_id(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            for key in ["threadId", "thread_id"] {
                if let Some(thread_id) = map.get(key).and_then(Value::as_str) {
                    return Some(thread_id.to_string());
                }
            }
            map.values().find_map(find_thread_id)
        }
        Value::Array(items) => items.iter().find_map(find_thread_id),
        _ => None,
    }
}

fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn create_thread(
    State(state): State<AppState>,
    Json(request): Json<CreateThreadRequest>,
) -> Result<Response, ApiError> {
    let params = ThreadStartParams {
        model: request.model,
        cwd: request
            .cwd
            .map(|path| path.to_string_lossy().into_owned()),
        ephemeral: Some(request.ephemeral.unwrap_or(false)),
        approval_policy: Some(
            request
                .approval_policy
                .unwrap_or(ApiAskForApproval::Never),
        ),
        ..Default::default()
    };

    let response = state
        .client
        .request_typed::<ThreadStartResponse>(ClientRequest::ThreadStart {
            request_id: state.next_request_id(),
            params,
        })
        .await
        .map_err(ApiError::from_typed)?;

    let thread_id = response.thread.id.clone();
    let location = format!("/v1/threads/{thread_id}");
    let mut response = Json(response).into_response();
    *response.status_mut() = StatusCode::CREATED;
    insert_location(&mut response, &location);
    Ok(response)
}

async fn get_thread(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Query(query): Query<ReadThreadQuery>,
) -> Result<Json<ThreadReadResponse>, ApiError> {
    let response = state
        .client
        .request_typed::<ThreadReadResponse>(ClientRequest::ThreadRead {
            request_id: state.next_request_id(),
            params: ThreadReadParams {
                thread_id,
                include_turns: query.include_turns,
            },
        })
        .await
        .map_err(ApiError::from_typed)?;
    Ok(Json(response))
}

async fn delete_thread(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let _: ThreadDeleteResponse = state
        .client
        .request_typed(ClientRequest::ThreadDelete {
            request_id: state.next_request_id(),
            params: ThreadDeleteParams {
                thread_id,
                saved_side_chat_ids: None,
            },
        })
        .await
        .map_err(ApiError::from_typed)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_turn(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(request): Json<CreateTurnRequest>,
) -> Result<Response, ApiError> {
    let CreateTurnRequest {
        input,
        text,
        cwd,
        model,
        approval_policy,
    } = request;
    let input = resolve_turn_input(input, text)?;

    let params = TurnStartParams {
        thread_id: thread_id.clone(),
        input,
        cwd,
        model,
        approval_policy,
        ..Default::default()
    };

    let response = state
        .client
        .request_typed::<TurnStartResponse>(ClientRequest::TurnStart {
            request_id: state.next_request_id(),
            params,
        })
        .await
        .map_err(ApiError::from_typed)?;

    let turn_id = response.turn.id.clone();
    let events_url = format!("/v1/threads/{thread_id}/events");
    let body = json!({
        "threadId": thread_id,
        "turnId": turn_id,
        "turn": response.turn,
        "eventsUrl": events_url,
    });
    let mut response = Json(body).into_response();
    *response.status_mut() = StatusCode::ACCEPTED;
    insert_location(&mut response, &events_url);
    Ok(response)
}

async fn interrupt_turn(
    State(state): State<AppState>,
    Path((thread_id, turn_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let _: TurnInterruptResponse = state
        .client
        .request_typed(ClientRequest::TurnInterrupt {
            request_id: state.next_request_id(),
            params: TurnInterruptParams { thread_id, turn_id },
        })
        .await
        .map_err(ApiError::from_typed)?;
    Ok(StatusCode::NO_CONTENT)
}

fn stream_thread_events(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let stream = filtered_event_stream(state.events.subscribe(), Some(thread_id));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn stream_all_events(
    State(state): State<AppState>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let stream = filtered_event_stream(state.events.subscribe(), None);
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn filtered_event_stream(
    receiver: broadcast::Receiver<EventFrame>,
    thread_id: Option<String>,
) -> impl futures::Stream<Item = Result<Event, Infallible>> {
    BroadcastStream::new(receiver).filter_map(move |item| {
        let thread_id = thread_id.clone();
        async move {
            let frame = item.ok()?;
            if let Some(expected) = thread_id.as_deref() {
                if let Some(actual) = frame.thread_id.as_deref() {
                    if actual != expected {
                        return None;
                    }
                }
            }
            let data = serde_json::to_string(&frame).ok()?;
            Some(Ok(Event::default().event(frame.method).data(data)))
        }
    })
}

fn resolve_turn_input(
    input: Option<TurnInput>,
    text: Option<String>,
) -> Result<Vec<UserInput>, ApiError> {
    match (input, text) {
        (Some(TurnInput::Text(text)), _) | (None, Some(text)) => {
            Ok(vec![UserInput::Text {
                text,
                text_elements: Vec::new(),
            }])
        }
        (Some(TurnInput::Items(items)), _) => Ok(items),
        (None, None) => Err(ApiError::bad_request(
            "request body must contain `input` or `text`",
        )),
    }
}

fn insert_location(response: &mut Response, location: &str) {
    if let Ok(value) = HeaderValue::from_str(location) {
        response.headers_mut().insert(header::LOCATION, value);
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    info!("shutdown signal received");
}
