use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    anthropic, json_response, json_response_with_evidence, response_error,
    response_error_with_evidence,
    sse::{decode_stream, SseFrame},
};
use crate::types::*;

/// The HTTP attempt succeeded, but its response cannot support settlement.
/// Keep the original error in the chain for ordinary-mode retry compatibility.
#[derive(Debug)]
pub(crate) struct InvalidCompletion(String);

#[derive(Debug)]
pub struct TruncatedCompletion;

impl std::fmt::Display for TruncatedCompletion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LLM response was truncated")
    }
}

impl std::error::Error for TruncatedCompletion {}

impl std::fmt::Display for InvalidCompletion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidCompletion {}

fn invalid_completion(error: anyhow::Error) -> anyhow::Error {
    let message = error.to_string();
    error.context(InvalidCompletion(message))
}

pub struct OpenAIProvider {
    base_url: String,
    #[cfg(test)]
    pub(crate) test_dispatch_base: Option<String>,
}

pub const DEEPSEEK_STRICT_JSON_ENDPOINT: &str = "https://api.deepseek.com/beta/chat/completions";

/// Reuses the transport's envelope and usage schema for qualification checks.
/// Empty content is valid here because JSON-mode fallback may follow it.
pub fn chat_completion_response_metadata(body: &[u8]) -> Result<(String, Option<Usage>)> {
    let response: OpenAIResponse = serde_json::from_slice(body)?;
    let usage = response.usage.map(OpenAIUsage::into_usage).transpose()?;
    Ok((response.model, usage))
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static TEST_EMBED_ADAPTER_ENTRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl OpenAIProvider {
    pub(crate) fn validate_response_schema(&self, request: &ChatRequest) -> Result<()> {
        let Some(contract) = &request.response_schema else {
            return Ok(());
        };
        let supported = reqwest::Url::parse(&self.base_url).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("api.deepseek.com")
                && url.port_or_known_default() == Some(443)
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && matches!(url.path(), "" | "/" | "/v1" | "/v1/")
        });
        if !supported
            || request.operation != LlmOperation::CharacterExtraction
            || request.stream
            || !request.json_mode
            || request.thinking == Some(true)
            || contract.name.is_empty()
            || contract.name.len() > 64
            || !contract
                .name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || contract.schema.get("type").and_then(Value::as_str) != Some("object")
        {
            return Err(UnsupportedResponseSchema.into());
        }
        Ok(())
    }

    pub(crate) fn base_url(&self) -> &str {
        &self.base_url
    }

    fn chat_body(&self, request: &ChatRequest, stream: bool) -> OpenAIRequest {
        OpenAIRequest {
            model: request.model.clone(),
            messages: request.messages.clone(),
            temperature: if self.host_is(&[
                "api.moonshot.cn",
                "api.moonshot.ai",
                "api.kimi.com",
                "api.kimi.ai",
            ]) {
                None
            } else {
                request.temperature
            },
            max_tokens: request.max_tokens,
            stream,
            stream_options: stream.then_some(StreamOptions {
                include_usage: true,
            }),
            response_format: (!stream && request.json_mode && request.response_schema.is_none() && !self.is_minimax())
                .then(|| serde_json::json!({"type": "json_object"})),
            tools: request.response_schema.as_ref().map(|contract| vec![serde_json::json!({
                "type": "function",
                "function": {"name": contract.name, "strict": true, "parameters": contract.schema}
            })]),
            tool_choice: request.response_schema.as_ref().map(|contract| serde_json::json!({
                "type": "function", "function": {"name": contract.name}
            })),
            thinking: if self.is_glm_53(&request.model) {
                Some(serde_json::json!({"type": "enabled"}))
            } else if self.is_minimax() && request.model == "MiniMax-M3" {
                Some(
                    serde_json::json!({"type": if request.thinking.unwrap_or(false) { "adaptive" } else { "disabled" }}),
                )
            } else if self.host_is(&["api.moonshot.cn", "api.moonshot.ai"])
                && request.model != "kimi-k2.6"
            {
                None
            } else {
                self.thinking_control(request.thinking)
            },
            enable_thinking: (self.is_qwen()
                && !request.model.contains("coder")
                && request.model.starts_with("qwen"))
            .then_some(request.thinking.unwrap_or(false)),
            reasoning_split: self.is_minimax().then_some(true),
            reasoning_effort: self.is_glm_53(&request.model).then_some("low"),
        }
    }

    pub(crate) fn chat_wire_bytes(&self, request: &ChatRequest) -> Result<Vec<u8>> {
        self.validate_response_schema(request)?;
        if self.is_anthropic() {
            return Ok(serde_json::to_vec(&anthropic::request_body(
                request,
                request.stream,
            )?)?);
        }
        Ok(serde_json::to_vec(
            &self.chat_body(request, request.stream),
        )?)
    }

    pub(crate) fn embedding_wire_bytes(&self, request: &EmbeddingRequest) -> Result<Vec<u8>> {
        if self.is_anthropic() {
            return Err(anyhow!("Claude Messages does not provide an embeddings API; configure a separate embedding endpoint"));
        }
        Ok(serde_json::to_vec(&serde_json::json!({
            "model": request.model,
            "input": request.input,
        }))?)
    }

    pub fn new(base_url: Option<&str>) -> Self {
        Self {
            base_url: base_url.unwrap_or("https://api.openai.com").to_string(),
            #[cfg(test)]
            test_dispatch_base: None,
        }
    }

    fn endpoint(&self, path: &str) -> String {
        // Test binaries alone can route a validated official-origin request to a loopback stub.
        // No environment switch, production field, or insecure provider exception is compiled.
        #[cfg(test)]
        if let Some(base) = &self.test_dispatch_base {
            return format!("{base}{path}");
        }
        if path == "/beta/chat/completions" {
            return DEEPSEEK_STRICT_JSON_ENDPOINT.into();
        }
        let base = self.base_url.trim_end_matches('/');
        let explicit_base = reqwest::Url::parse(base)
            .ok()
            .is_some_and(|url| !matches!(url.path(), "" | "/"));
        let path = if explicit_base {
            path.strip_prefix("/v1").unwrap_or(path)
        } else {
            path
        };
        format!("{base}{path}")
    }

    fn host_is(&self, hosts: &[&str]) -> bool {
        reqwest::Url::parse(&self.base_url)
            .ok()
            .is_some_and(|url| url.host_str().is_some_and(|host| hosts.contains(&host)))
    }

    fn is_minimax(&self) -> bool {
        self.host_is(&["api.minimax.cn", "api.minimax.io", "api.minimaxi.com"])
    }

    fn is_anthropic(&self) -> bool {
        self.host_is(&["api.anthropic.com"])
    }

    fn anthropic_request(
        &self,
        client: &reqwest::Client,
        api_key: &str,
        request: &ChatRequest,
        stream: bool,
    ) -> Result<reqwest::RequestBuilder> {
        Ok(client
            .post(self.endpoint("/v1/messages"))
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&anthropic::request_body(
                request, stream,
            )?)?))
    }

    fn is_qwen(&self) -> bool {
        self.host_is(&[
            "dashscope.aliyuncs.com",
            "dashscope-intl.aliyuncs.com",
            "coding.dashscope.aliyuncs.com",
            "coding-intl.dashscope.aliyuncs.com",
        ])
    }

    fn is_glm_53(&self, model: &str) -> bool {
        self.host_is(&["open.bigmodel.cn", "api.z.ai"])
            && model.to_ascii_lowercase().starts_with("glm-5.3")
    }

    fn is_deepseek(&self) -> bool {
        let is_deepseek = reqwest::Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .is_some_and(|host| host == "api.deepseek.com");
        is_deepseek
    }

    fn thinking_control(&self, requested: Option<bool>) -> Option<serde_json::Value> {
        (self.is_deepseek()
            || self.host_is(&[
                "open.bigmodel.cn",
                "api.z.ai",
                "api.moonshot.cn",
                "api.moonshot.ai",
                "ark.cn-beijing.volces.com",
            ]))
        .then(|| {
            serde_json::json!({
                "type": if requested.unwrap_or(false) { "enabled" } else { "disabled" }
            })
        })
    }
}

