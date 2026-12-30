use futures::{future::join_all, StreamExt};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use uuid::Uuid;

use crate::{
    diagnostic_budget::{
        self as budget, Binding, BudgetClient, BudgetControlError, BudgetEvidenceError,
    },
    providers::openai::OpenAIProvider,
    ChatRequest, ChatStreamEvent, EmbeddingRequest, EmbeddingResponse, LlmClient, LlmOperation,
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn missing_control_url_is_tested_in_an_isolated_process() {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "diagnostic_transport_tests::missing_control_url_child",
            "--ignored",
        ])
        .env_clear()
        .env("LLM_DIAGNOSTIC_BUDGET_ID", Uuid::new_v4().to_string())
        .env("INTERNAL_SERVICE_TOKEN", TOKEN)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("isolated configuration test deadline");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[tokio::test]
#[ignore = "executed by missing_control_url_is_tested_in_an_isolated_process with an isolated environment"]
async fn missing_control_url_child() {
    assert!(std::env::var_os("USER_SERVICE_URL").is_none());
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| json_reply(completion("ok", true))).await;
    let mut client = client(&control, &provider);
    client.budget = BudgetClient::from_environment();
    assert!(client.budget.is_err());
    assert!(client
        .chat(request())
        .await
        .unwrap_err()
        .is::<BudgetControlError>());
    assert_eq!(control.count(), 0);
    assert_eq!(provider.count(), 0);
}

