#![allow(dead_code, unused_imports)]
use anyhow::{Context, Result};
use axum::{extract::Request, middleware, middleware::Next, response::Response};
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};
use tracing::Instrument;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use user_service::{
    application::diagnostic_budget::DiagnosticBudgetHandler,
    application::handlers::{AuthHandler, LlmUsageHandler},
    domain::{self, entities::runtime_config::RuntimeLlmConfig, repositories::UserRepository},
    infrastructure::{
        auth::{jwt::JwtService, password::BcryptPasswordHasher},
        diagnostic_budget::registration_from_environment,
        http::privacy::AgentPrivacyClient,
        llm::LlmClientTester,
        llm_usage::{pricing_from_environment, PrometheusLlmUsageReader},
        persistence::{
            pg_diagnostic_budget::PgDiagnosticBudgetRepository, pg_user_repo::PgUserRepository,
            PgReadinessProbe,
        },
    },
    interface::http::{router, AppState},
};

/// SPEC 14.1: wrap every request in a span carrying the service name and the
/// propagated X-Trace-Id.
async fn trace_middleware(request: Request, next: Next) -> Response {
    let trace_id = request
        .headers()
        .get("x-trace-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(axum::extract::MatchedPath::as_str)
        .unwrap_or("unmatched")
        .to_owned();
    let start = std::time::Instant::now();
    let span = tracing::info_span!(target: "novelworld_context", "service", service = "user-service", trace_id = %trace_id);
    async {
        let response = next.run(request).await;
        let status = response.status().as_u16();
        let elapsed_ms = start.elapsed().as_millis() as u64;
        if status >= 500 {
            tracing::error!(%method, %route, status, elapsed_ms, "request completed");
        } else if status == 429 {
            tracing::warn!(%method, %route, status, elapsed_ms, "request completed");
        } else {
            tracing::info!(%method, %route, status, elapsed_ms, "request completed");
        }
        response
    }
    .instrument(span)
    .await
}

#[tokio::main]
async fn main() -> Result<()> {
    if let Some(output) =
        llm_client::diagnostic_capability::capability_probe(std::env::args_os().skip(1))
    {
        println!("{output}");
        return Ok(());
    }
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let provision = match arguments.as_slice() {
        [] => false,
        [flag] if flag == "--provision-diagnostic-budget" => true,
        _ => anyhow::bail!("diagnostic_budget_invalid"),
    };
    run_body(provision).await
}

async fn run_body(provision: bool) -> Result<()> {
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(format!(
            "{},reqwest=off,tower_http=off,novelworld_context=info",
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into())
        )))
        .with(tracing_subscriber::fmt::layer().json())
        .with(llm_client::TraceContextLayer)
        .init();

    let service_span = tracing::info_span!(target: "novelworld_context", "service", service = "user-service", trace_id = "");
    async move {
        // SPEC 14.1: every log entry carries the service name and a trace id
        // (empty outside a request, the propagated X-Trace-Id while handling one).

        dotenvy::dotenv().ok();
        let registration = registration_from_environment()?;
        if provision && registration.is_none() {
            anyhow::bail!("diagnostic_budget_invalid");
        }
        let metrics = llm_client::install_metrics("user-service")?;

        let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let options = PgPoolOptions::new().max_connections(10);
        let pool = if registration.is_some() {
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                options.connect(&database_url),
            )
            .await
            .map_err(|_| anyhow::anyhow!("diagnostic_budget_unavailable"))?
            .map_err(|_| anyhow::anyhow!("diagnostic_budget_unavailable"))?
        } else {
            options.connect(&database_url).await?
        };

        let diagnostic_budget = if let Some(registration) = registration {
            let budget = DiagnosticBudgetHandler::new(
                registration,
                Arc::new(PgDiagnosticBudgetRepository::new(pool.clone())),
            )?;
            if provision {
                budget.provision_once().await?;
                println!("diagnostic_budget_provisioned");
                return Ok(());
            }
            budget.verify_startup().await?;
            llm_client::diagnostic_budget::validate_environment()?;
            Some(Arc::new(budget))
        } else {
            None
        };

        tracing::info!("Connected to PostgreSQL");

        let jwt_secret = std::env::var("JWT_SECRET").expect("JWT_SECRET must be set");
        llm_client::validate_jwt_secret(&jwt_secret)?;
        let access_token_expiry: i64 = std::env::var("AUTH_ACCESS_TOKEN_EXPIRY")
            .unwrap_or_else(|_| "3600".into())
            .parse()
            .unwrap_or(3600);
        let refresh_token_expiry: i64 = std::env::var("AUTH_REFRESH_TOKEN_EXPIRY")
            .unwrap_or_else(|_| "604800".into())
            .parse()
            .unwrap_or(604800);

        let runtime_config_key = std::env::var("RUNTIME_CONFIG_KEY")
            .expect("RUNTIME_CONFIG_KEY must be set to 64 hexadecimal characters");
        let internal_service_token =
            std::env::var("INTERNAL_SERVICE_TOKEN").expect("INTERNAL_SERVICE_TOKEN must be set");
        llm_client::validate_internal_service_token(&internal_service_token)?;
        let environment_llm_config = RuntimeLlmConfig::from_environment(
            std::env::var("LLM_API_URL").unwrap_or_else(|_| "https://api.openai.com".into()),
            std::env::var("LLM_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into()),
            std::env::var("LLM_API_KEY").unwrap_or_default(),
        );

        let jwt = Arc::new(
            JwtService::new(&jwt_secret, access_token_expiry)
                .context("Failed to initialize JWT keys")?,
        );
        let user_repo = Arc::new(PgUserRepository::new(pool.clone(), &runtime_config_key)?);
        // Prove the root key can decrypt retained configuration before this
        // process advertises readiness or accepts traffic.
        user_repo.find_runtime_llm_config().await?;
        let agent_service_url = std::env::var("AGENT_SERVICE_URL")
            .unwrap_or_else(|_| "http://agent-service:8003".into());
        let privacy_cleanup = Arc::new(AgentPrivacyClient::new(
            agent_service_url,
            internal_service_token.clone(),
        )?);

        let token_issuer: Arc<dyn domain::ports::AccessTokenIssuer> = jwt;
        let handler = Arc::new(AuthHandler {
            user_repo: user_repo.clone(),
            jwt: token_issuer,
            llm_tester: Arc::new(LlmClientTester),
            privacy_cleanup,
            environment_llm_config: environment_llm_config.clone(),
            refresh_token_expiry,
            password_hasher: Arc::new(BcryptPasswordHasher::new(2)),
        });
        let llm_usage_handler = Arc::new(LlmUsageHandler {
            user_repo,
            usage_reader: Arc::new(PrometheusLlmUsageReader::new(
                &std::env::var("PROMETHEUS_URL")
                    .unwrap_or_else(|_| "http://prometheus:9090".into()),
                30,
            )?),
            pricing: pricing_from_environment(
                &std::env::var("LLM_PRICING_USD_PER_MILLION").unwrap_or_else(|_| "{}".into()),
                &std::env::var("LLM_PRICING_CNY_PER_MILLION").unwrap_or_else(|_| "{}".into()),
                std::env::var("USD_CNY_RATE").ok().as_deref(),
            )?,
            environment_llm_config,
        });

        let readiness = Arc::new(PgReadinessProbe::new(pool));
        let state = AppState {
            diagnostic_budget,
            handler,
            llm_usage_handler,
            readiness,
            internal_service_token: internal_service_token.into(),
            metrics,
        };

        let app = router(state)
            .layer(
                CorsLayer::new()
                    .allow_origin(Any)
                    .allow_methods(Any)
                    .allow_headers(Any),
            )
            .layer(middleware::from_fn(trace_middleware));

        let port = std::env::var("PORT").unwrap_or_else(|_| "8001".into());
        let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0".into());
        let addr = format!("{}:{}", bind_addr, port);
        tracing::info!("user-service listening on {}", addr);

        let listener = tokio::net::TcpListener::bind(&addr).await?;
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown_signal())
            .await?;

        Ok(())
    }
    .instrument(service_span)
    .await
}

async fn shutdown_signal() {
    use tokio::signal;
    let ctrl_c = signal::ctrl_c();
    #[cfg(unix)]
    let mut sigterm = signal::unix::signal(signal::unix::SignalKind::terminate()).unwrap();
    #[cfg(unix)]
    tokio::select! {
        _ = ctrl_c => { tracing::info!("Received SIGINT"); }
        _ = sigterm.recv() => { tracing::info!(service = "user-service", trace_id = "", "Received SIGTERM"); }
    }
    #[cfg(not(unix))]
    ctrl_c.await.ok();
}