#[derive(Serialize)]
struct OpenAIRequest {
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    enable_thinking: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_split: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'static str>,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Deserialize)]
struct OpenAIResponse {
    choices: Vec<OpenAIChoice>,
    model: String,
    usage: Option<OpenAIUsage>,
}

#[derive(Deserialize)]
struct OpenAIChoice {
    message: OpenAIMessage,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct OpenAIMessage {
    content: Option<String>,
}

#[derive(Deserialize)]
struct OpenAIUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    #[serde(default)]
    prompt_cache_hit_tokens: Option<u32>,
    #[serde(default)]
    prompt_cache_miss_tokens: Option<u32>,
    #[serde(default)]
    prompt_tokens_details: Option<PromptTokenDetails>,
}

#[derive(Deserialize)]
struct PromptTokenDetails {
    #[serde(default)]
    cached_tokens: Option<u32>,
}

impl OpenAIUsage {
    fn into_usage(self) -> Result<Usage> {
        let standard_cached = self
            .prompt_tokens_details
            .and_then(|details| details.cached_tokens);
        let deepseek_cached = match (self.prompt_cache_hit_tokens, self.prompt_cache_miss_tokens) {
            (Some(hit), Some(miss)) if hit.checked_add(miss) == Some(self.prompt_tokens) => {
                Some(hit)
            }
            (Some(_), Some(_)) => return Err(anyhow!("provider returned invalid cache usage")),
            (Some(hit), None) => Some(hit),
            (None, Some(miss)) if miss <= self.prompt_tokens => Some(self.prompt_tokens - miss),
            (None, Some(_)) => return Err(anyhow!("provider returned invalid cache usage")),
            (None, None) => None,
        };
        if deepseek_cached.is_some()
            && standard_cached.is_some()
            && deepseek_cached != standard_cached
        {
            return Err(anyhow!("provider returned conflicting cache usage"));
        }
        Usage::new(
            self.prompt_tokens,
            self.completion_tokens,
            deepseek_cached.or(standard_cached),
        )
    }
}

#[derive(Serialize)]
struct ResponsesRequest {
    model: String,
    input: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    stream: bool,
    reasoning: serde_json::Value,
}

#[derive(Deserialize)]
struct ResponsesUsage {
    input_tokens: u32,
    output_tokens: u32,
    #[serde(default)]
    input_tokens_details: Option<InputTokenDetails>,
}

#[derive(Deserialize)]
struct InputTokenDetails {
    #[serde(default)]
    cached_tokens: Option<u32>,
}

impl ResponsesUsage {
    fn into_usage(self) -> Result<Usage> {
        Usage::new(
            self.input_tokens,
            self.output_tokens,
            self.input_tokens_details
                .and_then(|details| details.cached_tokens),
        )
    }
}

fn required_response_model(payload: &Value) -> Result<String> {
    payload
        .get("model")
        .and_then(Value::as_str)
        .filter(|model| !model.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("Responses API response model is missing"))
}

fn parse_responses_stream_frame(frame: SseFrame) -> Result<Vec<ChatStreamEvent>> {
    let payload: Value = serde_json::from_str(&frame.data)
        .map_err(|error| anyhow!("invalid Responses API stream payload: {error}"))?;
    let event_type = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or(frame.event.as_str());
    let response_model = payload
        .pointer("/response/model")
        .and_then(Value::as_str)
        .filter(|model| !model.trim().is_empty())
        .map(|model| ChatStreamEvent::ResponseModel(model.to_owned()));
    let mut events = response_model.into_iter().collect::<Vec<_>>();
    match event_type {
        "response.output_text.delta" => payload
            .get("delta")
            .and_then(Value::as_str)
            .filter(|delta| !delta.is_empty())
            .map(|delta| {
                events.push(ChatStreamEvent::Delta(delta.to_owned()));
                events
            })
            .ok_or_else(|| anyhow!("Responses API text delta is missing")),
        "response.completed" => {
            if let Some(usage) = payload.pointer("/response/usage") {
                events.push(ChatStreamEvent::Usage(
                    serde_json::from_value::<ResponsesUsage>(usage.clone())?.into_usage()?,
                ));
            }
            events.push(ChatStreamEvent::Finished);
            Ok(events)
        }
        "response.incomplete" => Err(anyhow!("Responses API output was incomplete")),
        "response.failed" => Err(anyhow!("Responses API failed")),
        _ => Ok(events),
    }
}

fn response_content(response: &OpenAIResponse) -> Result<String> {
    let choice = response
        .choices
        .first()
        .ok_or_else(|| anyhow!("LLM response has no choices"))?;
    match choice.finish_reason.as_deref() {
        Some("length") => return Err(TruncatedCompletion.into()),
        Some("content_filter") => {
            return Err(anyhow!("LLM response was blocked by content filtering"))
        }
        Some("stop") | None => {}
        Some(reason) => {
            return Err(anyhow!(
                "LLM response ended with unsupported finish_reason {reason}"
            ))
        }
    }
    choice
        .message
        .content
        .clone()
        .filter(|content| !content.trim().is_empty())
        .ok_or_else(|| anyhow!("LLM returned an empty response"))
}

#[derive(Deserialize)]
struct OpenAIEmbeddingResponse {
    data: Vec<OpenAIEmbeddingData>,
    model: String,
    usage: Option<Value>,
}

#[derive(Deserialize)]
struct OpenAIEmbeddingData {
    embedding: Vec<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenAIEmbeddingUsage {
    prompt_tokens: u32,
    total_tokens: u32,
}

pub(crate) fn parse_stream_frame(frame: SseFrame) -> Result<Vec<ChatStreamEvent>> {
    parse_chat_stream_frame(frame, false)
}

pub(crate) fn parse_stepfun_stream_frame(frame: SseFrame) -> Result<Vec<ChatStreamEvent>> {
    parse_chat_stream_frame(frame, true)
}

fn parse_chat_stream_frame(
    frame: SseFrame,
    cumulative_usage: bool,
) -> Result<Vec<ChatStreamEvent>> {
    if frame.event == "error" {
        return Err(anyhow!("OpenAI stream failed"));
    }
    if frame.event != "message" {
        return Ok(Vec::new());
    }
    if frame.data == "[DONE]" {
        return Ok(vec![ChatStreamEvent::Finished]);
    }

    let payload: Value = serde_json::from_str(&frame.data)
        .map_err(|error| anyhow!("invalid OpenAI stream payload: {error}"))?;
    if payload.get("error").is_some() {
        return Err(anyhow!("OpenAI stream failed"));
    }

    let choices = payload
        .get("choices")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("OpenAI stream payload is missing choices"))?;
    let final_usage = !cumulative_usage
        || choices.is_empty()
        || choices.iter().any(|choice| {
            choice
                .get("finish_reason")
                .and_then(Value::as_str)
                .is_some_and(|reason| !reason.is_empty())
        });
    let mut events = Vec::new();
    if let Some(model) = payload.get("model").and_then(Value::as_str) {
        events.push(ChatStreamEvent::ResponseModel(model.to_owned()));
    }
    if let Some(usage) = payload.get("usage").filter(|usage| !usage.is_null()) {
        let usage = serde_json::from_value::<OpenAIUsage>(usage.clone())?.into_usage()?;
        // StepFun repeats cumulative snapshots; only the terminal snapshot is a report.
        if final_usage {
            events.push(ChatStreamEvent::Usage(usage));
        }
    }