pub(super) struct LocalHttp {
    pub(super) origin: String,
    requests: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for LocalHttp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl LocalHttp {
    pub(super) async fn start(
        reply: impl Fn(&str, &Value) -> Option<(u16, &'static str, Vec<u8>)> + Send + Sync + 'static,
    ) -> Self {
        Self::start_with_delay(Duration::ZERO, reply).await
    }

    async fn start_with_delay(
        delay: Duration,
        reply: impl Fn(&str, &Value) -> Option<(u16, &'static str, Vec<u8>)> + Send + Sync + 'static,
    ) -> Self {
        Self::start_with_delay_and_retry_after(delay, 0, reply).await
    }

    pub(super) async fn start_with_delay_and_retry_after(
        delay: Duration,
        retry_after: u64,
        reply: impl Fn(&str, &Value) -> Option<(u16, &'static str, Vec<u8>)> + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let reply = Arc::new(reply);
        let task = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                let (mut socket, _) = tokio::select! {
                    connection = listener.accept() => connection.unwrap(),
                    Some(result) = connections.join_next(), if !connections.is_empty() => {
                        result.unwrap();
                        continue;
                    }
                };
                let recorded = recorded.clone();
                let reply = reply.clone();
                connections.spawn(async move {
                let mut bytes = Vec::new();
                let (path, body) = tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        let mut chunk = [0; 4096];
                        let read = socket.read(&mut chunk).await.unwrap();
                        assert!(read > 0);
                        bytes.extend_from_slice(&chunk[..read]);
                        assert!(bytes.len() <= 32768);
                        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n")
                        {
                            let headers = std::str::from_utf8(&bytes[..end]).unwrap();
                            let length: usize = headers
                                .lines()
                                .find_map(|line| {
                                    line.to_ascii_lowercase()
                                        .strip_prefix("content-length: ")
                                        .map(str::to_owned)
                                })
                                .unwrap()
                                .parse()
                                .unwrap();
                            if bytes.len() < end + 4 + length {
                                continue;
                            }
                            let mut request_line = headers.split_whitespace();
                            assert_eq!(request_line.next(), Some("POST"));
                            let path = request_line.next().unwrap().to_owned();
                            break (
                                path,
                                serde_json::from_slice::<Value>(&bytes[end + 4..end + 4 + length])
                                    .unwrap(),
                            );
                        }
                    }
                })
                .await
                .unwrap();
                recorded.lock().unwrap().push(body.clone());
                if let Some((status, content_type, body)) = reply(&path, &body) {
                    // Test-only sentinel: keep an accepted request unanswered past its logical deadline.
                    if status == 0 {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        return;
                    }
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let headers = format!("HTTP/1.1 {status} Test\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nRetry-After: {retry_after}\r\n\r\n", body.len());
                    let _ = socket.write_all(headers.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                }
                });
            }
        });
        Self {
            origin,
            requests,
            task,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn json_reply(value: Value) -> Option<(u16, &'static str, Vec<u8>)> {
    Some((200, "application/json", serde_json::to_vec(&value).unwrap()))
}

pub(super) fn control_reply(path: &str, request: &Value) -> Option<(u16, &'static str, Vec<u8>)> {
    if path.ends_with("/reserve") {
        let embedding = request["operation"] == "embedding";
        json_reply(
            json!({"binding": request["binding"], "attempt_id": request["attempt_id"], "ordinal":1,
            "reservation":{"attempts":1,
                "tokens": if embedding { 8192 } else { 1048584 },
                "cost_micro_cny": if embedding { 8192 } else { 4194400 }}}),
        )
    } else {
        assert!(path.ends_with("/settle"));
        json_reply(request.clone())
    }
}

pub(super) fn request() -> ChatRequest {
    ChatRequest::new(
        LlmOperation::SetupConnection,
        budget::profile().model.clone(),
    )
    .message("user", "synthetic test")
    .max_tokens(8)
    .thinking(false)
}

pub(super) fn client(control: &LocalHttp, provider: &LocalHttp) -> LlmClient {
    let budget =
        BudgetClient::new(Binding::new(Uuid::new_v4()), &control.origin, TOKEN.into()).unwrap();
    LlmClient::diagnostic_test_client(Arc::new(budget), provider.origin.clone())
}

fn embedding_client(control: &LocalHttp, provider: &LocalHttp) -> LlmClient {
    let budget = BudgetClient::new(
        Binding::new_for_profile(Uuid::new_v4(), "four-layer-journey-diagnostic-v2"),
        &control.origin,
        TOKEN.into(),
    )
    .unwrap();
    LlmClient::diagnostic_test_client_for(
        Arc::new(budget),
        provider.origin.clone(),
        "openai",
        "https://api.openai.com",
    )
}

fn embedding(usage: bool, dimensions: usize) -> Value {
    json!({"model":"text-embedding-3-small", "data":[{"embedding":vec![0.25; dimensions]}],
        "usage": if usage { json!({"prompt_tokens":7,"total_tokens":7}) } else { Value::Null }})
}

fn embedding_request() -> EmbeddingRequest {
    EmbeddingRequest {
        model: "openai/text-embedding-3-small".into(),
        input: "synthetic memory".into(),
    }
}

fn completion(content: &str, usage: bool) -> Value {
    json!({"model":budget::profile().model, "choices":[{"message":{"content":content}, "finish_reason":"stop"}],
        "usage": if usage { json!({"prompt_tokens":10,"completion_tokens":2}) } else { Value::Null }})
}

#[tokio::test(flavor = "current_thread")]
async fn concurrent_canon_calls_settle_before_the_next_reservation() {
    #[derive(Default)]
    struct Ledger {
        charged: u64,
        peak: u64,
        attempts: u64,
        max_pending: usize,
        pending: std::collections::HashMap<String, u64>,
    }

    const CAP: u64 = 10_000_000;
    let profile = budget::profile_named("four-layer-journey-diagnostic-v4").unwrap();
    let ledger = Arc::new(Mutex::new(Ledger::default()));
    let observed = ledger.clone();
    let control = LocalHttp::start(move |path, body| {
        let mut ledger = observed.lock().unwrap();
        let attempt = body["attempt_id"].as_str().unwrap().to_owned();
        if path.ends_with("/reserve") {
            let output = body["output_limit"].as_u64().unwrap();
            let quote = profile.input_token_ceiling * profile.input_micro_cny
                + output * profile.output_micro_cny;
            if ledger.charged + quote > CAP {
                return Some((409, "application/json", b"{}".to_vec()));
            }
            ledger.charged += quote;
            ledger.attempts += 1;
            assert!(ledger.pending.insert(attempt, quote).is_none());
            ledger.peak = ledger.peak.max(ledger.charged);
            ledger.max_pending = ledger.max_pending.max(ledger.pending.len());
            json_reply(json!({
                "binding": body["binding"], "attempt_id": body["attempt_id"],
                "ordinal": ledger.attempts,
                "reservation": {"attempts": 1,
                    "tokens": profile.input_token_ceiling + output, "cost_micro_cny": quote}
            }))
        } else {
            assert!(path.ends_with("/settle"));
            let quote = ledger.pending.remove(&attempt).unwrap();
            let actual = body["usage"]["input_tokens"].as_u64().unwrap() * profile.input_micro_cny
                + body["usage"]["output_tokens"].as_u64().unwrap() * profile.output_micro_cny;
            ledger.charged = ledger.charged - quote + actual;
            json_reply(body.clone())
        }
    })
    .await;
    let provider = LocalHttp::start(|_, _| json_reply(completion("ok", true))).await;
    let binding = Binding::new_for_profile(Uuid::new_v4(), &profile.profile);
    let owner = BudgetClient::new(binding, &control.origin, TOKEN.into()).unwrap();
    let client = LlmClient::diagnostic_test_client(Arc::new(owner), provider.origin.clone());
    let entered = std::cell::Cell::new(0);
    let completed = std::cell::Cell::new(0);
    let mut calls = std::pin::pin!(join_all((0..4).map(|_| async {
        entered.set(entered.get() + 1);
        let result = client
            .chat(
                ChatRequest::new(LlmOperation::CanonExtraction, &profile.model)
                    .message("user", "synthetic Canon source")
                    .max_tokens(8192)
                    .thinking(false),
            )
            .await;
        completed.set(completed.get() + 1);
        result
    })));
    // No loopback task can run during this poll on the current thread.
    assert!(futures::poll!(&mut calls).is_pending());
    assert_eq!(entered.get(), 4, "initial Canon entrants");
    assert_eq!(completed.get(), 0, "initial Canon completions");
    assert_eq!((control.count(), provider.count()), (0, 0));
    let results = calls.await;
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    assert_eq!(provider.count(), 4);
    assert_eq!(control.count(), 8);
    let ledger = ledger.lock().unwrap();
    assert_eq!(ledger.attempts, 4);
    assert_eq!(ledger.max_pending, 1);
    assert!(ledger.pending.is_empty());
    assert!(ledger.peak <= CAP);
    assert_eq!(ledger.charged, 4 * (10 * 4 + 2 * 12));
}

#[tokio::test]
async fn queued_diagnostic_expiry_and_cancellation_never_dispatch() {
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| Some((0, "application/json", vec![]))).await;
    let client = Arc::new(client(&control, &provider));
    let active_client = client.clone();
    let active = tokio::spawn(async move { active_client.chat(request()).await });
    tokio::time::timeout(Duration::from_millis(100), async {
        while provider.count() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_millis(20);
    assert!(client
        .chat_with_deadline(request(), Some(deadline))
        .await
        .unwrap_err()
        .is::<BudgetControlError>());
    let mut cancelled = Box::pin(client.chat(request()));
    tokio::select! {
        result = &mut cancelled => panic!("queued call completed: {result:?}"),
        _ = tokio::time::sleep(Duration::from_millis(10)) => {}
    }
    drop(cancelled);
    assert_eq!(control.count(), 1);
    assert_eq!(provider.count(), 1);
    assert!(active
        .await
        .unwrap()
        .unwrap_err()
        .is::<BudgetEvidenceError>());
    assert_eq!(control.count(), 1, "unknown provider work never settles");
}

#[tokio::test]
async fn ordinary_requests_keep_immediate_eight_request_capacity() {
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| Some((0, "application/json", vec![]))).await;
    let mut client = client(&control, &provider);
    client.budget = Ok(None);
    let results = join_all((0..9).map(|_| client.chat(request()))).await;
    assert_eq!(
        results
            .iter()
            .filter(|result| {
                result
                    .as_ref()
                    .is_err_and(|error| error.to_string() == "LLM request capacity is busy")
            })
            .count(),
        1
    );
    assert_eq!(provider.count(), 8);
    assert_eq!(control.count(), 0);
}

#[test]
fn actual_wire_caps_and_fixed_identity_fail_closed() {
    let provider = OpenAIProvider::new(Some("https://api.deepseek.com"));
    let validate = |request: &ChatRequest| {
        budget::validate_dispatch(
            "deepseek",
            provider.base_url(),
            request,
            &provider.chat_wire_bytes(request).unwrap(),
        )
    };
    let mut boundary = request();
    let overhead =
        provider.chat_wire_bytes(&boundary).unwrap().len() - boundary.messages[0].content.len();
    boundary.messages[0].content = "x".repeat(262144 - overhead);
    assert!(validate(&boundary).is_ok());
    boundary.messages[0].content.push('x');
    assert!(validate(&boundary).is_err());
    boundary.messages[0].content = "\u{0001}".repeat(50000);
    assert!(
        validate(&boundary).is_err(),
        "JSON escaping counts actual bytes"
    );
    boundary = request();
    boundary.messages = vec![boundary.messages[0].clone(); 64];
    assert!(validate(&boundary).is_ok());
    boundary.messages.push(boundary.messages[0].clone());
    assert!(validate(&boundary).is_err());
    for thinking in [None, Some(true)] {
        let mut invalid = request();
        invalid.thinking = thinking;
        assert!(validate(&invalid).is_err());
    }
    for role in ["tool", "developer", "function"] {
        let mut invalid = request();
        invalid.messages[0].role = role.into();
        assert!(validate(&invalid).is_err());
    }
    for origin in [
        "http://api.deepseek.com",
        "https://api.deepseek.com/v1",
        "https://user:secret@api.deepseek.com",
        "https://api.deepseek.com?query",
        "https://api.deepseek.com#fragment",
        "https://@api.deepseek.com",
        "https://api.deep\nseek.com",
    ] {
        assert!(budget::validate_dispatch("deepseek", origin, &request(), b"{}").is_err());
    }
}

#[tokio::test]
async fn empty_json_without_explicit_completion_never_settles_or_falls_back() {
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| {
        let mut response = completion("", true);
        response["choices"][0]
            .as_object_mut()
            .unwrap()
            .remove("finish_reason");
        json_reply(response)
    })
    .await;
    let mut request = request();
    request.json_mode = true;
    assert!(client(&control, &provider)
        .chat(request)
        .await
        .unwrap_err()
        .is::<BudgetEvidenceError>());
    assert_eq!(control.count(), 1);
    assert_eq!(provider.count(), 1);
}

#[tokio::test]
async fn control_provider_and_settlement_deadlines_are_typed_and_never_retry() {
    for stage in ["reserve", "provider", "settle"] {
        for streaming in [false, true] {
            let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
            let handle = recorder.handle();
            let _guard = metrics::set_default_local_recorder(&recorder);
            let control = LocalHttp::start(move |path, body| {
                if path.ends_with(stage) {
                    Some((0, "application/json", vec![]))
                } else {
                    control_reply(path, body)
                }
            })
            .await;
            let provider = LocalHttp::start(move |_, _| {
                if stage == "provider" { Some((0, "application/json", vec![])) }
                else if streaming {
                    let frames = format!("data: {}\n\ndata: [DONE]\n\n", json!({"model":budget::profile().model, "choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2}}));
                    Some((200, "text/event-stream", frames.into_bytes()))
                } else { json_reply(completion("ok", true)) }
            }).await;
            let client = client(&control, &provider);
            let error = if streaming {
                match client.chat_stream(request()).await {
                    Ok(mut stream) => stream.next().await.unwrap().unwrap_err(),
                    Err(error) => error,
                }
            } else {
                client.chat(request()).await.unwrap_err()
            };
            if stage == "reserve" {
                assert!(error.is::<BudgetControlError>());
            } else {
                assert!(error.is::<BudgetEvidenceError>());
            }
            assert_eq!(provider.count(), usize::from(stage != "reserve"));
            assert_eq!(control.count(), if stage == "settle" { 2 } else { 1 });
            let attempts: f64 = handle
                .render()
                .lines()
                .filter(|line| line.starts_with("novelworld_llm_attempts_total{"))
                .map(|line| line.rsplit_once(' ').unwrap().1.parse::<f64>().unwrap())
                .sum();
            assert_eq!(
                attempts,
                if stage == "reserve" { 0.0 } else { 1.0 },
                "every dispatched attempt, including timeout, is counted once"
            );
        }
    }
}

#[tokio::test]
async fn positional_reserve_acknowledgements_never_dispatch() {
    let provider = reserve_test_provider().await;
    for mask in 1..8 {
        let control = control_with_reserve_reply(move |mut grant| {
            // Convert child objects before the root to keep all selected changes.
            for (bit, object, fields) in [
                (
                    2,
                    "/binding",
                    &["contract", "profile", "profile_sha256", "budget_id"][..],
                ),
                (
                    4,
                    "/reservation",
                    &["attempts", "tokens", "cost_micro_cny"][..],
                ),
                (
                    1,
                    "",
                    &["binding", "attempt_id", "ordinal", "reservation"][..],
                ),
            ] {
                if mask & bit != 0 {
                    let target = grant.pointer_mut(object).unwrap();
                    *target =
                        Value::Array(fields.iter().map(|field| target[*field].clone()).collect());
                }
            }
            serde_json::to_vec(&grant).unwrap()
        })
        .await;
        assert_unknown_reserve_ack(
            &control,
            &provider,
            &format!("positional grant mask {mask:03b}"),
        )
        .await;
    }
}

async fn control_with_reserve_reply(
    encode: impl Fn(Value) -> Vec<u8> + Send + Sync + 'static,
) -> LocalHttp {
    LocalHttp::start(move |path, request| {
        let (status, content_type, body) = control_reply(path, request)?;
        let body = if path.ends_with("/reserve") {
            encode(serde_json::from_slice(&body).unwrap())
        } else {
            body
        };
        Some((status, content_type, body))
    })
    .await
}

async fn reserve_test_provider() -> LocalHttp {
    LocalHttp::start(|path, _| {
        if path.ends_with("/embeddings") {
            json_reply(embedding(true, 1536))
        } else {
            json_reply(completion("ok", true))
        }
    })
    .await
}

async fn assert_unknown_reserve_ack(control: &LocalHttp, provider: &LocalHttp, case: &str) {
    let chat = client(control, provider).chat(request()).await;
    let after_chat = (control.count(), provider.count());
    let embed = embedding_client(control, provider)
        .embed(embedding_request())
        .await;
    assert_eq!(
        (after_chat, (control.count(), provider.count())),
        ((1, 0), (2, 0)),
        "{case}: expected one control request and zero provider requests per operation"
    );
    assert!(
        matches!(&chat, Err(error) if error.is::<BudgetControlError>()),
        "{case}: chat returned {chat:?}"
    );
    assert!(
        matches!(&embed, Err(error) if error.is::<BudgetControlError>()),
        "{case}: embedding returned {embed:?}"
    );
}

#[tokio::test]
async fn unknown_reserve_acknowledgements_never_dispatch_or_retry() {
    let provider = reserve_test_provider().await;
    let other_id = json!("550e8400-e29b-41d4-a716-446655440000");
    for (field, replacement) in [
        ("/binding/contract", json!("unknown-contract")),
        ("/binding/profile", json!("unknown-profile")),
        ("/binding/profile_sha256", json!("b".repeat(64))),
        ("/binding/budget_id", other_id.clone()),
        ("/attempt_id", other_id),
        ("/ordinal", json!(0)),
        ("/ordinal", json!(budget::profile().max_limits.attempts + 1)),
        ("/reservation/attempts", json!(0)),
        ("/reservation/tokens", json!(1)),
        ("/reservation/cost_micro_cny", json!(1)),
        ("/extra", json!(true)),
        ("/binding/extra", json!(true)),
        ("/reservation/extra", json!(true)),
    ] {
        let case = format!("{field} = {replacement}");
        let control = control_with_reserve_reply(move |mut grant| {
            let (object, key) = field.rsplit_once('/').unwrap();
            grant.pointer_mut(object).unwrap()[key] = replacement.clone();
            serde_json::to_vec(&grant).unwrap()
        })
        .await;
        assert_unknown_reserve_ack(&control, &provider, &case).await;
    }
    for (object, key) in [
        ("", "binding"),
        ("", "attempt_id"),
        ("", "ordinal"),
        ("", "reservation"),
        ("/binding", "budget_id"),
        ("/reservation", "cost_micro_cny"),
    ] {
        let control = control_with_reserve_reply(move |mut grant| {
            grant
                .pointer_mut(object)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key)
                .unwrap();
            serde_json::to_vec(&grant).unwrap()
        })
        .await;
        assert_unknown_reserve_ack(&control, &provider, &format!("missing {object}/{key}")).await;
    }
    for field in ["/binding/budget_id", "/attempt_id"] {
        let control = control_with_reserve_reply(move |mut grant| {
            let id = grant.pointer_mut(field).unwrap();
            *id = json!(id.as_str().unwrap().replace('-', ""));
            serde_json::to_vec(&grant).unwrap()
        })
        .await;
        assert_unknown_reserve_ack(&control, &provider, &format!("compact UUID at {field}")).await;
    }

    let duplicate = control_with_reserve_reply(|grant| {
        grant
            .to_string()
            .replacen("\"ordinal\":1", "\"ordinal\":1,\"ordinal\":1", 1)
            .into_bytes()
    })
    .await;
    assert_unknown_reserve_ack(&duplicate, &provider, "duplicate ordinal").await;

    let oversized = control_with_reserve_reply(|grant| {
        let mut bytes = serde_json::to_vec(&grant).unwrap();
        bytes.resize(budget::MAX_CONTROL_BYTES + 1, b' ');
        bytes
    })
    .await;
    assert_unknown_reserve_ack(&oversized, &provider, "oversized valid acknowledgement").await;
}

#[tokio::test]
async fn recognized_reserve_acknowledgements_dispatch_and_settle() {
    for ordinal in [1, budget::profile().max_limits.attempts] {
        let control = control_with_reserve_reply(move |mut grant| {
            grant["ordinal"] = json!(ordinal);
            let mut bytes = serde_json::to_vec(&grant).unwrap();
            bytes.resize(budget::MAX_CONTROL_BYTES, b' ');
            bytes
        })
        .await;
        let provider = reserve_test_provider().await;
        client(&control, &provider).chat(request()).await.unwrap();
        assert_eq!((control.count(), provider.count()), (2, 1));
        embedding_client(&control, &provider)
            .embed(embedding_request())
            .await
            .unwrap();
        assert_eq!((control.count(), provider.count()), (4, 2));
    }
}

#[tokio::test]
async fn denied_lost_or_malformed_reservation_never_dispatches_or_retries() {
    let provider = reserve_test_provider().await;
    for (case, status) in [
        ("denied", Some(429)),
        ("lost", None),
        ("malformed", Some(200)),
    ] {
        let control = LocalHttp::start(move |path, request| {
            let status = status?;
            let body = if status == 200 {
                b"{".to_vec()
            } else {
                control_reply(path, request)?.2
            };
            Some((status, "application/json", body))
        })
        .await;
        assert_unknown_reserve_ack(&control, &provider, case).await;
        let client = client(&control, &provider);
        assert!(client
            .chat_stream(request())
            .await
            .err()
            .unwrap()
            .is::<BudgetControlError>());
        assert_eq!(control.count(), 3);
        assert_eq!(provider.count(), 0);
        assert!(client
            .embed(EmbeddingRequest {
                model: "embedding".into(),
                input: "synthetic".into()
            })
            .await
            .unwrap_err()
            .is::<BudgetControlError>());
        assert_eq!(control.count(), 3, "unpriced embedding does not reserve");
        assert_eq!(provider.count(), 0);
    }
}

#[tokio::test]
async fn budgeted_embedding_requires_reserve_usage_and_settlement_before_return() {
    for stage in [
        "success",
        "reserve",
        "usage",
        "model",
        "settle",
        "dimensions",
    ] {
        let control = LocalHttp::start(move |path, body| {
            if stage == "reserve" || (stage == "settle" && path.ends_with("/settle")) {
                None
            } else {
                control_reply(path, body)
            }
        })
        .await;
        let provider = LocalHttp::start(move |_, _| {
            let mut response = embedding(
                stage != "usage",
                if stage == "dimensions" { 1 } else { 1536 },
            );
            if stage == "model" {
                response["model"] = json!("other");
            }
            json_reply(response)
        })
        .await;
        let result = embedding_client(&control, &provider)
            .embed(embedding_request())
            .await;
        if stage == "success" {
            assert_eq!(result.unwrap().embedding.len(), 1536);
        } else if stage == "reserve" {
            assert!(result.unwrap_err().is::<BudgetControlError>());
        } else {
            assert!(result.unwrap_err().is::<BudgetEvidenceError>());
        }
        assert_eq!(provider.count(), usize::from(stage != "reserve"));
        assert_eq!(
            control.count(),
            if matches!(stage, "reserve" | "usage" | "model") {
                1
            } else {
                2
            }
        );
    }

    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| json_reply(embedding(true, 1536))).await;
    let mut oversized = embedding_request();
    oversized.input = "x".repeat(8192);
    assert!(embedding_client(&control, &provider)
        .embed(oversized)
        .await
        .unwrap_err()
        .is::<BudgetControlError>());
    assert_eq!((control.count(), provider.count()), (0, 0));

    let budget = BudgetClient::new(
        Binding::new_for_profile(Uuid::new_v4(), "four-layer-journey-diagnostic-v2"),
        &control.origin,
        TOKEN.into(),
    )
    .unwrap();
    assert!(budget
        .validate_embedding_result(&EmbeddingResponse {
            embedding: vec![f32::NAN; 1536],
            model: "text-embedding-3-small".into(),
            usage: None,
        })
        .is_err());
}

#[tokio::test]
async fn budgeted_embedding_emits_reconcilable_usage_metrics() {
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let handle = recorder.handle();
    let _guard = metrics::set_default_local_recorder(&recorder);
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| json_reply(embedding(true, 1536))).await;

    embedding_client(&control, &provider)
        .embed(embedding_request())
        .await
        .unwrap();

    let metrics = handle.render();
    for (name, label, value) in [
        (
            "novelworld_embedding_attempts_total",
            "status=\"success\"",
            1.0,
        ),
        (
            "novelworld_embedding_usage_reports_total",
            "status=\"present\"",
            1.0,
        ),
        ("novelworld_embedding_tokens_total", "type=\"input\"", 7.0),
        (
            "novelworld_embedding_billable_tokens_total",
            "class=\"uncached_input\"",
            7.0,
        ),
    ] {
        let observed: f64 = metrics
            .lines()
            .filter(|line| line.starts_with(&format!("{name}{{")) && line.contains(label))
            .map(|line| line.rsplit_once(' ').unwrap().1.parse::<f64>().unwrap())
            .sum();
        assert_eq!(observed, value);
    }
}

#[tokio::test]
async fn budgeted_embedding_retries_known_http_status_with_a_new_reservation() {
    let control = LocalHttp::start(control_reply).await;
    let calls = Arc::new(Mutex::new(0));
    let provider = LocalHttp::start(move |_, _| {
        let mut calls = calls.lock().unwrap();
        *calls += 1;
        if *calls == 1 {
            Some((500, "application/json", b"{}".to_vec()))
        } else {
            json_reply(embedding(true, 1536))
        }
    })
    .await;
    assert_eq!(
        embedding_client(&control, &provider)
            .embed(embedding_request())
            .await
            .unwrap()
            .embedding
            .len(),
        1536
    );
    assert_eq!(provider.count(), 2);
    assert_eq!(control.count(), 3);
}

#[tokio::test]
async fn budgeted_embedding_ambiguous_transport_outcome_is_terminal() {
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| Some((0, "application/json", vec![]))).await;
    assert!(embedding_client(&control, &provider)
        .embed(embedding_request())
        .await
        .unwrap_err()
        .is::<BudgetEvidenceError>());
    assert_eq!(provider.count(), 1);
    assert_eq!(control.count(), 1);
}

