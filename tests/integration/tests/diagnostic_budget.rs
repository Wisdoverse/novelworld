use chrono::{Duration, Utc};
use futures::future::join_all;
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::sync::Arc;
use user_service::{
    domain::{
        entities::diagnostic_budget::{
            Amount, Attempt, BudgetError, BudgetSnapshot, Profile, Registration, Reservation,
            Settlement,
        },
        repositories::diagnostic_budget::DiagnosticBudgetRepository,
    },
    infrastructure::persistence::pg_diagnostic_budget::PgDiagnosticBudgetRepository,
};
use uuid::Uuid;

async fn pool() -> PgPool {
    pool_with(PgPoolOptions::new().max_connections(16)).await
}

async fn pool_with(options: PgPoolOptions) -> PgPool {
    options
        .connect(
            &std::env::var("TEST_DATABASE_URL")
                .unwrap_or_else(|_| "postgres://test:test@localhost:25432/novelworld_test".into()),
        )
        .await
        .expect("dedicated migrated integration database")
}

fn registration() -> Registration {
    let profile = Profile::compiled();
    Registration {
        budget_id: Uuid::new_v4(),
        contract: profile.contract,
        profile: profile.profile,
        profile_sha256: user_service::infrastructure::diagnostic_budget::profile_sha256(),
        limits: profile.max_limits,
        expires_at: chrono::DateTime::from_timestamp(
            (Utc::now() + Duration::hours(1)).timestamp(),
            0,
        )
        .unwrap(),
    }
}

fn attempt() -> Attempt {
    Attempt {
        attempt_id: Uuid::new_v4(),
        operation: "setup_connection".into(),
        output_limit: 8,
    }
}

fn usage() -> Settlement {
    Settlement {
        model: Profile::compiled().model,
        input_tokens: 10,
        output_tokens: 2,
        cached_input_tokens: None,
    }
}

const LEDGER_INPUT_LIMIT: u64 = 1_048_576;
const LEDGER_MODEL: &str = "deepseek-flash";

fn ledger_amounts(input: u64, output: u64) -> (u64, u64) {
    // Frozen vision-journey-diagnostic-v1 input and output prices in micro-CNY.
    (input + output, input * 4 + output * 12)
}

fn reservation_amounts(attempt: &Attempt) -> (u64, u64) {
    ledger_amounts(LEDGER_INPUT_LIMIT, u64::from(attempt.output_limit))
}

fn usage_tuple(usage: &Settlement) -> (&str, u64, u64, Option<u64>) {
    (
        &usage.model,
        usage.input_tokens,
        usage.output_tokens,
        usage.cached_input_tokens,
    )
}

struct LedgerReceipt {
    attempt: Attempt,
    usage: Option<Settlement>,
}

#[derive(Default)]
struct BudgetLedger {
    receipts: Vec<LedgerReceipt>,
    sealed: bool,
    expired: bool,
}

impl BudgetLedger {
    fn charged(&self) -> Amount {
        // Recompute from receipts so the reference never applies the owner's refund arithmetic.
        let (tokens, cost_micro_cny) =
            self.receipts
                .iter()
                .fold((0, 0), |(tokens, cost), receipt| {
                    let (line_tokens, line_cost) = match &receipt.usage {
                        Some(usage) => ledger_amounts(usage.input_tokens, usage.output_tokens),
                        None => reservation_amounts(&receipt.attempt),
                    };
                    (tokens + line_tokens, cost + line_cost)
                });
        Amount {
            attempts: self.receipts.len() as u64,
            tokens,
            cost_micro_cny,
        }
    }