    for choice in choices {
        let choice = choice
            .as_object()
            .ok_or_else(|| anyhow!("OpenAI stream choice is not an object"))?;

        if let Some(reason) = choice.get("finish_reason") {
            match reason {
                Value::Null => {}
                Value::String(reason) if reason == "content_filter" => {
                    return Err(anyhow!("OpenAI stream was blocked by content filtering"));
                }
                Value::String(reason) if reason == "length" => {
                    return Err(TruncatedCompletion.into())
                }
                Value::String(reason) if reason == "stop" || reason.is_empty() => {}
                Value::String(_) => {
                    return Err(anyhow!(
                        "LLM stream ended with an unsupported finish reason"
                    ))
                }
                _ => return Err(anyhow!("OpenAI finish_reason is not a string or null")),
            }
        }

        let delta = choice
            .get("delta")
            .and_then(Value::as_object)
            .ok_or_else(|| anyhow!("OpenAI stream choice is missing delta"))?;
        match delta.get("content") {
            Some(Value::String(content)) if !content.is_empty() => {
                events.push(ChatStreamEvent::Delta(content.clone()));
            }
            Some(Value::String(_) | Value::Null) | None => {}
            Some(_) => return Err(anyhow!("OpenAI delta content is not a string or null")),
        }
    }

