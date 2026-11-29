# ADR 0015: Character chat from a readable chapter

- Status: Accepted implementation contract
- Date: 2026-11-29
- Owners: Novel, Agent, and frontend maintainers
- Related: [Issue #692](https://github.com/Wisdoverse/novelworld/issues/692)

## Context

The reader could open a character conversation midway through a novel. Agent
required a whole-book persona and summary. Sending either before its source
chapter could reveal later events.

## Decision

Use the existing character reads. Novel verifies the reader's shelf, Ready
novel, self identity, saved chapter and the canonical name in its first
appearance chapter. With `?chapter_chat=true`, the list includes the
eligible chapter. The detail read also returns the matching passage,
limited to 1,200 Unicode scalar values. Existing callers keep the original
four-field partial response.

Agent validates the passage and its chapter before a new turn. It sends the
name, quoted passage, reader context, visible recent conversation and
message to the configured provider. The full-book path retains its richer
persona and memory. The server owns progress and the Narrative revision.

The browser includes its displayed chapter and adopted character ID, if any,
in sends and history reads. Agent checks both against Novel. A stale tab
receives a context-change error before it can start a turn or read a reply.

A failed turn keeps its original chapter, identity and source mode. The
reader can return to that chapter and retry the same key. A completed reply
can replay at a later visible chapter under the same identity. A rewind hides
later messages. Agent checks the saved boundary before committing a reply.
For excerpt turns and requests with a reading precondition, it holds stream
text until the messages commit and the final reading check succeeds.

## Consequences and rollout

Deploy Novel and Agent before the browser enables early chat. Roll the
browser back first if the services need to revert. With the new Agent, an
old browser retains full-book chat and its original visible history. Reading
or replaying an excerpt turn requires the new precondition. The previous
Agent rejects the new fields. After an Agent rollback, its history query
filters by saved chapter and identity but cannot distinguish excerpt turns.
An old Novel cannot supply chapter evidence. Chapter-based chat uses the existing message,
export and deletion paths. It needs no backfill or database migration.
Return to matching services to resume an interrupted chapter-based chat.

Source excerpts avoid a second extraction pass and a new store. They give
the model limited material for character voice. The owner's final read and
the Agent commit are separate transactions. Representative model quality
and cross-service linearizability remain outside this evidence.

## Evidence

[Issue #692](https://github.com/Wisdoverse/novelworld/issues/692) tracks the
source, PostgreSQL/HTTP, streaming, browser and deployment checks.