    fn reserve(&mut self, limits: Amount, attempt: &Attempt) -> Result<Reservation, BudgetError> {
        if self
            .receipts
            .iter()
            .any(|receipt| receipt.attempt.attempt_id == attempt.attempt_id)
        {
            return Err(BudgetError::Conflict);
        }
        if self.sealed || self.expired {
            return Err(BudgetError::Closed);
        }
        let current = self.charged();
        let (tokens, cost_micro_cny) = reservation_amounts(attempt);
        if current.attempts == limits.attempts
            || tokens > limits.tokens - current.tokens
            || cost_micro_cny > limits.cost_micro_cny - current.cost_micro_cny
        {
            return Err(BudgetError::Exhausted);
        }
        self.receipts.push(LedgerReceipt {
            attempt: attempt.clone(),
            usage: None,
        });
        Ok(Reservation {
            attempt_id: attempt.attempt_id,
            ordinal: self.receipts.len() as u64,
            amount: Amount {
                attempts: 1,
                tokens,
                cost_micro_cny,
            },
        })
    }

    fn settle(&mut self, attempt_id: Uuid, usage: &Settlement) -> Result<(), BudgetError> {
        let receipt = self
            .receipts
            .iter_mut()
            .find(|receipt| receipt.attempt.attempt_id == attempt_id)
            .ok_or(BudgetError::NotFound)?;
        if let Some(previous) = &receipt.usage {
            return if usage_tuple(previous) == usage_tuple(usage) {
                Ok(())
            } else {
                Err(BudgetError::Conflict)
            };
        }
        if usage.output_tokens > u64::from(receipt.attempt.output_limit) {
            return Err(BudgetError::Invalid);
        }
        receipt.usage = Some(usage.clone());
        Ok(())
    }

    async fn assert_persisted(
        &self,
        pool: &PgPool,
        repo: &PgDiagnosticBudgetRepository,
        registration: &Registration,
        context: &str,
    ) {
        assert_eq!(
            repo.read(registration).await,
            Ok(BudgetSnapshot {
                registration: registration.clone(),
                charged: self.charged(),
                sealed: self.sealed,
            }),
            "snapshot after {context}"
        );

        let receipts: Vec<serde_json::Value> = sqlx::query_scalar(
            "SELECT to_jsonb(receipt) - 'budget_id' FROM diagnostic_llm_attempts AS receipt
             WHERE budget_id = $1 ORDER BY ordinal",
        )
        .bind(registration.budget_id)
        .fetch_all(pool)
        .await
        .unwrap();
        let expected: Vec<_> = self
            .receipts
            .iter()
            .enumerate()
            .map(|(index, receipt)| {
                let (tokens, cost) = reservation_amounts(&receipt.attempt);
                let usage = receipt.usage.as_ref();
                serde_json::json!({
                    "attempt_id": receipt.attempt.attempt_id.to_string(),
                    "ordinal": index + 1,
                    "operation": receipt.attempt.operation,
                    "output_limit": receipt.attempt.output_limit,
                    "reservation_tokens": tokens,
                    "reservation_cost_micro_cny": cost,
                    "settled": usage.is_some(),
                    "settlement_model": usage.map(|usage| &usage.model),
                    "input_tokens": usage.map(|usage| usage.input_tokens),
                    "output_tokens": usage.map(|usage| usage.output_tokens),
                    "cached_input_tokens": usage.and_then(|usage| usage.cached_input_tokens),
                })
            })
            .collect();
        assert_eq!(receipts, expected, "receipt rows after {context}");
    }
}

#[derive(Clone, Copy, Debug)]
enum BudgetStep<'a> {
    Reserve(usize),
    Settle(usize, &'a Settlement),
    Seal,
    Expire,
}

