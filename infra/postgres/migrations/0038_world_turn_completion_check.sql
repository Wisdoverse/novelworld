-- A completed world turn must store an object transition and an object result.
-- The old completed branch compared jsonb_typeof() of two nullable columns, so
-- a SQL NULL made the check UNKNOWN and PostgreSQL stored the row. Add explicit
-- non-NULL predicates to that branch only; every other branch is unchanged.
-- Migration 0013 creates world_turns with IF NOT EXISTS, so replaying it never
-- reinstalls the weaker check.
-- Existing rows: the preflight aborts the whole migration, unchanged, when any
-- completed row would violate the new check. It never deletes, repairs, or
-- prints a row. An operator investigates; see DEPLOY.md.
-- Lock: world_turns is held in ACCESS EXCLUSIVE mode for the preflight and the
-- constraint scan. lock_timeout stops the migration instead of queueing behind
-- live writers.
-- Rollback boundary: an older Narrative reports unready against this check.
BEGIN;
SELECT pg_catalog.set_config('search_path', 'pg_catalog', true);
SELECT pg_catalog.set_config('statement_timeout', '30s', true);
SELECT pg_catalog.set_config('lock_timeout', '5s', true);
LOCK TABLE public.world_turns IN ACCESS EXCLUSIVE MODE;

-- Cast only the selected text result, never a constant error inside a CASE arm.
SELECT (CASE WHEN EXISTS (
    SELECT 1
    FROM public.world_turns AS turn
    WHERE turn.status = 'completed'
      AND (pg_catalog.jsonb_typeof(turn.transition) = 'object'
           AND pg_catalog.jsonb_typeof(turn.result) = 'object') IS NOT TRUE
) THEN 'cannot tighten world turn completion: a completed world turn lacks an object transition or result'
  ELSE '1' END)::pg_catalog.int4;

ALTER TABLE public.world_turns
    DROP CONSTRAINT IF EXISTS world_turns_state_check,
    ADD CONSTRAINT world_turns_state_check CHECK (
        (
            status = 'in_progress'
            AND lease_expires_at IS NOT NULL
            AND transition IS NULL
            AND result IS NULL
            AND failure_code IS NULL
            AND completed_at IS NULL
        )
        OR (
            status = 'completed'
            AND lease_expires_at IS NULL
            AND transition IS NOT NULL
            AND result IS NOT NULL
            AND jsonb_typeof(transition) = 'object'
            AND jsonb_typeof(result) = 'object'
            AND failure_code IS NULL
            AND completed_at IS NOT NULL
        )
        OR (
            status = 'failed'
            AND lease_expires_at IS NULL
            AND transition IS NULL
            AND result IS NULL
            AND failure_code IS NOT NULL
            AND failure_code <> ''
            AND completed_at IS NULL
        )
    );
COMMIT;