#[tokio::test]
async fn lost_settlement_ack_retains_provider_attempt_and_usage_metrics() {
    for empty_json in [false, true] {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let control = LocalHttp::start(|path, body| {
            if path.ends_with("/settle") {
                None
            } else {
                control_reply(path, body)
            }
        })
        .await;
        let provider = LocalHttp::start(move |_, _| {
            json_reply(completion(if empty_json { "" } else { "ok" }, true))
        })
        .await;
        let mut request = request();
        request.json_mode = empty_json;
        assert!(client(&control, &provider)
            .chat(request)
            .await
            .unwrap_err()
            .is::<BudgetEvidenceError>());
        let rendered = handle.render();
        let values = |name: &str, label: &str| -> Vec<f64> {
            rendered
                .lines()
                .filter(|line| line.starts_with(&format!("{name}{{")) && line.contains(label))
                .map(|line| line.rsplit_once(' ').unwrap().1.parse().unwrap())
                .collect()
        };
        assert_eq!(
            values("novelworld_llm_attempts_total", "mode=\"sync\""),
            vec![1.0]
        );
        assert_eq!(
            values("novelworld_llm_requests_total", "status=\"evidence_error\""),
            vec![1.0]
        );
        assert_eq!(
            values("novelworld_llm_tokens_total", "type=\"input\""),
            vec![10.0]
        );
        assert_eq!(
            values("novelworld_llm_tokens_total", "type=\"output\""),
            vec![2.0]
        );
        assert_eq!(provider.count(), 1);
        assert_eq!(control.count(), 2);
    }
}