async fn run_budget_history<'a>(
    pool: &PgPool,
    repo: &PgDiagnosticBudgetRepository,
    limits: Amount,
    attempts: &[Attempt],
    steps: impl IntoIterator<Item = BudgetStep<'a>>,
    context: &str,
) {
    use BudgetStep::{Expire, Reserve, Seal, Settle};

    let mut registration = Registration {
        limits,
        ..registration()
    };
    assert_eq!(
        repo.provision(&registration).await,
        Ok(()),
        "provision for {context}"
    );
    let mut ledger = BudgetLedger::default();
    ledger
        .assert_persisted(pool, repo, &registration, context)
        .await;
    for (index, step) in steps.into_iter().enumerate() {
        let context = format!("{context}, step {}: {step:?}", index + 1);
        match step {
            Reserve(slot) => assert_eq!(
                repo.reserve(&registration, &attempts[slot]).await,
                ledger.reserve(limits, &attempts[slot]),
                "{context}"
            ),
            Settle(slot, usage) => {
                let id = attempts[slot].attempt_id;
                assert_eq!(
                    repo.settle(&registration, id, usage).await,
                    ledger.settle(id, usage),
                    "{context}"
                );
            }
            Seal => {
                assert_eq!(repo.seal(&registration).await, Ok(()), "{context}");
                ledger.sealed = true;
            }
            Expire => {
                // Move only this fixture behind the database clock without a sleep.
                registration.expires_at = sqlx::query_scalar(
                    "UPDATE diagnostic_llm_budgets
                     SET expires_at = date_trunc('second', clock_timestamp()) - interval '1 minute'
                     WHERE budget_id = $1 RETURNING expires_at",
                )
                .bind(registration.budget_id)
                .fetch_one(pool)
                .await
                .unwrap();
                ledger.expired = true;
            }
        }
        ledger
            .assert_persisted(pool, repo, &registration, &context)
            .await;
    }
}

#[tokio::test]
async fn generated_budget_histories_match_the_receipt_ledger() {
    use BudgetStep::{Expire, Reserve, Seal, Settle};

    let pool = pool().await;
    let repo = PgDiagnosticBudgetRepository::new(pool.clone());
    let attempts = [
        ("setup_connection", 3),
        ("character_extraction", 7),
        ("memory_summary", 5),
        ("translation", 9),
    ]
    .map(|(operation, output_limit)| Attempt {
        attempt_id: Uuid::new_v4(),
        operation: operation.into(),
        output_limit,
    });
    let output_limit = attempts[..3]
        .iter()
        .map(|attempt| u64::from(attempt.output_limit))
        .sum();
    let (tokens, cost) = ledger_amounts(3 * LEDGER_INPUT_LIMIT, output_limit);
    let usage = Settlement {
        model: LEDGER_MODEL.into(),
        input_tokens: 10,
        output_tokens: 2,
        cached_input_tokens: None,
    };
    let invalid = Settlement {
        output_tokens: u64::from(attempts[1].output_limit) + 1,
        ..usage.clone()
    };
    let late = Settlement {
        cached_input_tokens: Some(1),
        ..usage.clone()
    };
    let conflicts = [
        Settlement {
            model: "different-model".into(),
            ..usage.clone()
        },
        Settlement {
            input_tokens: usage.input_tokens + 1,
            ..usage.clone()
        },
        Settlement {
            output_tokens: usage.output_tokens + 1,
            ..usage.clone()
        },
        Settlement {
            cached_input_tokens: Some(0),
            ..usage.clone()
        },
    ];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for (dimension, label) in ["attempts", "tokens", "cost"].into_iter().enumerate() {
        for offset in [-1, 0, 1] {
            let mut limits = [8, 10_000_000, 25_000_000];
            limits[dimension] = [3, tokens, cost][dimension]
                .checked_add_signed(offset)
                .unwrap();
            let [attempt_limit, token_limit, cost_limit] = limits;
            let limits = Amount {
                attempts: attempt_limit,
                tokens: token_limit,
                cost_micro_cny: cost_limit,
            };
            for (close, order) in [Seal, Expire]
                .into_iter()
                .flat_map(|close| orders.map(|order| (close, order)))
            {
                let middle = [Reserve(2), Settle(1, &usage), close];
                let [first, second, third] = order.map(|index| middle[index]);
                let steps = [
                    Reserve(0),
                    Reserve(1),
                    Settle(1, &invalid),
                    first,
                    second,
                    third,
                    Reserve(0),
                    Settle(1, &usage),
                    Settle(0, &late),
                    Reserve(3),
                    Seal,
                ];
                let context = format!("{label} limit {offset:+}, {close:?}, order {order:?}");
                run_budget_history(
                    &pool,
                    &repo,
                    limits,
                    &attempts,
                    steps
                        .into_iter()
                        .chain(conflicts.iter().map(|usage| Settle(1, usage))),
                    &context,
                )
                .await;
            }
        }
    }
}

