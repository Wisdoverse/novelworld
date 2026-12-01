-- Supply the completed journal's turn order without changing its read contract.
BEGIN;
SELECT pg_catalog.set_config('search_path', 'pg_catalog', true);
SELECT pg_catalog.set_config('statement_timeout', '30s', true);
SELECT pg_catalog.set_config('lock_timeout', '5s', true);
CREATE INDEX IF NOT EXISTS idx_world_turns_journal_turn_number
    ON public.world_turns(user_id, novel_id, expected_turn_number DESC)
    WHERE status = 'completed';
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_catalog.pg_index AS index_definition
        WHERE index_definition.indexrelid =
            pg_catalog.to_regclass('public.idx_world_turns_journal_turn_number')
          AND index_definition.indrelid = 'public.world_turns'::pg_catalog.regclass
          AND index_definition.indisvalid
          AND index_definition.indisready
          AND index_definition.indislive
          AND pg_catalog.pg_get_indexdef(index_definition.indexrelid) =
            'CREATE INDEX idx_world_turns_journal_turn_number ON public.world_turns USING btree (user_id, novel_id, expected_turn_number DESC) WHERE ((status)::text = ''completed''::text)'
    ) THEN
        RAISE EXCEPTION 'world turn journal index has the wrong definition or is invalid';
    END IF;
END
$$;
COMMIT;