#[tokio::test]
async fn malformed_success_usage_never_retries_settles_or_falls_back() {
    for usage in [
        json!({"prompt_tokens":10}),
        json!({"prompt_tokens":"10","completion_tokens":2}),
        json!({"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":8,"prompt_cache_miss_tokens":8}),
    ] {
        for json_mode in [false, true] {
            let control = LocalHttp::start(control_reply).await;
            let usage = usage.clone();
            let provider = LocalHttp::start(move |_, _| {
                let mut response = completion(if json_mode { "" } else { "ok" }, true);
                response["usage"] = usage.clone();
                json_reply(response)
            })
            .await;
            let mut req = request();
            req.json_mode = json_mode;
            let error = client(&control, &provider).chat(req).await.unwrap_err();
            assert!(error.is::<BudgetEvidenceError>());
            assert_eq!(provider.count(), 1);
            assert_eq!(control.count(), 1);
        }
    }
}

#[tokio::test]
async fn ordinary_malformed_usage_retains_existing_retry_behavior() {
    let control = LocalHttp::start(control_reply).await;
    let calls = Arc::new(Mutex::new(0));
    let provider = LocalHttp::start(move |_, _| {
        let mut calls = calls.lock().unwrap();
        *calls += 1;
        let mut response = completion("ok", true);
        if *calls == 1 {
            response["usage"] = json!({"prompt_tokens":10});
        }
        json_reply(response)
    })
    .await;
    let mut ordinary = client(&control, &provider);
    ordinary.budget = Ok(None);
    let result = ordinary
        .chat_with_deadline(
            request(),
            Some(tokio::time::Instant::now() + Duration::from_secs(5)),
        )
        .await;
    assert_eq!(result.unwrap().content, "ok");
    assert_eq!(provider.count(), 2);
    assert_eq!(control.count(), 0);
}

