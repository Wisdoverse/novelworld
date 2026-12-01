use crate::{ChatRequest, EmbeddingResponse, TraceContextExt, Usage};
use futures::StreamExt;
use serde::de::{value::MapAccessDeserializer, DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    marker::PhantomData,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::time::Instant;
use uuid::{Uuid, Variant, Version};

pub const CONTRACT_HEADER: &str = "X-LLM-Budget-Contract";
pub const MAX_CONTROL_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetControlError;

impl std::fmt::Display for BudgetControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("diagnostic_budget_control_failed")
    }
}
impl std::error::Error for BudgetControlError {}

#[derive(Debug)]
pub struct BudgetEvidenceError;

impl std::fmt::Display for BudgetEvidenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("diagnostic_budget_evidence_failed")
    }
}
impl std::error::Error for BudgetEvidenceError {}

/// Canonical spelling is checked before UUID deserialization can erase it.
pub fn canonical_uuid(value: &str) -> Result<Uuid, BudgetControlError> {
    let id = Uuid::parse_str(value).map_err(|_| BudgetControlError)?;
    if id.get_version() != Some(Version::Random)
        || id.get_variant() != Variant::RFC4122
        || id.to_string() != value
    {
        return Err(BudgetControlError);
    }
    Ok(id)
}

fn deserialize_uuid<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Uuid, D::Error> {
    canonical_uuid(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

// Serde's derived struct decoder also accepts positional arrays unless the decoder requires a map.
fn deserialize_object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Object<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(Object(PhantomData))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub contract: String,
    pub profile: String,
    pub profile_sha256: String,
    #[serde(deserialize_with = "deserialize_uuid")]
    pub budget_id: Uuid,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Amount {
    pub attempts: u64,
    pub tokens: u64,
    pub cost_micro_cny: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReserveRequest {
    pub binding: Binding,
    #[serde(deserialize_with = "deserialize_uuid")]
    pub attempt_id: Uuid,
    pub provider: String,
    pub model: String,
    pub origin: String,
    pub operation: String,
    pub output_limit: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReservationResponse {
    #[serde(deserialize_with = "deserialize_object")]
    pub binding: Binding,
    #[serde(deserialize_with = "deserialize_uuid")]
    pub attempt_id: Uuid,
    pub ordinal: u64,
    #[serde(deserialize_with = "deserialize_object")]
    pub reservation: Amount,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct ReservationAcknowledgement(
    #[serde(deserialize_with = "deserialize_object")] ReservationResponse,
);

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SettlementUsage {
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettleRequest {
    pub binding: Binding,
    #[serde(deserialize_with = "deserialize_uuid")]
    pub attempt_id: Uuid,
    pub usage: SettlementUsage,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettlementResponse {
    pub binding: Binding,
    #[serde(deserialize_with = "deserialize_uuid")]
    pub attempt_id: Uuid,
    pub usage: SettlementUsage,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SealRequest {
    pub binding: Binding,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SealResponse {
    pub binding: Binding,
    pub sealed: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotResponse {
    pub binding: Binding,
    pub limits: Amount,
    pub charged: Amount,
    pub expires_at: String,
    pub sealed: bool,
}

// This schema reads only trusted compiled JSON. Wire schemas above are separately strict.
#[derive(Deserialize)]
pub(crate) struct CompiledProfile {
    pub contract: String,
    pub profile: String,
    pub provider: String,
    pub model: String,
    pub origin: String,
    pub input_token_ceiling: u64,
    pub input_micro_cny: u64,
    pub output_micro_cny: u64,
    pub max_messages: usize,
    pub max_request_bytes: usize,
    #[serde(default)]
    pub embedding_provider: Option<String>,
    #[serde(default)]
    pub embedding_model: Option<String>,
    #[serde(default)]
    pub embedding_origin: Option<String>,
    #[serde(default)]
    pub embedding_input_token_ceiling: Option<u64>,
    #[serde(default)]
    pub embedding_input_micro_cny: Option<u64>,
    #[serde(default)]
    pub embedding_max_request_bytes: Option<usize>,
    #[serde(default)]
    pub embedding_dimensions: Option<usize>,
    #[serde(default, rename = "embedding_storage_dimensions")]
    pub _embedding_storage_dimensions: Option<usize>,
    #[serde(default, rename = "embedding_runtime_image")]
    pub _embedding_runtime_image: Option<String>,
    #[serde(default, rename = "embedding_model_revision")]
    pub _embedding_model_revision: Option<String>,
    #[serde(default, rename = "embedding_probe_image")]
    pub _embedding_probe_image: Option<String>,
    pub max_limits: Amount,
    pub operations: BTreeMap<String, u32>,
}

pub(crate) fn profile() -> &'static CompiledProfile {
    static PROFILE: OnceLock<CompiledProfile> = OnceLock::new();
    PROFILE.get_or_init(|| {
        serde_json::from_str(PROFILE_JSON).expect("valid compiled diagnostic profile")
    })
}

pub(crate) fn profile_named(name: &str) -> Result<&'static CompiledProfile, BudgetControlError> {
    static MEMORY_PROFILE: OnceLock<CompiledProfile> = OnceLock::new();
    static LOCAL_MEMORY_PROFILE: OnceLock<CompiledProfile> = OnceLock::new();
    static CURRENT_LOCAL_MEMORY_PROFILE: OnceLock<CompiledProfile> = OnceLock::new();
    match name {
        "vision-journey-diagnostic-v1" => Ok(profile()),
        "four-layer-journey-diagnostic-v2" => Ok(MEMORY_PROFILE.get_or_init(|| {
            serde_json::from_str(MEMORY_PROFILE_JSON).expect("valid compiled memory profile")
        })),
        "four-layer-journey-diagnostic-v3" => Ok(LOCAL_MEMORY_PROFILE.get_or_init(|| {
            serde_json::from_str(LOCAL_MEMORY_PROFILE_JSON)
                .expect("valid compiled local memory profile")
        })),
        "four-layer-journey-diagnostic-v4" => Ok(CURRENT_LOCAL_MEMORY_PROFILE.get_or_init(|| {
            serde_json::from_str(CURRENT_LOCAL_MEMORY_PROFILE_JSON)
                .expect("valid compiled current local memory profile")
        })),
        _ => Err(BudgetControlError),
    }
}

fn selected_profile() -> Result<&'static CompiledProfile, BudgetControlError> {
    let name = std::env::var_os("LLM_DIAGNOSTIC_PROFILE")
        .unwrap_or_else(|| "vision-journey-diagnostic-v1".into())
        .into_string()
        .map_err(|_| BudgetControlError)?;
    profile_named(&name)
}

impl Binding {
    pub fn from_environment() -> Result<Option<Self>, BudgetControlError> {
        let id = std::env::var_os("LLM_DIAGNOSTIC_BUDGET_ID")
            .unwrap_or_default()
            .into_string()
            .map_err(|_| BudgetControlError)?;
        let limits = std::env::var_os("LLM_DIAGNOSTIC_BUDGET_LIMITS")
            .unwrap_or_default()
            .into_string()
            .map_err(|_| BudgetControlError)?;
        if id.is_empty() {
            return if limits.is_empty()
                && std::env::var_os("LLM_DIAGNOSTIC_PROFILE")
                    .is_none_or(|value| value == "vision-journey-diagnostic-v1")
            {
                Ok(None)
            } else {
                Err(BudgetControlError)
            };
        }
        Ok(Some(Self::for_profile(
            canonical_uuid(&id)?,
            selected_profile()?,
        )))
    }

    #[cfg(test)]
    pub(crate) fn new(budget_id: Uuid) -> Self {
        Self::for_profile(budget_id, profile())
    }

    #[cfg(test)]
    pub(crate) fn new_for_profile(budget_id: Uuid, name: &str) -> Self {
        Self::for_profile(budget_id, profile_named(name).expect("test profile exists"))
    }

    fn for_profile(budget_id: Uuid, profile: &CompiledProfile) -> Self {
        Self {
            budget_id,
            contract: profile.contract.clone(),
            profile: profile.profile.clone(),
            profile_sha256: profile_sha256_for(&profile.profile),
        }
    }
}

/// A root URL only. Internal HTTP is permitted; provider origin is checked separately.
pub(crate) fn root_url(value: &str) -> Result<reqwest::Url, BudgetControlError> {
    // URL normalization can erase an empty userinfo component or embedded control bytes.
    if value.bytes().any(|byte| byte.is_ascii_control())
        || value.split_once("://").is_some_and(|(_, rest)| {
            rest.split(['/', '?', '#'])
                .next()
                .is_some_and(|authority| authority.contains('@'))
        })
    {
        return Err(BudgetControlError);
    }
    let url = reqwest::Url::parse(value).map_err(|_| BudgetControlError)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
        || value.trim() != value
    {
        return Err(BudgetControlError);
    }
    Ok(url)
}

#[derive(Clone)]
pub(crate) struct BudgetClient {
    binding: Binding,
    profile: &'static CompiledProfile,
    http: reqwest::Client,
    control_origin: String,
    token: String,
}

/// Deliberately not Clone: one reserve acknowledgement authorizes one reviewed dispatch path.
pub(crate) struct Grant {
    attempt_id: Uuid,
    output_limit: u32,
    model: String,
    input_token_ceiling: u64,
}

impl BudgetClient {
    pub(crate) fn from_environment() -> Result<Option<Arc<Self>>, BudgetControlError> {
        let Some(binding) = Binding::from_environment()? else {
            return Ok(None);
        };
        let origin = std::env::var("USER_SERVICE_URL").map_err(|_| BudgetControlError)?;
        let token = std::env::var("INTERNAL_SERVICE_TOKEN").map_err(|_| BudgetControlError)?;
        Ok(Some(Arc::new(Self::new(binding, &origin, token)?)))
    }

    pub(crate) fn new(
        binding: Binding,
        origin: &str,
        token: String,
    ) -> Result<Self, BudgetControlError> {
        let profile = profile_named(&binding.profile)?;
        if binding != Binding::for_profile(canonical_uuid(&binding.budget_id.to_string())?, profile)
        {
            return Err(BudgetControlError);
        }
        crate::validate_internal_service_token(&token).map_err(|_| BudgetControlError)?;
        let origin = root_url(origin)?;
        Ok(Self {
            binding,
            profile,
            token,
            control_origin: origin.origin().ascii_serialization(),
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .timeout(Duration::from_secs(5))
                .build()
                .map_err(|_| BudgetControlError)?,
        })
    }

    pub(crate) fn binding(&self) -> &Binding {
        &self.binding
    }

    async fn post<B: Serialize, R: DeserializeOwned>(
        &self,
        suffix: &str,
        body: &B,
        deadline: Instant,
    ) -> Result<R, BudgetControlError> {
        let body = serde_json::to_vec(body).map_err(|_| BudgetControlError)?;
        if body.len() > MAX_CONTROL_BYTES || Instant::now() >= deadline {
            return Err(BudgetControlError);
        }
        let deadline = deadline.min(Instant::now() + Duration::from_secs(5));
        tokio::time::timeout_at(deadline, async {
            let response = self
                .http
                .post(format!(
                    "{}/internal/llm-budget/{}/{}",
                    self.control_origin, self.binding.budget_id, suffix
                ))
                .with_trace_context()
                .header("X-Internal-Service-Token", &self.token)
                .header(CONTRACT_HEADER, &self.binding.contract)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await
                .map_err(|_| BudgetControlError)?;
            if response.status() != reqwest::StatusCode::OK
                || response
                    .content_length()
                    .is_some_and(|length| length > MAX_CONTROL_BYTES as u64)
            {
                return Err(BudgetControlError);
            }
            let mut body = Vec::new();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|_| BudgetControlError)?;
                if body.len().saturating_add(chunk.len()) > MAX_CONTROL_BYTES {
                    return Err(BudgetControlError);
                }
                body.extend_from_slice(&chunk);
            }
            serde_json::from_slice(&body).map_err(|_| BudgetControlError)
        })
        .await
        .map_err(|_| BudgetControlError)?
    }

    pub(crate) async fn reserve(
        &self,
        provider: &str,
        origin: &str,
        request: &ChatRequest,
        wire: &[u8],
        deadline: Instant,
    ) -> Result<Grant, BudgetControlError> {
        let quote = validate_dispatch_for_profile(self.profile, provider, origin, request, wire)?;
        self.request_grant(
            ReserveRequest {
                binding: self.binding.clone(),
                attempt_id: Uuid::new_v4(),
                provider: provider.into(),
                model: request.model.clone(),
                origin: self.profile.origin.clone(),
                operation: request.operation.to_str().into(),
                output_limit: request
                    .effective_max_output_tokens()
                    .ok_or(BudgetControlError)?,
            },
            quote,
            self.profile.input_token_ceiling,
            deadline,
        )
        .await
    }

    pub(crate) async fn reserve_embedding(
        &self,
        provider: &str,
        origin: &str,
        model: &str,
        wire: &[u8],
        deadline: Instant,
    ) -> Result<Grant, BudgetControlError> {
        let expected_provider = self
            .profile
            .embedding_provider
            .as_deref()
            .ok_or(BudgetControlError)?;
        let expected_model = self
            .profile
            .embedding_model
            .as_deref()
            .ok_or(BudgetControlError)?;
        let expected_origin = self
            .profile
            .embedding_origin
            .as_deref()
            .ok_or(BudgetControlError)?;
        let input_token_ceiling = self
            .profile
            .embedding_input_token_ceiling
            .ok_or(BudgetControlError)?;
        let input_micro_cny = self
            .profile
            .embedding_input_micro_cny
            .ok_or(BudgetControlError)?;
        let max_request_bytes = self
            .profile
            .embedding_max_request_bytes
            .ok_or(BudgetControlError)?;
        let origin = root_url(origin)?;
        if provider != expected_provider
            || model != expected_model
            || origin.origin().ascii_serialization() != expected_origin
            || wire.len() > max_request_bytes
            || self.profile.operations.get("embedding") != Some(&0)
        {
            return Err(BudgetControlError);
        }
        let quote = Amount {
            attempts: 1,
            tokens: input_token_ceiling,
            cost_micro_cny: input_token_ceiling
                .checked_mul(input_micro_cny)
                .ok_or(BudgetControlError)?,
        };
        self.request_grant(
            ReserveRequest {
                binding: self.binding.clone(),
                attempt_id: Uuid::new_v4(),
                provider: provider.into(),
                model: model.into(),
                origin: expected_origin.into(),
                operation: "embedding".into(),
                output_limit: 0,
            },
            quote,
            input_token_ceiling,
            deadline,
        )
        .await
    }

    async fn request_grant(
        &self,
        request: ReserveRequest,
        quote: Amount,
        input_token_ceiling: u64,
        deadline: Instant,
    ) -> Result<Grant, BudgetControlError> {
        let ReservationAcknowledgement(response) = self.post("reserve", &request, deadline).await?;
        if response.binding != request.binding
            || response.attempt_id != request.attempt_id
            || response.ordinal == 0
            || response.ordinal > self.profile.max_limits.attempts
            || response.reservation != quote
        {
            return Err(BudgetControlError);
        }
        // A late acknowledgement never extends the original deadline.
        if Instant::now() >= deadline {
            return Err(BudgetControlError);
        }
        Ok(Grant {
            attempt_id: request.attempt_id,
            output_limit: request.output_limit,
            model: request.model,
            input_token_ceiling,
        })
    }

    pub(crate) async fn settle(
        &self,
        grant: Grant,
        model: Option<&str>,
        usage: Option<&Usage>,
        deadline: Instant,
    ) -> Result<(), BudgetEvidenceError> {
        let usage = usage.ok_or(BudgetEvidenceError)?;
        if model != Some(grant.model.as_str())
            || u64::from(usage.input_tokens) > grant.input_token_ceiling
            || usage.output_tokens > grant.output_limit
            || usage
                .cached_input_tokens
                .is_some_and(|cached| cached > usage.input_tokens)
        {
            return Err(BudgetEvidenceError);
        }
        let usage = SettlementUsage {
            model: grant.model,
            input_tokens: u64::from(usage.input_tokens),
            output_tokens: u64::from(usage.output_tokens),
            cached_input_tokens: usage.cached_input_tokens.map(u64::from),
        };
        let request = SettleRequest {
            binding: self.binding.clone(),
            attempt_id: grant.attempt_id,
            usage,
        };
        let response: SettlementResponse = self
            .post("settle", &request, deadline)
            .await
            .map_err(|_| BudgetEvidenceError)?;
        if response.binding != self.binding
            || response.attempt_id != grant.attempt_id
            || response.usage != request.usage
        {
            return Err(BudgetEvidenceError);
        }
        Ok(())
    }

    pub(crate) fn validate_embedding_result(
        &self,
        response: &EmbeddingResponse,
    ) -> Result<(), BudgetEvidenceError> {
        if response.embedding.len()
            != self
                .profile
                .embedding_dimensions
                .ok_or(BudgetEvidenceError)?
            || response.embedding.iter().any(|value| !value.is_finite())
        {
            return Err(BudgetEvidenceError);
        }
        Ok(())
    }
}

/// Bootstrap validation for the owner, whose Settings tester is constructed only after startup.
pub fn validate_environment() -> Result<(), BudgetControlError> {
    BudgetClient::from_environment().map(|_| ())
}

#[cfg(test)]
pub(crate) fn validate_dispatch(
    provider: &str,
    origin: &str,
    request: &ChatRequest,
    wire: &[u8],
) -> Result<Amount, BudgetControlError> {
    validate_dispatch_for_profile(profile(), provider, origin, request, wire)
}

fn validate_dispatch_for_profile(
    profile: &CompiledProfile,
    provider: &str,
    origin: &str,
    request: &ChatRequest,
    wire: &[u8],
) -> Result<Amount, BudgetControlError> {
    let origin = root_url(origin)?;
    let output = request
        .effective_max_output_tokens()
        .ok_or(BudgetControlError)?;
    if origin.origin().ascii_serialization() != profile.origin
        || provider != profile.provider
        || request.model != profile.model
        || request.thinking != Some(false)
        || request.messages.len() > profile.max_messages
        || request
            .messages
            .iter()
            .any(|message| !matches!(message.role.as_str(), "system" | "user" | "assistant"))
        || wire.len() > profile.max_request_bytes
        || output == 0
        || profile
            .operations
            .get(request.operation.to_str())
            .is_none_or(|ceiling| output > *ceiling)
    {
        return Err(BudgetControlError);
    }
    let output = u64::from(output);
    Ok(Amount {
        attempts: 1,
        tokens: profile
            .input_token_ceiling
            .checked_add(output)
            .ok_or(BudgetControlError)?,
        cost_micro_cny: profile
            .input_token_ceiling
            .checked_mul(profile.input_micro_cny)
            .and_then(|input| {
                output
                    .checked_mul(profile.output_micro_cny)
                    .and_then(|output| input.checked_add(output))
            })
            .ok_or(BudgetControlError)?,
    })
}

pub const PROFILE_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/llm-budget/diagnostic-v1.json"
));

pub const MEMORY_PROFILE_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/llm-budget/diagnostic-v2.json"
));

pub const LOCAL_MEMORY_PROFILE_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/llm-budget/diagnostic-v3.json"
));