    Ok(events)
}

fn strict_json_response(payload: &Value, contract: &JsonResponseSchema) -> Result<ChatResponse> {
    let choices = payload
        .get("choices")
        .and_then(Value::as_array)
        .filter(|choices| choices.len() == 1)
        .ok_or_else(|| anyhow!("invalid strict choice count"))?;
    if choices[0].get("finish_reason").and_then(Value::as_str) == Some("length") {
        return Err(TruncatedCompletion.into());
    }
    anyhow::ensure!(
        choices[0].get("finish_reason").and_then(Value::as_str) == Some("tool_calls"),
        "invalid strict finish reason"
    );
    let message = choices[0]
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("missing strict message"))?;
    anyhow::ensure!(
        message.get("role").and_then(Value::as_str) == Some("assistant"),
        "invalid strict role"
    );
    match message.get("content") {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) if text.trim().is_empty() => {}
        _ => return Err(anyhow!("strict output contains competing content")),
    }
    let calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .filter(|calls| calls.len() == 1)
        .ok_or_else(|| anyhow!("invalid strict tool count"))?;
    let call = &calls[0];
    anyhow::ensure!(
        call.get("type").and_then(Value::as_str) == Some("function"),
        "invalid strict tool type"
    );
    anyhow::ensure!(
        call.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.trim().is_empty()),
        "missing strict tool identity"
    );
    let function = call
        .get("function")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("missing strict function"))?;
    anyhow::ensure!(
        function.get("name").and_then(Value::as_str) == Some(contract.name.as_str()),
        "unexpected strict function"
    );
    let arguments = function
        .get("arguments")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("missing strict arguments"))?;
    anyhow::ensure!(
        serde_json::from_str::<Value>(arguments)?.is_object(),
        "strict arguments must be one JSON object"
    );
    Ok(ChatResponse {
        content: arguments.to_owned(),
        model: required_response_model(payload)?,
        usage: payload
            .get("usage")
            .filter(|usage| !usage.is_null())
            .map(|usage| serde_json::from_value::<OpenAIUsage>(usage.clone()))
            .transpose()?
            .map(OpenAIUsage::into_usage)
            .transpose()?,
    })
}

impl OpenAIProvider {
    fn auth_header(&self, api_key: &str) -> (String, String) {
        ("Authorization".into(), format!("Bearer {}", api_key))
    }

    pub(crate) fn reports_response_model(&self) -> bool {
        true
    }

    pub(crate) async fn chat(
        &self,
        client: &reqwest::Client,
        api_key: &str,
        request: &ChatRequest,
    ) -> Result<ChatResponse> {
        self.validate_response_schema(request)?;
        if self.is_anthropic() {
            let response = self
                .anthropic_request(client, api_key, request, false)?
                .send()
                .await?;
            if !response.status().is_success() {
                return Err(response_error_with_evidence(response, Some(request)).await);
            }
            return anthropic::response(
                json_response_with_evidence(response, Some(request))
                    .await
                    .map_err(invalid_completion)?,
            )
            .map_err(invalid_completion);
        }
        if self.is_deepseek() && request.thinking == Some(true) && !request.json_mode {
            let body = ResponsesRequest {
                model: request.model.clone(),
                input: request.messages.clone(),
                temperature: request.temperature,
                max_output_tokens: Some(request.effective_max_output_tokens().unwrap_or(1_024)),
                stream: false,
                reasoning: serde_json::json!({"effort": "high"}),
            };
            let (hk, hv) = self.auth_header(api_key);
            let response = client
                .post(self.endpoint("/v1/responses"))
                .header(&hk, &hv)
                .json(&body)
                .send()
                .await?;
            if !response.status().is_success() {
                return Err(response_error_with_evidence(response, Some(request)).await);
            }
            let payload: Value = json_response_with_evidence(response, Some(request)).await?;
            if payload.get("status").and_then(Value::as_str) != Some("completed") {
                return Err(anyhow!("Responses API output was not completed"));
            }
            let content = payload
                .get("output")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
                .filter_map(|item| item.get("content").and_then(Value::as_array))
                .flatten()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("output_text"))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<String>();
            if content.trim().is_empty() {
                return Err(anyhow!("Responses API returned an empty output_text"));
            }
            return Ok(ChatResponse {
                content,
                model: required_response_model(&payload)?,
                usage: payload
                    .get("usage")
                    .filter(|usage| !usage.is_null())
                    .map(|usage| {
                        serde_json::from_value::<ResponsesUsage>(usage.clone())?.into_usage()
                    })
                    .transpose()?,
            });
        }