#[tokio::test]
async fn successful_sync_requires_matching_usage_and_settlement_ack() {
    for (with_usage, settle_ack) in [(true, true), (false, true), (true, false)] {
        let control = LocalHttp::start(move |path, body| {
            if !settle_ack && path.ends_with("/settle") {
                None
            } else {
                control_reply(path, body)
            }
        })
        .await;
        let provider = LocalHttp::start(move |_, _| json_reply(completion("ok", with_usage))).await;
        let result = client(&control, &provider).chat(request()).await;
        if with_usage && settle_ack {
            assert_eq!(result.unwrap().content, "ok");
        } else {
            assert!(result.unwrap_err().is::<BudgetEvidenceError>());
        }
        assert_eq!(provider.count(), 1);
        assert_eq!(control.count(), if with_usage { 2 } else { 1 });
    }
}

#[tokio::test]
async fn chat_grant_sequence_across_retries_and_json_fallback() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Reply {
        RateLimited,
        Unavailable,
        EmptyJson,
        Complete,
    }
    use Reply::*;

    let failures = [RateLimited, Unavailable, RateLimited, Unavailable];
    let mut histories = vec![
        (false, vec![RateLimited, Complete], 2),
        (true, vec![EmptyJson, Complete], 2),
        (
            true,
            vec![RateLimited, EmptyJson, RateLimited, Unavailable, Complete],
            5,
        ),
        (false, [failures.as_slice(), &[Complete]].concat(), 4),
    ];
    for split in 0..=failures.len() {
        let (before, after) = failures.split_at(split);
        histories.push((
            true,
            [before, &[EmptyJson], after, &[Complete]].concat(),
            if after.is_empty() { 4 } else { 5 },
        ));
    }

    for (starts_json, script, terminal) in histories {
        for allowance in [None, Some(1), Some(2), Some(3), Some(4), Some(5)] {
            let case = format!("json={starts_json}, replies={script:?}, allowance={allowance:?}");
            let events = Arc::new(Mutex::new(Vec::new()));
            let control_events = events.clone();
            let control = LocalHttp::start(move |path, body| {
                control_events
                    .lock()
                    .unwrap()
                    .push((path.to_owned(), body.clone()));
                control_reply(path, body)
            })
            .await;
            let provider_events = events.clone();
            let provider_script = script.clone();
            let calls = std::sync::atomic::AtomicUsize::new(0);
            let provider = LocalHttp::start(move |path, body| {
                provider_events
                    .lock()
                    .unwrap()
                    .push((path.to_owned(), body.clone()));
                let index = calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                match provider_script.get(index) {
                    Some(RateLimited) => Some((429, "application/json", b"{}".to_vec())),
                    Some(Unavailable) => Some((503, "application/json", b"{}".to_vec())),
                    Some(EmptyJson) => json_reply(completion("", true)),
                    Some(Complete) => {
                        let mut response = completion("ok", true);
                        response["usage"]["prompt_tokens"] = json!(11);
                        json_reply(response)
                    }
                    None => Some((400, "application/json", b"{}".to_vec())),
                }
            })
            .await;
            let mut request = request();
            request.json_mode = starts_json;
            request.max_attempts = allowance;
            let result = client(&control, &provider)
                .chat_with_deadline(
                    request,
                    Some(tokio::time::Instant::now() + Duration::from_secs(5)),
                )
                .await;

            let expected = allowance.map_or(terminal, |cap| terminal.min(cap as usize));
            let events = events.lock().unwrap();
            let mut observed = events.iter();
            let mut ids = std::collections::HashSet::new();
            let mut json_mode = starts_json;
            for reply in &script[..expected] {
                let (event, grant) = observed.next().expect(&case);
                let budget_id = grant["binding"]["budget_id"].as_str().expect(&case);
                let control_path = format!("/internal/llm-budget/{budget_id}");
                assert_eq!(*event, format!("{control_path}/reserve"), "{case}");
                assert_eq!(grant["operation"], "setup_connection", "{case}");
                let id = grant["attempt_id"].as_str().expect(&case);
                assert!(
                    Uuid::parse_str(id).is_ok() && ids.insert(id),
                    "{case}: reused or invalid grant {id}"
                );
                let (event, body) = observed.next().expect(&case);
                assert_eq!(event, "/v1/chat/completions", "{case}");
                assert_eq!(
                    body.get("response_format"),
                    json_mode.then(|| json!({"type": "json_object"})).as_ref(),
                    "{case}",
                );
                if matches!(reply, EmptyJson | Complete) {
                    let (event, settlement) = observed.next().expect(&case);
                    assert_eq!(*event, format!("{control_path}/settle"), "{case}");
                    assert_eq!(settlement["attempt_id"], id, "{case}");
                    assert_eq!(settlement["binding"], grant["binding"], "{case}");
                    assert_eq!(
                        settlement["usage"],
                        json!({
                            "model": budget::profile().model,
                            "input_tokens": if *reply == EmptyJson { 10 } else { 11 },
                            "output_tokens": 2,
                            "cached_input_tokens": null,
                        }),
                        "{case}"
                    );
                    json_mode = false;
                }
            }
            assert!(
                observed.next().is_none(),
                "{case}: unexpected events in {events:?}"
            );

            if expected < terminal {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("allowance exhausted"),
                    "{case}"
                );
            } else if script[terminal - 1] == Complete {
                assert_eq!(result.expect(&case).content, "ok", "{case}");
            } else {
                let error = result.unwrap_err();
                assert_eq!(
                    error
                        .downcast_ref::<crate::LlmApiError>()
                        .map(|error| error.status),
                    Some(503),
                    "{case}: {error:?}",
                );
            }
        }
    }
}