#[tokio::test]
async fn v2_embedding_receipt_accepts_zero_output_and_settles_exact_usage() {
    let repo = PgDiagnosticBudgetRepository::new(pool().await);
    let profile = Profile::compiled_named("four-layer-journey-diagnostic-v2").unwrap();
    let registration = Registration {
        budget_id: Uuid::new_v4(),
        contract: profile.contract.clone(),
        profile: profile.profile.clone(),
        profile_sha256: user_service::infrastructure::diagnostic_budget::profile_sha256_for(
            &profile.profile,
        ),
        limits: profile.max_limits,
        expires_at: chrono::DateTime::from_timestamp(
            (Utc::now() + Duration::hours(1)).timestamp(),
            0,
        )
        .unwrap(),
    };
    let attempt = Attempt {
        attempt_id: Uuid::new_v4(),
        operation: "embedding".into(),
        output_limit: 0,
    };
    repo.provision(&registration).await.unwrap();
    repo.reserve(&registration, &attempt).await.unwrap();
    repo.settle(
        &registration,
        attempt.attempt_id,
        &Settlement {
            model: "text-embedding-3-small".into(),
            input_tokens: 7,
            output_tokens: 0,
            cached_input_tokens: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        repo.read(&registration).await.unwrap().charged,
        Amount {
            attempts: 1,
            tokens: 7,
            cost_micro_cny: 7,
        }
    );
}

#[derive(sqlx::FromRow)]
struct ReceiptTotals {
    count: i64,
    ordinals: i64,
}

#[tokio::test]
async fn parallel_reservations_are_atomic_and_receipts_are_bounded() {
    let pool = pool().await;
    let repo = PgDiagnosticBudgetRepository::new(pool.clone());
    let mut registration = registration();
    let quote = attempt().quote().unwrap();
    registration.limits = Amount {
        attempts: 4,
        tokens: quote.tokens * 4,
        cost_micro_cny: quote.cost_micro_cny * 4,
    };
    repo.provision(&registration).await.unwrap();
    let attempts: Vec<_> = (0..32).map(|_| attempt()).collect();
    let results = join_all(
        attempts
            .iter()
            .map(|attempt| repo.reserve(&registration, attempt)),
    )
    .await;
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 4);
    assert!(results
        .iter()
        .filter_map(|result| result.as_ref().err())
        .all(|error| *error == BudgetError::Exhausted));
    assert_eq!(
        repo.read(&registration).await.unwrap().charged,
        registration.limits
    );
    let totals = sqlx::query_as::<_, ReceiptTotals>(
        "SELECT count(*) AS count, count(DISTINCT ordinal) AS ordinals FROM diagnostic_llm_attempts WHERE budget_id = $1",
    ).bind(registration.budget_id).fetch_one(&pool).await.unwrap();
    assert_eq!((totals.count, totals.ordinals), (4, 4));
    let winner = attempts
        .iter()
        .zip(results)
        .find(|(_, result)| result.is_ok())
        .unwrap()
        .0;
    assert_eq!(
        repo.reserve(&registration, winner).await,
        Err(BudgetError::Conflict)
    );
}

