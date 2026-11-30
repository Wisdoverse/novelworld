-- Local embedding is priced at zero by Diagnostic profiles v3 and v4, so a
-- reservation may cost zero micro-CNY. Every reservation still consumes one
-- attempt and its reserved tokens; no other ledger constraint changes.
-- ADD CONSTRAINT scans the existing rows under ACCESS EXCLUSIVE. The scan is
-- bounded by the size of this Diagnostic table, and lock_timeout stops the
-- migration instead of queueing behind live budget writers.
-- Rollback boundary: once a zero-cost receipt exists, a migration bundle with
-- the old positive lower bound cannot replay. Recovery is forward only.
BEGIN;
SELECT pg_catalog.set_config('search_path', 'pg_catalog', true);
SELECT pg_catalog.set_config('statement_timeout', '30s', true);
SELECT pg_catalog.set_config('lock_timeout', '5s', true);
ALTER TABLE public.diagnostic_llm_attempts
    DROP CONSTRAINT IF EXISTS diagnostic_llm_attempts_reservation_cost_micro_cny_check,
    ADD CONSTRAINT diagnostic_llm_attempts_reservation_cost_micro_cny_check
        CHECK (reservation_cost_micro_cny BETWEEN 0 AND 4292608);
COMMIT;