#[tokio::test]
async fn chat_counts_an_unusable_third_reservation_only_when_admitted() {
    for (cap, malformed) in [(2, false), (3, false), (3, true)] {
        let case = format!("cap={cap}, malformed={malformed}");
        let events = Arc::new(Mutex::new(Vec::new()));
        let control_events = events.clone();
        let control = LocalHttp::start(move |path, body| {
            let suffix = path.rsplit('/').next().unwrap();
            let mut observed = control_events.lock().unwrap();
            observed.push((suffix.to_owned(), body.clone()));
            if suffix == "reserve"
                && observed
                    .iter()
                    .filter(|(event, _)| event == "reserve")
                    .count()
                    == 3
            {
                return malformed.then(|| (200, "application/json", b"{".to_vec()));
            }
            control_reply(path, body)
        })
        .await;
        let provider_events = events.clone();
        let provider = LocalHttp::start(move |path, body| {
            let mut observed = provider_events.lock().unwrap();
            observed.push((path.to_owned(), body.clone()));
            match observed.iter().filter(|(event, _)| event == path).count() {
                1 => Some((429, "application/json", b"{}".to_vec())),
                2 => json_reply(completion("", true)),
                _ => json_reply(completion("unexpected dispatch", true)),
            }
        })
        .await;
        let mut request = request();
        request.json_mode = true;
        request.max_attempts = Some(cap);
        let result = client(&control, &provider).chat(request).await;

        let observed = events.lock().unwrap();
        let mut expected = vec![
            "reserve",
            "/v1/chat/completions",
            "reserve",
            "/v1/chat/completions",
            "settle",
        ];
        if cap == 3 {
            expected.push("reserve");
        }
        let trace: Vec<_> = observed.iter().map(|(event, _)| event.as_str()).collect();
        assert_eq!(trace, expected, "{case}");
        for index in [1, 3] {
            assert_eq!(
                observed[index].1["response_format"],
                json!({"type": "json_object"}),
                "{case}"
            );
        }
        assert_eq!(
            observed[4].1["attempt_id"], observed[2].1["attempt_id"],
            "{case}"
        );

        let error = result.unwrap_err();
        if cap == 2 {
            assert!(error.to_string().contains("allowance exhausted"), "{case}");
        } else {
            assert!(error.is::<BudgetControlError>(), "{case}: {error:?}");
        }
    }
}

