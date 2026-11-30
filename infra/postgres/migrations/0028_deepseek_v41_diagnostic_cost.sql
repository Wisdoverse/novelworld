BEGIN;
SELECT pg_catalog.set_config('search_path', 'pg_catalog', true);
SELECT pg_catalog.set_config('statement_timeout', '30s', true);
SELECT pg_catalog.set_config('lock_timeout', '5s', true);
-- The lower bound is zero, as in 0037: every migration replays, and a stored
-- zero-cost local-embedding receipt must not fail this earlier step.
ALTER TABLE public.diagnostic_llm_attempts
    DROP CONSTRAINT IF EXISTS diagnostic_llm_attempts_reservation_cost_micro_cny_check,
    ADD CONSTRAINT diagnostic_llm_attempts_reservation_cost_micro_cny_check
        CHECK (reservation_cost_micro_cny BETWEEN 0 AND 4292608);
COMMIT;
