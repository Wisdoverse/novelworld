-- A stored choice transition must contain every required key, and a ready
-- game-rule template must store object content. The old checks compared
-- jsonb_typeof() of a value that can be SQL NULL: a missing JSON key, a
-- missing rendered narrative, or SQL NULL content made the check UNKNOWN and
-- PostgreSQL stored the row. Add explicit presence and non-NULL predicates;
-- every other predicate is unchanged.
-- Migration 0012 installs the same strict choice checks on replay. Migration
-- 0020 creates the template table with IF NOT EXISTS, so replaying it never
-- reinstalls the weaker template check.
-- Existing rows: each preflight aborts the whole migration, unchanged, when any
-- row would violate the new checks. It never deletes, repairs, or prints a row.
-- An operator investigates; see DEPLOY.md.
-- Lock: both tables are held in ACCESS EXCLUSIVE mode, always in this order,
-- for the preflights and the constraint scans. lock_timeout stops the migration
-- instead of queueing behind live writers.
-- Rollback boundary: an older Narrative reports unready against these checks.
BEGIN;
SELECT pg_catalog.set_config('search_path', 'pg_catalog', true);
SELECT pg_catalog.set_config('statement_timeout', '30s', true);
SELECT pg_catalog.set_config('lock_timeout', '5s', true);
LOCK TABLE public.user_choices IN ACCESS EXCLUSIVE MODE;
LOCK TABLE public.novel_game_rule_templates IN ACCESS EXCLUSIVE MODE;

-- Cast only the selected text result, never a constant error inside a CASE arm.
SELECT (CASE WHEN EXISTS (
    SELECT 1
    FROM public.user_choices AS choice
    WHERE (pg_catalog.jsonb_typeof(choice.transition) = 'object'
           AND choice.transition @> '{"schema_version": 1}'::jsonb
           AND choice.transition ? 'prompt_version'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'prompt_version') = 'string'
           AND choice.transition ? 'canon_model_version'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'canon_model_version') = 'number'
           AND choice.transition ? 'canonical_checkpoint_chapter'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'canonical_checkpoint_chapter') = 'number'
           AND choice.transition ? 'rendered_narrative'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'rendered_narrative') = 'string'
           AND choice.transition ? 'events'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'events') = 'array'
           AND choice.transition ? 'relationship_changes'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'relationship_changes') = 'array'
           AND choice.transition ? 'location_changes'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'location_changes') = 'array'
           AND choice.transition ? 'thread_changes'
           AND pg_catalog.jsonb_typeof(choice.transition -> 'thread_changes') = 'array'
           AND (choice.transition ->> 'rendered_narrative') IS NOT NULL
           AND choice.transition ->> 'rendered_narrative' = choice.consequence) IS NOT TRUE
) THEN 'cannot tighten choice transition checks: an existing choice violates required values'
  ELSE '1' END)::pg_catalog.int4;

SELECT (CASE WHEN EXISTS (
    SELECT 1
    FROM public.novel_game_rule_templates AS rule_template
    WHERE ((rule_template.status = 'generating' AND rule_template.lease_expires_at IS NOT NULL
            AND rule_template.content IS NULL AND rule_template.failure_code IS NULL
            AND rule_template.completed_at IS NULL)
           OR (rule_template.status = 'ready' AND rule_template.lease_expires_at IS NULL
            AND rule_template.content IS NOT NULL
            AND pg_catalog.jsonb_typeof(rule_template.content) = 'object'
            AND rule_template.failure_code IS NULL
            AND rule_template.completed_at IS NOT NULL)
           OR (rule_template.status = 'failed' AND rule_template.lease_expires_at IS NULL
            AND rule_template.content IS NULL AND rule_template.failure_code IS NOT NULL
            AND rule_template.failure_code <> '' AND rule_template.completed_at IS NULL)) IS NOT TRUE
) THEN 'cannot tighten game rule template state: an existing template violates the state contract'
  ELSE '1' END)::pg_catalog.int4;

ALTER TABLE public.user_choices
    DROP CONSTRAINT IF EXISTS user_choices_transition_check,
    DROP CONSTRAINT IF EXISTS user_choices_transition_projection_check,
    ADD CONSTRAINT user_choices_transition_check CHECK (
        jsonb_typeof(transition) = 'object'
        AND transition @> '{"schema_version": 1}'::jsonb
        AND transition ? 'prompt_version'
        AND jsonb_typeof(transition -> 'prompt_version') = 'string'
        AND transition ? 'canon_model_version'
        AND jsonb_typeof(transition -> 'canon_model_version') = 'number'
        AND transition ? 'canonical_checkpoint_chapter'
        AND jsonb_typeof(transition -> 'canonical_checkpoint_chapter') = 'number'
        AND transition ? 'rendered_narrative'
        AND jsonb_typeof(transition -> 'rendered_narrative') = 'string'
        AND transition ? 'events'
        AND jsonb_typeof(transition -> 'events') = 'array'
        AND transition ? 'relationship_changes'
        AND jsonb_typeof(transition -> 'relationship_changes') = 'array'
        AND transition ? 'location_changes'
        AND jsonb_typeof(transition -> 'location_changes') = 'array'
        AND transition ? 'thread_changes'
        AND jsonb_typeof(transition -> 'thread_changes') = 'array'
    ),
    ADD CONSTRAINT user_choices_transition_projection_check CHECK (
        (transition ->> 'rendered_narrative') IS NOT NULL
        AND transition ->> 'rendered_narrative' = consequence
    );

ALTER TABLE public.novel_game_rule_templates
    DROP CONSTRAINT IF EXISTS novel_game_rule_templates_state_check,
    ADD CONSTRAINT novel_game_rule_templates_state_check CHECK (
        (status = 'generating' AND lease_expires_at IS NOT NULL
            AND content IS NULL AND failure_code IS NULL AND completed_at IS NULL)
        OR (status = 'ready' AND lease_expires_at IS NULL
            AND content IS NOT NULL
            AND jsonb_typeof(content) = 'object' AND failure_code IS NULL
            AND completed_at IS NOT NULL)
        OR (status = 'failed' AND lease_expires_at IS NULL
            AND content IS NULL AND failure_code IS NOT NULL
            AND failure_code <> '' AND completed_at IS NULL)
    );
COMMIT;