#[tokio::test]
async fn invalid_or_stream_attempt_allowances_never_reserve_or_dispatch() {
    let control = LocalHttp::start(control_reply).await;
    let provider = LocalHttp::start(|_, _| panic!("provider work is forbidden")).await;
    for allowance in [0, 6, u32::MAX] {
        let error = client(&control, &provider)
            .chat(request().max_attempts(allowance))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("between 1 and 5"));
    }
    let error = client(&control, &provider)
        .chat_stream(request().max_attempts(1))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("non-streaming chat"));
    assert_eq!(control.count(), 0);
    assert_eq!(provider.count(), 0);
}

#[tokio::test]
async fn invalid_stream_evidence_stops_once_without_settlement_or_finished() {
    let model = &budget::profile().model;
    let usage = json!({"prompt_tokens":10,"completion_tokens":2});
    for (frames, done) in [
        (
            vec![
                json!({"model":model,"choices":[],"usage":{"prompt_tokens":"10","completion_tokens":2}}),
            ],
            true,
        ),
        (
            vec![
                json!({"model":model,"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":8,"prompt_cache_miss_tokens":8}}),
            ],
            true,
        ),
        (
            vec![
                json!({"model":model,"choices":[]}),
                json!({"model":"different","choices":[]}),
            ],
            true,
        ),
        (
            vec![
                json!({"model":model,"choices":[],"usage":usage}),
                json!({"model":model,"choices":[],"usage":usage}),
            ],
            true,
        ),
        (vec![json!({"model":model,"choices":[]})], false),
    ] {
        let control = LocalHttp::start(control_reply).await;
        let provider = LocalHttp::start(move |_, _| {
            let mut raw = frames
                .iter()
                .map(|frame| format!("data: {frame}\n\n"))
                .collect::<String>();
            if done {
                raw.push_str("data: [DONE]\n\n");
            }
            Some((200, "text/event-stream", raw.into_bytes()))
        })
        .await;
        let events = client(&control, &provider)
            .chat_stream(request())
            .await
            .unwrap()
            .collect::<Vec<_>>()
            .await;
        assert_eq!(events.len(), 1);
        assert!(events[0].as_ref().unwrap_err().is::<BudgetEvidenceError>());
        assert_eq!(provider.count(), 1);
        assert_eq!(control.count(), 1);
    }
}