pub const CURRENT_LOCAL_MEMORY_PROFILE_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/llm-budget/diagnostic-v4.json"
));

/// Hash the exact compiled profile bytes; no downloaded policy or mutable runtime pricing.
pub fn profile_sha256() -> String {
    profile_sha256_for("vision-journey-diagnostic-v1")
}

pub fn profile_sha256_for(name: &str) -> String {
    let bytes = match name {
        "vision-journey-diagnostic-v1" => PROFILE_JSON.as_bytes(),
        "four-layer-journey-diagnostic-v2" => MEMORY_PROFILE_JSON.as_bytes(),
        "four-layer-journey-diagnostic-v3" => LOCAL_MEMORY_PROFILE_JSON.as_bytes(),
        "four-layer-journey-diagnostic-v4" => CURRENT_LOCAL_MEMORY_PROFILE_JSON.as_bytes(),
        _ => return String::new(),
    };
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod trace_context_tests {
    use super::*;
    use crate::trace_context::test_support::HeaderCapture;
    use tracing::Instrument;
    use tracing_subscriber::layer::SubscriberExt;

    #[tokio::test]
    async fn control_calls_forward_the_trace_id_only_inside_a_request_span() {
        let _guard = tracing::subscriber::set_default(
            tracing_subscriber::registry().with(crate::TraceContextLayer),
        );
        let mut control = HeaderCapture::start().await;
        let client = BudgetClient::new(
            Binding::new(Uuid::new_v4()),
            &control.origin,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let _: serde_json::Value = client
            .post("reserve", &serde_json::json!({}), deadline)
            .instrument(tracing::info_span!("request", trace_id = "budget-trace"))
            .await
            .unwrap();
        assert_eq!(
            control.next_trace_id().await.as_deref(),
            Some("budget-trace")
        );
        let _: serde_json::Value = client
            .post("settle", &serde_json::json!({}), deadline)
            .await
            .unwrap();
        assert_eq!(control.next_trace_id().await, None);
    }
}