#[tokio::test]
async fn concurrent_exact_settlements_refund_once() {
    let repo = PgDiagnosticBudgetRepository::new(pool().await);
    let mut registration = registration();
    let attempt = attempt();
    let quote = attempt.quote().unwrap();
    registration.limits = Amount {
        attempts: 2,
        tokens: quote.tokens + 12,
        cost_micro_cny: quote.cost_micro_cny + 64,
    };
    repo.provision(&registration).await.unwrap();
    let duplicates = join_all((0..8).map(|_| repo.reserve(&registration, &attempt))).await;
    assert_eq!(duplicates.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(duplicates
        .iter()
        .filter_map(|result| result.as_ref().err())
        .all(|error| *error == BudgetError::Conflict));
    let second = Attempt {
        attempt_id: Uuid::new_v4(),
        ..attempt.clone()
    };
    assert_eq!(
        repo.reserve(&registration, &second).await,
        Err(BudgetError::Exhausted)
    );
    let usage = usage();
    for result in
        join_all((0..16).map(|_| repo.settle(&registration, attempt.attempt_id, &usage))).await
    {
        result.unwrap();
    }
    let actual = Profile::compiled()
        .usage("setup_connection", 8, &usage)
        .unwrap();
    assert_eq!(repo.read(&registration).await.unwrap().charged, actual);
}

#[tokio::test]
async fn expired_registration_cannot_be_provisioned_or_reserved() {
    let pool = pool().await;
    let repo = PgDiagnosticBudgetRepository::new(pool.clone());
    let registration = registration();
    repo.provision(&registration).await.unwrap();

    let expired = Registration {
        budget_id: Uuid::new_v4(),
        expires_at: registration.expires_at - Duration::hours(2),
        ..registration.clone()
    };
    assert_eq!(repo.provision(&expired).await, Err(BudgetError::Invalid));
    // Load an already expired row without waiting for wall-clock expiry.
    sqlx::query(
        "INSERT INTO diagnostic_llm_budgets (budget_id, contract, profile, profile_sha256,
         max_attempts, max_tokens, max_cost_micro_cny, expires_at)
         SELECT $1, contract, profile, profile_sha256, max_attempts, max_tokens, max_cost_micro_cny, $2
         FROM diagnostic_llm_budgets WHERE budget_id = $3",
    ).bind(expired.budget_id).bind(expired.expires_at).bind(registration.budget_id)
        .execute(&pool).await.unwrap();
    assert_eq!(
        repo.reserve(&expired, &attempt()).await,
        Err(BudgetError::Closed)
    );
    assert_eq!(
        repo.read(&expired).await.unwrap().charged,
        Amount::default()
    );
}

#[derive(sqlx::FromRow)]
struct LockedBudget {
    _budget_id: Uuid,
}

