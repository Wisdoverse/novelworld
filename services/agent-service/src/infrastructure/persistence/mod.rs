pub mod account_export;
pub mod pg_chat_repo;
pub mod pg_memory_repo;
mod pg_summary_repo;

use crate::domain::ports::ReadinessProbe;
use async_trait::async_trait;
use sqlx::PgPool;
use std::time::Duration;

pub struct PgReadinessProbe {
    pool: PgPool,
}

impl PgReadinessProbe {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ReadinessProbe for PgReadinessProbe {
    async fn is_ready(&self) -> bool {
        matches!(
            tokio::time::timeout(
                Duration::from_secs(2),
                sqlx::query_as::<
                    _,
                    (
                        Option<uuid::Uuid>,
                        Option<uuid::Uuid>,
                        Option<serde_json::Value>,
                        bool,
                        bool,
                        bool,
                    ),
                >(
                    r#"
                    SELECT
                        (SELECT id FROM public.chat_turns LIMIT 1),
                        (SELECT turn_id FROM public.chat_messages LIMIT 1),
                        (SELECT jsonb_build_array(summary_sequence, summary_state,
                            summary_memory_id, summary_claim_attempt, summary_lease_expires_at,
                            summary_next_attempt_at, summary_failure_code)
                         FROM public.chat_turns LIMIT 1),
                        (SELECT pg_catalog.bool_and(EXISTS (
                            SELECT 1
                            FROM pg_catalog.pg_attribute AS attribute
                            LEFT JOIN pg_catalog.pg_attrdef AS default_definition
                              ON default_definition.adrelid = attribute.attrelid
                             AND default_definition.adnum = attribute.attnum
                            WHERE attribute.attrelid = expected.relation
                              AND attribute.attname = expected.column_name
                              AND attribute.attnum > 0
                              AND NOT attribute.attisdropped
                              AND attribute.atttypid = expected.column_type
                              AND attribute.atttypmod = -1
                              AND NOT attribute.attnotnull
                              AND default_definition.oid IS NULL
                        ))
                         FROM (VALUES
                             ('public.chat_turns'::pg_catalog.regclass,
                              'world_revision'::pg_catalog.name,
                              'pg_catalog.bytea'::pg_catalog.regtype),
                             ('public.chat_turns'::pg_catalog.regclass,
                              'persona_source_chapter_high_water'::pg_catalog.name,
                              'pg_catalog.int4'::pg_catalog.regtype),
                             ('public.character_memories'::pg_catalog.regclass,
                              'persona_source_chapter_high_water'::pg_catalog.name,
                              'pg_catalog.int4'::pg_catalog.regtype)
                         ) AS expected(relation, column_name, column_type)),
                        (SELECT pg_catalog.bool_and(EXISTS (
                            SELECT 1
                            FROM pg_catalog.pg_constraint AS constraint_definition
                            WHERE constraint_definition.conrelid = expected.relation
                              AND constraint_definition.conname = expected.constraint_name
                              AND constraint_definition.contype::pg_catalog.text = 'c'
                              AND constraint_definition.convalidated
                              AND pg_catalog.pg_get_constraintdef(
                                      constraint_definition.oid, FALSE
                                  ) = expected.definition
                        ))
                         FROM (VALUES
                             ('public.chat_turns'::pg_catalog.regclass,
                              'chat_turns_world_revision_check'::pg_catalog.name,
                              'CHECK (((world_revision IS NULL) OR (octet_length(world_revision) = 32)))'::pg_catalog.text),
                             ('public.chat_turns'::pg_catalog.regclass,
                              'chat_turns_world_revision_state_check'::pg_catalog.name,
                              'CHECK ((((status)::text <> ''in_progress''::text) OR (world_revision IS NOT NULL)))'),
                             ('public.chat_turns'::pg_catalog.regclass,
                              'chat_turns_persona_source_chapter_high_water_check'::pg_catalog.name,
                              'CHECK (((persona_source_chapter_high_water IS NULL) OR ((persona_source_chapter_high_water >= 1) AND (persona_source_chapter_high_water <= chapter_context))))'),
                             ('public.character_memories'::pg_catalog.regclass,
                              'character_memories_persona_source_chapter_high_water_check'::pg_catalog.name,
                              'CHECK (((persona_source_chapter_high_water IS NULL) OR ((((layer)::text = ''mid''::text) OR ((layer)::text = ''long''::text)) AND (chapter_number IS NOT NULL) AND (persona_source_chapter_high_water >= 1) AND (persona_source_chapter_high_water <= chapter_number))))')
                         ) AS expected(relation, constraint_name, definition)),
                        (SELECT pg_catalog.bool_and(EXISTS (
                            SELECT 1
                            FROM pg_catalog.pg_index AS index_definition
                            JOIN pg_catalog.pg_class AS index_relation
                              ON index_relation.oid = index_definition.indexrelid
                            JOIN pg_catalog.pg_am AS access_method
                              ON access_method.oid = index_relation.relam
                            WHERE index_relation.relnamespace =
                                      'public'::pg_catalog.regnamespace
                              AND index_relation.relname = expected.index_name
                              AND index_definition.indrelid = expected.relation
                              AND index_definition.indisunique
                              AND index_definition.indisvalid
                              AND index_definition.indisready
                              AND index_definition.indnkeyatts = expected.key_count
                              AND index_definition.indnatts = expected.key_count
                              AND access_method.amname = 'btree'
                              AND pg_catalog.pg_get_indexdef(
                                      index_definition.indexrelid, 1, TRUE
                                  ) = expected.first_key
                              AND pg_catalog.pg_get_indexdef(
                                      index_definition.indexrelid, 2, TRUE
                                  ) = expected.second_key
                              AND (expected.third_key IS NULL OR pg_catalog.pg_get_indexdef(
                                      index_definition.indexrelid, 3, TRUE
                                  ) = expected.third_key)
                              AND pg_catalog.pg_get_expr(
                                      index_definition.indpred,
                                      index_definition.indrelid
                                  ) = expected.predicate
                        ))
                         FROM (VALUES
                             ('public.chat_turns'::pg_catalog.regclass,
                              'idx_chat_turns_one_in_progress'::pg_catalog.name,
                              3, 'user_id'::pg_catalog.text, 'character_id'::pg_catalog.text,
                              'novel_id'::pg_catalog.text, '((status)::text = ''in_progress''::text)'::pg_catalog.text),
                             ('public.chat_messages'::pg_catalog.regclass,
                              'idx_chat_messages_turn_role_unique'::pg_catalog.name,
                              2, 'turn_id', 'role', NULL, '(turn_id IS NOT NULL)')
                         ) AS expected(relation, index_name, key_count,
                                       first_key, second_key, third_key, predicate))
                    "#,
                )
                .fetch_one(&self.pool),
            )
            .await,
            Ok(Ok((
                _, _, _, true, true, true
            )))
        )
    }
}