#[tokio::test]
async fn stream_requires_settlement_before_finished_and_never_refunds_a_drop() {
    for (usage, acknowledge, drop_stream) in [
        (true, true, false),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let control = LocalHttp::start(move |path, body| {
            if !acknowledge && path.ends_with("/settle") {
                None
            } else {
                control_reply(path, body)
            }
        })
        .await;
        let provider = LocalHttp::start(move |_, _| {
            let mut frames = format!("data: {}\n\n", json!({"model":budget::profile().model,"choices":[{"delta":{"content":"partial"},"finish_reason":null}]}));
            if usage { frames.push_str(&format!("data: {}\n\n", json!({"model":budget::profile().model,"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2}}))); }
            frames.push_str("data: [DONE]\n\n");
            Some((200, "text/event-stream", frames.into_bytes()))
        }).await;
        let client = client(&control, &provider);
        let mut stream = client.chat_stream(request()).await.unwrap();
        assert!(matches!(
            stream.next().await,
            Some(Ok(ChatStreamEvent::Delta(_)))
        ));
        if drop_stream {
            drop(stream);
            assert_eq!(control.count(), 1);
        } else {
            let terminal = stream.next().await.unwrap();
            if usage && acknowledge {
                assert_eq!(terminal.unwrap(), ChatStreamEvent::Finished);
                assert_eq!(
                    control.count(),
                    2,
                    "settlement acknowledged before Finished"
                );
            } else {
                assert!(terminal.unwrap_err().is::<BudgetEvidenceError>());
            }
            assert!(stream.next().await.is_none());
        }
        assert_eq!(provider.count(), 1);
    }
}

#[tokio::test]
async fn strict_without_internal_budget_stops_at_the_first_invalid_envelope_and_retains_raw_usage()
{
    use crate::providers::openai::InvalidCompletion;
    for malformed in [false, true] {
        let raw = if malformed {
            b"{".to_vec()
        } else {
            serde_json::to_vec(&completion("{}", true)).unwrap()
        };
        let expected_raw = raw.clone();
        let provider = LocalHttp::start(move |path, body| {
            assert_eq!(path, "/beta/chat/completions");
            assert_eq!(body["tools"][0]["function"]["strict"], true);
            assert!(body.get("response_format").is_none());
            Some((200, "application/json", raw.clone()))
        })
        .await;
        let mut client = LlmClient::new().with_openai_compatible(
            "deepseek",
            "synthetic-key",
            "https://api.deepseek.com",
        );
        client.budget = Ok(None);
        client.test_dispatch_to(provider.origin.clone());
        let evidence = Arc::new(Mutex::new(Vec::new()));
        let captured = evidence.clone();
        let request = ChatRequest::new(
            LlmOperation::CharacterExtraction,
            budget::profile().model.clone(),
        )
        .max_tokens(8)
        .thinking(false)
        .max_attempts(5)
        .json_schema("character_v1", json!({"type":"object"}))
        .observe_responses(move |response| {
            assert_eq!(response.status, 200);
            assert!(response.complete);
            captured.lock().unwrap().push(response.body.to_vec());
            Ok(())
        });
        let error = client.chat(request).await.unwrap_err();
        assert!(error.is::<InvalidCompletion>(), "{error:?}");
        assert_eq!(provider.count(), 1);
        assert_eq!(*evidence.lock().unwrap(), vec![expected_raw.clone()]);
        if !malformed {
            let (_, usage) = crate::chat_completion_response_metadata(&expected_raw).unwrap();
            assert_eq!(usage.unwrap().input_tokens, 10);
        }
    }
}

#[tokio::test]
async fn strict_observer_failure_keeps_its_terminal_error_identity() {
    let provider = LocalHttp::start(|_, _| json_reply(completion("{}", true))).await;
    let mut client = LlmClient::new().with_openai_compatible(
        "deepseek",
        "synthetic-key",
        "https://api.deepseek.com",
    );
    client.budget = Ok(None);
    client.test_dispatch_to(provider.origin.clone());
    let request = ChatRequest::new(
        LlmOperation::CharacterExtraction,
        budget::profile().model.clone(),
    )
    .max_tokens(8)
    .thinking(false)
    .json_schema("character_v1", json!({"type":"object"}))
    .observe_responses(|_| Err(anyhow::anyhow!("private observer sentinel")));
    let error = client.chat(request).await.unwrap_err();
    assert!(error.is::<crate::ResponseEvidenceError>(), "{error:?}");
    assert!(!format!("{error:?}").contains("private observer sentinel"));
    assert_eq!(provider.count(), 1);
}