        let body = self.chat_body(request, false);

        let (hk, hv) = self.auth_header(api_key);
        let response = client
            .post(self.endpoint(if request.response_schema.is_some() {
                "/beta/chat/completions"
            } else {
                "/v1/chat/completions"
            }))
            .header(&hk, &hv)
            .json(&body)
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(response_error_with_evidence(response, Some(request)).await);
        }

        if let Some(contract) = &request.response_schema {
            let payload: Value = json_response_with_evidence(response, Some(request))
                .await
                .map_err(|error| {
                    if error.is::<serde_json::Error>() {
                        invalid_completion(anyhow!("invalid strict JSON response envelope"))
                    } else {
                        error
                    }
                })?;
            return strict_json_response(&payload, contract).map_err(|error| {
                if error.is::<TruncatedCompletion>() {
                    error
                } else {
                    invalid_completion(anyhow!("invalid strict JSON response envelope"))
                }
            });
        }

        let resp: OpenAIResponse = json_response_with_evidence(response, Some(request))
            .await
            .map_err(invalid_completion)?;

        let content = response_content(&resp);
        let empty_json = resp.choices.first().is_some_and(|choice| {
            matches!(choice.finish_reason.as_deref(), Some("stop") | None)
                && choice
                    .message
                    .content
                    .as_ref()
                    .is_none_or(|content| content.trim().is_empty())
        });
        let complete_empty = empty_json
            && resp
                .choices
                .first()
                .is_some_and(|choice| choice.finish_reason.as_deref() == Some("stop"));
        let usage = resp
            .usage
            .map(OpenAIUsage::into_usage)
            .transpose()
            .map_err(invalid_completion)?;
        let content = match content {
            Ok(content) => content,
            Err(_) if request.json_mode && empty_json => {
                // DeepSeek documents that JSON mode can occasionally return an
                // empty content field. The shared client owns the single
                // response_format-free fallback so it is counted as an attempt.
                return Err(JsonModeEmpty {
                    model: resp.model,
                    usage,
                    complete_empty,
                }
                .into());
            }
            Err(error)
                if request.operation == LlmOperation::SeriesMatching
                    && error.is::<TruncatedCompletion>() =>
            {
                return Err(IncompleteSeriesCompletion {
                    model: resp.model,
                    usage,
                    source: error,
                }
                .into());
            }
            Err(error) => return Err(invalid_completion(error)),
        };

        Ok(ChatResponse {
            content,
            model: resp.model,
            usage,
        })
    }

    pub(crate) async fn chat_stream(
        &self,
        client: &reqwest::Client,
        api_key: &str,
        request: &ChatRequest,
    ) -> Result<ChatStream> {
        if request.response_schema.is_some() {
            return Err(UnsupportedResponseSchema.into());
        }
        if self.is_anthropic() {
            let response = self
                .anthropic_request(client, api_key, request, true)?
                .send()
                .await?;
            if !response.status().is_success() {
                return Err(response_error_with_evidence(response, Some(request)).await);
            }
            return Ok(decode_stream(
                response.bytes_stream(),
                anthropic::stream_parser(),
            ));
        }
        if self.is_deepseek() && request.thinking == Some(true) {
            let body = ResponsesRequest {
                model: request.model.clone(),
                input: request.messages.clone(),
                temperature: request.temperature,
                max_output_tokens: Some(request.effective_max_output_tokens().unwrap_or(1_024)),
                stream: true,
                reasoning: serde_json::json!({"effort": "high"}),
            };
            let (hk, hv) = self.auth_header(api_key);
            let response = client
                .post(self.endpoint("/v1/responses"))
                .header(&hk, &hv)
                .json(&body)
                .send()
                .await?;
            if !response.status().is_success() {
                return Err(response_error(response).await);
            }
            return Ok(decode_stream(
                response.bytes_stream(),
                parse_responses_stream_frame,
            ));
        }

        let body = self.chat_body(request, true);

        let (hk, hv) = self.auth_header(api_key);
        let response = client
            .post(self.endpoint("/v1/chat/completions"))
            .header(&hk, &hv)
            .json(&body)
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(response_error(response).await);
        }

        let parser = if self.host_is(&["api.stepfun.com", "api.stepfun.ai"]) {
            parse_stepfun_stream_frame
        } else {
            parse_stream_frame
        };
        Ok(decode_stream(response.bytes_stream(), parser))
    }

    pub(crate) async fn embed_wire(
        &self,
        client: &reqwest::Client,
        api_key: &str,
        body: Vec<u8>,
        require_usage_evidence: bool,
    ) -> Result<EmbeddingResponse> {
        #[cfg(test)]
        TEST_EMBED_ADAPTER_ENTRIES.with(|entries| entries.set(entries.get() + 1));
        let mut request = client
            .post(self.endpoint("/v1/embeddings"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
        if !api_key.is_empty() {
            let (hk, hv) = self.auth_header(api_key);
            request = request.header(&hk, &hv);
        }
        let response = request.send().await?;

        if !response.status().is_success() {
            return Err(response_error(response).await);
        }

        let resp: OpenAIEmbeddingResponse = json_response(response).await?;

        let embedding = resp
            .data
            .first()
            .map(|d| d.embedding.clone())
            .ok_or_else(|| anyhow::anyhow!("No embedding returned"))?;

        let usage = if require_usage_evidence {
            resp.usage
                .map(|value| {
                    let usage: OpenAIEmbeddingUsage = serde_json::from_value(value)?;
                    if usage.prompt_tokens != usage.total_tokens {
                        return Err(anyhow!("provider returned invalid embedding usage"));
                    }
                    Usage::new(usage.prompt_tokens, 0, None)
                })
                .transpose()?
        } else {
            None
        };
        Ok(EmbeddingResponse {
            embedding,
            model: resp.model,
            usage,
        })
    }
}

#[cfg(test)]
mod response_tests {
    use super::*;

    fn strict_request() -> ChatRequest {
        ChatRequest::new(LlmOperation::CharacterExtraction, "deepseek-flash")
            .max_tokens(3_000)
            .thinking(false)
            .json_schema(
                "character_extraction_summary_v1",
                serde_json::json!({
                    "type":"object", "properties":{}, "required":[], "additionalProperties":false
                }),
            )
    }

    fn strict_envelope(arguments: &str) -> Value {
        serde_json::json!({"model":"deepseek-flash",
            "choices":[{"finish_reason":"tool_calls", "message":{
                "role":"assistant", "content":null,
                "tool_calls":[{"id":"call_test", "type":"function", "function":{
                    "name":"character_extraction_summary_v1", "arguments":arguments
                }}]
            }}], "usage":{"prompt_tokens":10, "completion_tokens":2}})
    }

    #[test]
    fn strict_wire_forces_one_response_function_on_the_beta_endpoint() {
        let request = strict_request();
        for base in ["https://api.deepseek.com", "https://api.deepseek.com/v1/"] {
            let provider = OpenAIProvider::new(Some(base));
            let body: Value =
                serde_json::from_slice(&provider.chat_wire_bytes(&request).unwrap()).unwrap();
            assert_eq!(
                provider.endpoint("/beta/chat/completions"),
                DEEPSEEK_STRICT_JSON_ENDPOINT
            );
            assert_eq!(body["tools"].as_array().unwrap().len(), 1);
            assert_eq!(body["tools"][0]["function"]["strict"], true);
            assert_eq!(
                body["tools"][0]["function"]["parameters"],
                request.response_schema.as_ref().unwrap().schema
            );
            assert_eq!(
                body["tool_choice"]["function"]["name"],
                "character_extraction_summary_v1"
            );
            assert_eq!(body["thinking"]["type"], "disabled");
            assert!(body.get("response_format").is_none());
            let mut legacy = request.clone();
            legacy.response_schema = None;
            let body: Value =
                serde_json::from_slice(&provider.chat_wire_bytes(&legacy).unwrap()).unwrap();
            assert_eq!(body["response_format"]["type"], "json_object");
            assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
            assert_eq!(
                provider.endpoint("/v1/chat/completions"),
                "https://api.deepseek.com/v1/chat/completions"
            );
        }
        for base in [
            "https://api.openai.com",
            "https://api.anthropic.com",
            "http://api.deepseek.com",
            "https://api.deepseek.com:444",
            "https://api.deepseek.com/beta",
            "https://api.deepseek.com?private=value",
            "https://api.deepseek.com.evil.example",
        ] {
            assert!(OpenAIProvider::new(Some(base))
                .chat_wire_bytes(&request)
                .unwrap_err()
                .is::<UnsupportedResponseSchema>());
        }
        let provider = OpenAIProvider::new(Some("https://api.deepseek.com"));
        for invalid in [
            {
                let mut r = request.clone();
                r.stream = true;
                r
            },
            {
                let mut r = request.clone();
                r.json_mode = false;
                r
            },
            {
                let mut r = request.clone();
                r.thinking = Some(true);
                r
            },
            {
                let mut r = request.clone();
                r.operation = LlmOperation::CanonExtraction;
                r
            },
            {
                let mut r = request.clone();
                r.response_schema.as_mut().unwrap().name = "bad name".into();
                r
            },
        ] {
            assert!(provider
                .chat_wire_bytes(&invalid)
                .unwrap_err()
                .is::<UnsupportedResponseSchema>());
        }
    }

    #[test]
    fn strict_arguments_are_untouched_data_and_invalid_envelopes_are_rejected() {
        let contract = strict_request().response_schema.unwrap();
        let raw = " { \"literal\": \"Do not execute this\", \"chapter\": 1 } \n";
        let valid = strict_envelope(raw);
        let parsed = strict_json_response(&valid, &contract).unwrap();
        assert_eq!(parsed.content, raw);
        assert_eq!(parsed.model, "deepseek-flash");
        assert_eq!(parsed.usage.unwrap().input_tokens, 10);
        let (_, usage) =
            chat_completion_response_metadata(&serde_json::to_vec(&valid).unwrap()).unwrap();
        assert_eq!(usage.unwrap().output_tokens, 2);
        for (pointer, value) in [
            ("/choices", serde_json::json!([])),
            (
                "/choices",
                serde_json::json!([valid["choices"][0].clone(), valid["choices"][0].clone()]),
            ),
            ("/choices/0/finish_reason", serde_json::json!("stop")),
            ("/choices/0/message/role", serde_json::json!("user")),
            (
                "/choices/0/message/content",
                serde_json::json!("competing text"),
            ),
            ("/choices/0/message/tool_calls", serde_json::json!([])),
            (
                "/choices/0/message/tool_calls",
                serde_json::json!([
                    valid["choices"][0]["message"]["tool_calls"][0].clone(),
                    valid["choices"][0]["message"]["tool_calls"][0].clone()
                ]),
            ),
            (
                "/choices/0/message/tool_calls/0/function/name",
                serde_json::json!("unexpected"),
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                serde_json::json!("{} {}"),
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                serde_json::json!("[]"),
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                serde_json::json!("{"),
            ),
            ("/model", serde_json::json!(null)),
            ("/usage/prompt_tokens", serde_json::json!(-1)),
        ] {
            let mut invalid = valid.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                strict_json_response(&invalid, &contract).is_err(),
                "{pointer}"
            );
        }
        let mut missing = valid.clone();
        missing["choices"][0]["message"]
            .as_object_mut()
            .unwrap()
            .remove("tool_calls");
        assert!(strict_json_response(&missing, &contract).is_err());
        let mut truncated = valid;
        truncated["choices"][0]["finish_reason"] = serde_json::json!("length");
        assert!(strict_json_response(&truncated, &contract)
            .unwrap_err()
            .is::<TruncatedCompletion>());
    }

    #[test]
    fn empty_success_content_is_an_error_so_the_client_can_retry() {
        let response: OpenAIResponse = serde_json::from_str(
            r#"{"choices":[{"message":{"content":"   "}}],"model":"test","usage":null}"#,
        )
        .unwrap();
        assert_eq!(
            response_content(&response).unwrap_err().to_string(),
            "LLM returned an empty response"
        );
    }

    #[test]
    fn truncated_success_is_an_error_so_partial_json_is_never_accepted() {
        let response: OpenAIResponse = serde_json::from_str(
            r#"{"choices":[{"message":{"content":"{\"nodes\":["},"finish_reason":"length"}],"model":"test","usage":null}"#,
        )
        .unwrap();
        assert_eq!(
            response_content(&response).unwrap_err().to_string(),
            "LLM response was truncated"
        );
        assert!(response_content(&response)
            .unwrap_err()
            .is::<TruncatedCompletion>());
    }

    #[test]
    fn deepseek_requests_disable_default_thinking_mode() {
        assert_eq!(
            OpenAIProvider::new(Some("https://api.deepseek.com"))
                .thinking_control(None)
                .unwrap(),
            serde_json::json!({"type": "disabled"})
        );
        assert!(OpenAIProvider::new(Some("https://api.openai.com"))
            .thinking_control(Some(true))
            .is_none());
        assert_eq!(
            OpenAIProvider::new(Some("https://api.deepseek.com"))
                .thinking_control(Some(true))
                .unwrap(),
            serde_json::json!({"type": "enabled"})
        );
    }

    #[test]
    fn explicit_api_bases_preserve_their_version_and_path() {
        for (base, expected) in [
            (
                "https://api.openai.com/",
                "https://api.openai.com/v1/chat/completions",
            ),
            (
                "https://api.deepseek.com/v1/",
                "https://api.deepseek.com/v1/chat/completions",
            ),
            (
                "https://open.bigmodel.cn/api/coding/paas/v4",
                "https://open.bigmodel.cn/api/coding/paas/v4/chat/completions",
            ),
            (
                "https://api.minimax.cn/v1",
                "https://api.minimax.cn/v1/chat/completions",
            ),
            (
                "https://generativelanguage.googleapis.com/v1beta/openai/",
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            ),
            (
                "https://coding-intl.dashscope.aliyuncs.com/v1",
                "https://coding-intl.dashscope.aliyuncs.com/v1/chat/completions",
            ),
            (
                "https://ark.cn-beijing.volces.com/api/coding/v3",
                "https://ark.cn-beijing.volces.com/api/coding/v3/chat/completions",
            ),
            (
                "https://qianfan.baidubce.com/v2/coding",
                "https://qianfan.baidubce.com/v2/coding/chat/completions",
            ),
        ] {
            let provider = OpenAIProvider::new(Some(base));
            assert_eq!(provider.endpoint("/v1/chat/completions"), expected);
            for leaf in ["embeddings", "responses"] {
                assert_eq!(
                    provider.endpoint(&format!("/v1/{leaf}")),
                    expected.replace("chat/completions", leaf)
                );
            }
        }
        assert_eq!(
            OpenAIProvider::new(Some("https://api.anthropic.com")).endpoint("/v1/messages"),
            "https://api.anthropic.com/v1/messages"
        );
        assert!(
            !OpenAIProvider::new(Some("https://api.anthropic.com.untrusted.example"))
                .is_anthropic()
        );
    }

    #[test]
    fn domestic_model_requests_keep_reasoning_out_of_answer_content() {
        let request = ChatRequest::new(LlmOperation::CharacterChat, "MiniMax-M3")
            .max_tokens(512)
            .temperature(0.7)
            .thinking(false)
            .json();
        let body = |base: &str, request: &ChatRequest| {
            serde_json::to_value(OpenAIProvider::new(Some(base)).chat_body(request, false)).unwrap()
        };
        let mini = body("https://api.minimax.cn/v1", &request);
        assert_eq!(mini["reasoning_split"], true);
        assert_eq!(mini["thinking"]["type"], "disabled");
        assert!(mini.get("response_format").is_none());
        let kimi = body(
            "https://api.moonshot.ai/v1",
            &ChatRequest {
                model: "kimi-k2.6".into(),
                ..request.clone()
            },
        );
        assert!(kimi.get("temperature").is_none());
        assert_eq!(kimi["thinking"]["type"], "disabled");
        let glm = body(
            "https://open.bigmodel.cn/api/coding/paas/v4",
            &ChatRequest {
                model: "glm-5.3".into(),
                ..request.clone()
            },
        );
        assert_eq!(glm["thinking"]["type"], "enabled");
        assert_eq!(glm["reasoning_effort"], "low");
        let qwen = body(
            "https://coding.dashscope.aliyuncs.com/v1",
            &ChatRequest {
                model: "qwen3.6-plus".into(),
                ..request
            },
        );
        assert_eq!(qwen["enable_thinking"], false);
    }

    #[test]
    fn usage_accepts_standard_or_deepseek_cache_fields_and_rejects_conflicts() {
        for payload in [
            r#"{"prompt_tokens":10,"completion_tokens":2}"#,
            r#"{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":4}"#,
            r#"{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":4,"prompt_cache_miss_tokens":6}"#,
            r#"{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_miss_tokens":6}"#,
            r#"{"prompt_tokens":10,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":4}}"#,
        ] {
            let usage = serde_json::from_str::<OpenAIUsage>(payload)
                .unwrap()
                .into_usage()
                .unwrap();
            assert!(usage.cached_input_tokens.is_none() || usage.cached_input_tokens == Some(4));
        }
        assert!(serde_json::from_str::<OpenAIUsage>(
            r#"{"prompt_tokens":3,"completion_tokens":2,"prompt_cache_hit_tokens":4}"#,
        )
        .unwrap()
        .into_usage()
        .is_err());
        assert!(serde_json::from_str::<OpenAIUsage>(
            r#"{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":4,"prompt_cache_miss_tokens":7}"#,
        )
        .unwrap()
        .into_usage()
        .is_err());
        assert!(serde_json::from_str::<OpenAIUsage>(
            r#"{"prompt_tokens":10,"completion_tokens":2,"prompt_cache_hit_tokens":4,"prompt_tokens_details":{"cached_tokens":5}}"#,
        )
        .unwrap()
        .into_usage()
        .is_err());
    }

    #[test]
    fn responses_stream_emits_only_output_text_and_terminal_state() {
        assert_eq!(
            parse_responses_stream_frame(SseFrame {
                event: "response.created".into(),
                data: r#"{"type":"response.created","response":{"model":"deepseek-v4-flash"}}"#
                    .into(),
            })
            .unwrap(),
            vec![ChatStreamEvent::ResponseModel("deepseek-v4-flash".into())]
        );
        assert_eq!(
            parse_responses_stream_frame(SseFrame {
                event: "response.output_text.delta".into(),
                data: r#"{"type":"response.output_text.delta","delta":"你好"}"#.into(),
            })
            .unwrap(),
            vec![ChatStreamEvent::Delta("你好".into())]
        );
        assert!(parse_responses_stream_frame(SseFrame {
            event: "response.reasoning_text.delta".into(),
            data: r#"{"type":"response.reasoning_text.delta","delta":"internal"}"#.into(),
        })
        .unwrap()
        .is_empty());
        assert_eq!(
            parse_responses_stream_frame(SseFrame {
                event: "response.completed".into(),
                data: r#"{"type":"response.completed","response":{}}"#.into(),
            })
            .unwrap(),
            vec![ChatStreamEvent::Finished]
        );
        assert!(required_response_model(&serde_json::json!({})).is_err());
    }
}
