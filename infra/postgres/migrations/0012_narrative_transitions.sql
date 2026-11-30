-- Every replay reinstalls the choice checks, so they match migration 0039: a
-- stored transition must contain every required key, and its rendered
-- narrative must be present.
-- The preflight runs before the backfills. A stored transition that violates
-- the strict checks aborts the whole migration, unchanged, instead of being
-- repaired; rows without a transition still receive the legacy backfill. It
-- never deletes, repairs, or prints a row. See DEPLOY.md.
BEGIN;
SELECT pg_catalog.set_config('search_path', 'pg_catalog', true);
SELECT pg_catalog.set_config('statement_timeout', '30s', true);
SELECT pg_catalog.set_config('lock_timeout', '5s', true);
LOCK TABLE public.user_choices IN ACCESS EXCLUSIVE MODE;

ALTER TABLE public.user_choices
    ADD COLUMN IF NOT EXISTS transition JSONB;

-- Cast only the selected text result, never a constant error inside a CASE arm.
SELECT (CASE WHEN EXISTS (
    SELECT 1
    FROM public.user_choices AS choice
    WHERE choice.transition IS NOT NULL
      AND (pg_catalog.jsonb_typeof(choice.transition) = 'object'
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

UPDATE public.user_choices
SET consequence = '历史选择已提交'
WHERE consequence IS NULL OR consequence = '';

UPDATE public.user_choices
SET transition = pg_catalog.jsonb_build_object(
    'schema_version', 1,
    'prompt_version', 'legacy-prose-v1',
    'canon_model_version', COALESCE((
        SELECT pg_catalog.max(model_version)
        FROM public.canon_story_models
        WHERE novel_id = user_choices.novel_id
    ), 0),
    'canonical_checkpoint_chapter', chapter_number,
    'rendered_narrative', consequence,
    'events', pg_catalog.jsonb_build_array(pg_catalog.jsonb_build_object(
        'summary', '历史选择已提交',
        'actor_character_ids', '[]'::jsonb,
        'location_id', NULL
    )),
    'relationship_changes', '[]'::jsonb,
    'location_changes', '[]'::jsonb,
    'thread_changes', '[]'::jsonb
)
WHERE transition IS NULL;

UPDATE public.user_choices
SET transition = transition || pg_catalog.jsonb_build_object(
    'canon_model_version', COALESCE((
        SELECT pg_catalog.max(model_version)
        FROM public.canon_story_models
        WHERE novel_id = user_choices.novel_id
    ), 0),
    'canonical_checkpoint_chapter', chapter_number
)
WHERE NOT transition ? 'canon_model_version'
   OR NOT transition ? 'canonical_checkpoint_chapter';

ALTER TABLE public.user_choices
    ALTER COLUMN consequence SET NOT NULL,
    ALTER COLUMN transition SET NOT NULL;

ALTER TABLE public.user_choices
    DROP CONSTRAINT IF EXISTS user_choices_consequence_check,
    DROP CONSTRAINT IF EXISTS user_choices_transition_check,
    DROP CONSTRAINT IF EXISTS user_choices_transition_projection_check,
    ADD CONSTRAINT user_choices_consequence_check CHECK (consequence <> ''),
    ADD CONSTRAINT user_choices_transition_check CHECK (
        pg_catalog.jsonb_typeof(transition) = 'object'
        AND transition @> '{"schema_version": 1}'::jsonb
        AND transition ? 'prompt_version'
        AND pg_catalog.jsonb_typeof(transition -> 'prompt_version') = 'string'
        AND transition ? 'canon_model_version'
        AND pg_catalog.jsonb_typeof(transition -> 'canon_model_version') = 'number'
        AND transition ? 'canonical_checkpoint_chapter'
        AND pg_catalog.jsonb_typeof(transition -> 'canonical_checkpoint_chapter') = 'number'
        AND transition ? 'rendered_narrative'
        AND pg_catalog.jsonb_typeof(transition -> 'rendered_narrative') = 'string'
        AND transition ? 'events'
        AND pg_catalog.jsonb_typeof(transition -> 'events') = 'array'
        AND transition ? 'relationship_changes'
        AND pg_catalog.jsonb_typeof(transition -> 'relationship_changes') = 'array'
        AND transition ? 'location_changes'
        AND pg_catalog.jsonb_typeof(transition -> 'location_changes') = 'array'
        AND transition ? 'thread_changes'
        AND pg_catalog.jsonb_typeof(transition -> 'thread_changes') = 'array'
    ),
    ADD CONSTRAINT user_choices_transition_projection_check CHECK (
        (transition ->> 'rendered_narrative') IS NOT NULL
        AND transition ->> 'rendered_narrative' = consequence
    );
COMMIT;