#[tokio::test]
async fn lock_timeout_returns_no_grant_and_never_retries_the_attempt() {
    let pool = pool().await;
    let repo = PgDiagnosticBudgetRepository::new(pool.clone());
    let registration = registration();
    repo.provision(&registration).await.unwrap();
    let attempt = attempt();
    let mut lock = pool.begin().await.unwrap();
    sqlx::query_as::<_, LockedBudget>(
        "SELECT budget_id AS _budget_id FROM diagnostic_llm_budgets WHERE budget_id = $1 FOR UPDATE",
    ).bind(registration.budget_id).fetch_one(&mut *lock).await.unwrap();
    let started = std::time::Instant::now();
    assert_eq!(
        repo.reserve(&registration, &attempt).await,
        Err(BudgetError::Unavailable)
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    lock.rollback().await.unwrap();
    assert_eq!(
        repo.read(&registration).await.unwrap().charged,
        Amount::default()
    );
    let totals = sqlx::query_as::<_, ReceiptTotals>(
        "SELECT count(*) AS count, count(DISTINCT ordinal) AS ordinals FROM diagnostic_llm_attempts WHERE budget_id = $1",
    ).bind(registration.budget_id).fetch_one(&pool).await.unwrap();
    assert_eq!(totals.count, 0);
    // A separate explicit new attempt works; the timed-out operation did not schedule a retry.
    let fresh = Attempt {
        attempt_id: Uuid::new_v4(),
        ..attempt
    };
    let receipt = repo.reserve(&registration, &fresh).await.unwrap();
    assert_eq!(receipt.ordinal, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn reservation_deadline_expires_before_pool_acquisition() {
    use std::{task::Poll, time::Duration};

    let pool = pool_with(
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(30)),
    )
    .await;
    let repo = PgDiagnosticBudgetRepository::new(pool.clone());
    let registration = registration();
    repo.provision(&registration).await.unwrap();
    let held = pool.acquire().await.unwrap();

    let blocked = attempt();
    tokio::time::pause();
    let result = async {
        let reservation = repo.reserve(&registration, &blocked);
        tokio::pin!(reservation);
        if futures::poll!(&mut reservation).is_ready() {
            return Err("held connection must block acquisition");
        }
        tokio::time::advance(Duration::from_millis(3990)).await;
        if futures::poll!(&mut reservation).is_ready() {
            return Err("reservation ended before four seconds");
        }
        tokio::time::advance(Duration::from_millis(20)).await;
        // A manual poll never waits for a missing deadline.
        Ok(futures::poll!(&mut reservation))
    }
    .await;
    tokio::time::resume();
    assert_eq!(
        result,
        Ok(Poll::Ready(Err(BudgetError::Unavailable))),
        "application deadline should report unavailable with the connection still held"
    );
    drop(held);

    let mut ledger = BudgetLedger::default();
    ledger
        .assert_persisted(&pool, &repo, &registration, "blocked acquisition")
        .await;
    let fresh = attempt();
    assert_ne!(fresh.attempt_id, blocked.attempt_id);
    let expected = ledger.reserve(registration.limits, &fresh).unwrap();
    assert_eq!(
        repo.reserve(&registration, &fresh).await,
        Ok(expected),
        "fresh attempt must have ordinal one and the exact quote"
    );
    ledger
        .assert_persisted(&pool, &repo, &registration, "fresh reservation")
        .await;
}

#[tokio::test]
async fn independent_connections_retain_charges_and_missing_registration_is_not_created() {
    let first_pool = pool().await;
    let repo = PgDiagnosticBudgetRepository::new(first_pool.clone());
    let registration = registration();
    let attempt = attempt();
    assert_eq!(repo.read(&registration).await, Err(BudgetError::NotFound));
    assert_eq!(
        repo.reserve(&registration, &attempt).await,
        Err(BudgetError::NotFound)
    );
    repo.provision(&registration).await.unwrap();
    assert_eq!(
        repo.provision(&registration).await,
        Err(BudgetError::Conflict)
    );
    // Drop the returned receipt: caller does not reuse an unobserved successful grant.
    repo.reserve(&registration, &attempt).await.unwrap();
    drop(repo);
    first_pool.close().await;
    let second_pool = pool().await;
    let restarted = PgDiagnosticBudgetRepository::new(second_pool.clone());
    assert_eq!(
        restarted.read(&registration).await.unwrap().charged,
        attempt.quote().unwrap()
    );
    assert_eq!(
        restarted.reserve(&registration, &attempt).await,
        Err(BudgetError::Conflict)
    );
    assert_eq!(
        restarted.provision(&registration).await,
        Err(BudgetError::Conflict)
    );
    let mut mismatch = registration.clone();
    mismatch.limits.attempts -= 1;
    assert_eq!(restarted.read(&mismatch).await, Err(BudgetError::Conflict));
    assert_eq!(
        restarted.reserve(&mismatch, &attempt).await,
        Err(BudgetError::Conflict)
    );
    assert_eq!(restarted.seal(&mismatch).await, Err(BudgetError::Conflict));
    assert_eq!(
        restarted
            .settle(&mismatch, attempt.attempt_id, &usage())
            .await,
        Err(BudgetError::Conflict)
    );
    assert_eq!(
        restarted
            .settle(&registration, Uuid::new_v4(), &usage())
            .await,
        Err(BudgetError::NotFound)
    );

    let missing = Registration {
        budget_id: Uuid::new_v4(),
        ..registration.clone()
    };
    restarted.provision(&missing).await.unwrap();
    // Simulated accidental deletion of an unused registration. Read/bootstrap cannot repair it.
    sqlx::query("DELETE FROM diagnostic_llm_budgets WHERE budget_id = $1")
        .bind(missing.budget_id)
        .execute(&second_pool)
        .await
        .unwrap();
    assert_eq!(restarted.read(&missing).await, Err(BudgetError::NotFound));
    assert_eq!(
        restarted.reserve(&missing, &attempt).await,
        Err(BudgetError::NotFound)
    );
    assert_eq!(restarted.read(&missing).await, Err(BudgetError::NotFound));
}

#[tokio::test]
async fn zero_allowance_and_bad_registration_fail_without_receipts() {
    let repo = PgDiagnosticBudgetRepository::new(pool().await);
    let mut registration = registration();
    registration.limits = Amount::default();
    let wrong_digest = Registration {
        profile_sha256: "a".repeat(64),
        ..registration.clone()
    };
    assert_eq!(
        repo.provision(&wrong_digest).await,
        Err(BudgetError::Invalid)
    );
    repo.provision(&registration).await.unwrap();
    assert_eq!(repo.read(&wrong_digest).await, Err(BudgetError::Invalid));
    assert_eq!(
        repo.reserve(&wrong_digest, &attempt()).await,
        Err(BudgetError::Invalid)
    );
    assert_eq!(repo.seal(&wrong_digest).await, Err(BudgetError::Invalid));
    assert_eq!(
        repo.settle(&wrong_digest, Uuid::new_v4(), &usage()).await,
        Err(BudgetError::Invalid)
    );
    assert_eq!(
        repo.reserve(&registration, &attempt()).await,
        Err(BudgetError::Exhausted)
    );
    assert_eq!(
        repo.read(&registration).await.unwrap().charged,
        Amount::default()
    );
    let invalid = Attempt {
        attempt_id: Uuid::nil(),
        ..attempt()
    };
    assert_eq!(
        repo.reserve(&registration, &invalid).await,
        Err(BudgetError::Invalid)
    );
    registration.budget_id = Uuid::nil();
    assert_eq!(
        repo.provision(&registration).await,
        Err(BudgetError::Invalid)
    );
    registration.budget_id = Uuid::new_v4();
    registration.expires_at += Duration::hours(4);
    assert_eq!(
        repo.provision(&registration).await,
        Err(BudgetError::Invalid)
    );
}

#[tokio::test]
async fn authenticated_http_control_is_strict_scoped_and_durable() {
    use user_service::application::diagnostic_budget::DiagnosticBudgetHandler;
    let repo = Arc::new(PgDiagnosticBudgetRepository::new(pool().await));
    let registration = registration();
    repo.provision(&registration).await.unwrap();
    let handler =
        Arc::new(DiagnosticBudgetHandler::new(registration.clone(), repo.clone()).unwrap());
    let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let router =
        user_service::interface::http::diagnostic_budget::router(Some(handler), token.into());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let root = format!(
        "http://{address}/internal/llm-budget/{}",
        registration.budget_id
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let binding = serde_json::json!({
        "contract": registration.contract, "profile": registration.profile,
        "profile_sha256": registration.profile_sha256, "budget_id": registration.budget_id,
    });
    let attempt_id = Uuid::new_v4();
    let reserve = serde_json::json!({
        "binding": binding, "attempt_id": attempt_id, "provider": "deepseek",
        "model": Profile::compiled().model, "origin": "https://api.deepseek.com",
        "operation": "setup_connection", "output_limit": 8,
    });
    let post = |suffix: &str| {
        client
            .post(format!("{root}/{suffix}"))
            .header("X-Internal-Service-Token", token)
            .header("X-LLM-Budget-Contract", &registration.contract)
    };
    for supplied in [None, Some("wrong")] {
        let mut request = client
            .post(format!("{root}/reserve"))
            .header("X-LLM-Budget-Contract", &registration.contract)
            .json(&reserve);
        if let Some(token) = supplied {
            request = request.header("X-Internal-Service-Token", token);
        }
        assert_eq!(request.send().await.unwrap().status(), 401);
    }
    for (key, value) in [
        ("provider", serde_json::json!("other")),
        ("model", serde_json::json!("other")),
        ("origin", serde_json::json!("http://api.deepseek.com")),
        ("operation", serde_json::json!("embedding")),
        ("output_limit", serde_json::json!(9)),
        ("extra", serde_json::json!("PRIVATE_SENTINEL")),
    ] {
        let mut invalid = reserve.clone();
        invalid[key] = value;
        let response = post("reserve").json(&invalid).send().await.unwrap();
        assert_eq!(response.status(), 400);
        let text = response.text().await.unwrap();
        assert!(text.len() <= 4096 && !text.contains("PRIVATE_SENTINEL"));
    }
    for field in ["contract", "profile", "profile_sha256"] {
        let mut invalid = reserve.clone();
        invalid["binding"][field] = serde_json::json!("wrong");
        assert_eq!(
            post("reserve")
                .json(&invalid)
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
    }
    let mut wrong_scope = reserve.clone();
    wrong_scope["binding"]["budget_id"] = serde_json::json!(Uuid::new_v4());
    assert_eq!(
        post("reserve")
            .json(&wrong_scope)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    for raw in [
        serde_json::to_string(&reserve).unwrap().replacen(
            "\"output_limit\":8",
            "\"output_limit\":8,\"output_limit\":8",
            1,
        ),
        " ".repeat(4097),
        serde_json::to_string(&reserve).unwrap().replace(
            &attempt_id.to_string(),
            "00000000-0000-4000-0000-000000000001",
        ),
    ] {
        assert_eq!(
            post("reserve")
                .header("Content-Type", "application/json")
                .body(raw)
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
    }
    assert_eq!(
        client
            .post(format!("{root}/reserve"))
            .header("X-Internal-Service-Token", token)
            .json(&reserve)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(
        repo.read(&registration).await.unwrap().charged,
        Amount::default()
    );

    let response = post("reserve").json(&reserve).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let receipt: serde_json::Value = response.json().await.unwrap();
    assert_eq!(receipt["binding"], binding);
    assert_eq!(receipt["attempt_id"], attempt_id.to_string());
    assert_eq!(receipt["reservation"]["tokens"], 1048584);
    assert_eq!(
        post("reserve")
            .json(&reserve)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    let mut wrong_seal = binding.clone();
    wrong_seal["budget_id"] = serde_json::json!(Uuid::new_v4());
    assert_eq!(
        post("seal")
            .json(&serde_json::json!({"binding": wrong_seal}))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    assert!(!repo.read(&registration).await.unwrap().sealed);
    let seal_body = serde_json::json!({"binding": binding});
    assert_eq!(
        post("seal").json(&seal_body).send().await.unwrap().status(),
        200
    );
    let mut fresh = reserve.clone();
    fresh["attempt_id"] = serde_json::json!(Uuid::new_v4());
    assert_eq!(
        post("reserve").json(&fresh).send().await.unwrap().status(),
        410
    );
    let settlement = serde_json::json!({"binding": binding, "attempt_id": attempt_id,
        "usage": {"model": Profile::compiled().model, "input_tokens":10, "output_tokens":2, "cached_input_tokens":null}});
    for _ in 0..2 {
        let response = post("settle").json(&settlement).send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.json::<serde_json::Value>().await.unwrap(),
            settlement
        );
    }
    let mut conflict = settlement.clone();
    conflict["usage"]["cached_input_tokens"] = serde_json::json!(0);
    assert_eq!(
        post("settle")
            .json(&conflict)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    conflict["attempt_id"] = serde_json::json!(Uuid::new_v4());
    assert_eq!(
        post("settle")
            .json(&conflict)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let response = client
        .get(&root)
        .header("X-Internal-Service-Token", token)
        .header("X-LLM-Budget-Contract", &registration.contract)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let snapshot: serde_json::Value = response.json().await.unwrap();
    assert_eq!(snapshot["binding"], binding);
    assert_eq!(
        snapshot["charged"],
        serde_json::json!({"attempts":1,"tokens":12,"cost_micro_cny":64})
    );
    assert_eq!(snapshot["sealed"], true);
    server.abort();
    let _ = server.await;
}
