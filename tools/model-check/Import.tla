------------------------------ MODULE Import ------------------------------
EXTENDS Naturals

MaxClaims == 3

VARIABLES stage, job, novel, attempt, lease, acknowledged,
          staleWrite, exhaustedFrom, observedLiveFinal, renewedLiveFinal,
          reclaimedExpired

vars == <<stage, job, novel, attempt, lease, acknowledged, staleWrite,
          exhaustedFrom, observedLiveFinal, renewedLiveFinal, reclaimedExpired>>

Init ==
    /\ stage \in {"source", "chapters"}
    /\ job = "pending"
    /\ novel = "pending"
    /\ attempt = 0
    /\ lease = "none"
    /\ acknowledged = FALSE
    /\ staleWrite = FALSE
    /\ exhaustedFrom = "none"
    /\ observedLiveFinal = FALSE
    /\ renewedLiveFinal = FALSE
    /\ reclaimedExpired = FALSE

Claim ==
    /\ attempt < MaxClaims
    /\ job \in {"pending", "failed"} \/ (job = "in_progress" /\ lease = "expired")
    /\ attempt' = attempt + 1
    /\ job' = "in_progress"
    /\ novel' = "parsing"
    /\ lease' = "live"
    /\ reclaimedExpired' = (reclaimedExpired \/ lease = "expired")
    /\ UNCHANGED <<stage, acknowledged, staleWrite, exhaustedFrom,
                   observedLiveFinal, renewedLiveFinal>>

Expire ==
    /\ job = "in_progress"
    /\ lease = "live"
    /\ lease' = "expired"
    /\ UNCHANGED <<stage, job, novel, attempt, acknowledged, staleWrite,
                   exhaustedFrom, observedLiveFinal, renewedLiveFinal, reclaimedExpired>>

\* Expiry permits takeover. Before takeover, the current token can still renew or write.
CurrentOwner(token) == job = "in_progress" /\ token = attempt

Renew(token) ==
    /\ CurrentOwner(token)
    /\ lease' = "live"
    /\ staleWrite' = (staleWrite \/ token # attempt)
    /\ renewedLiveFinal' = (renewedLiveFinal \/ (observedLiveFinal /\ lease = "live"))
    /\ UNCHANGED <<stage, job, novel, attempt, acknowledged, exhaustedFrom,
                   observedLiveFinal, reclaimedExpired>>

Advance(token) ==
    /\ CurrentOwner(token)
    /\ stage \in {"source", "chapters"}
    /\ stage' = IF stage = "source" THEN "chapters" ELSE "enriched"
    /\ lease' = IF stage' = "enriched" THEN "live" ELSE lease
    /\ staleWrite' = (staleWrite \/ token # attempt)
    /\ UNCHANGED <<job, novel, attempt, acknowledged, exhaustedFrom,
                   observedLiveFinal, renewedLiveFinal, reclaimedExpired>>

Fail(token) ==
    /\ CurrentOwner(token)
    /\ job' = "failed"
    /\ novel' = "error"
    /\ lease' = "none"
    /\ staleWrite' = (staleWrite \/ token # attempt)
    /\ UNCHANGED <<stage, attempt, acknowledged, exhaustedFrom,
                   observedLiveFinal, renewedLiveFinal, reclaimedExpired>>

Publish(token) ==
    /\ CurrentOwner(token)
    /\ stage = "enriched"
    /\ stage' = "completed"
    /\ job' = "completed"
    /\ novel' = "ready"
    /\ lease' = "none"
    /\ staleWrite' = (staleWrite \/ token # attempt)
    /\ UNCHANGED <<attempt, acknowledged, exhaustedFrom, observedLiveFinal,
                   renewedLiveFinal, reclaimedExpired>>

Acknowledge ==
    /\ job = "completed"
    /\ acknowledged' = TRUE
    /\ UNCHANGED <<stage, job, novel, attempt, lease, staleWrite, exhaustedFrom,
                   observedLiveFinal, renewedLiveFinal, reclaimedExpired>>

\* A missed competing claim changes only the observation in this bounded model.
ObserveLiveFinal ==
    /\ attempt = MaxClaims
    /\ job = "in_progress"
    /\ lease = "live"
    /\ observedLiveFinal' = TRUE
    /\ UNCHANGED <<stage, job, novel, attempt, lease, acknowledged, staleWrite,
                   exhaustedFrom, renewedLiveFinal, reclaimedExpired>>

FinalLeaseExhaustion == lease = "expired"

Exhaust ==
    /\ attempt = MaxClaims
    /\ job = "failed" \/ (job = "in_progress" /\ FinalLeaseExhaustion)
    /\ job' = "budget_exhausted"
    /\ novel' = "error"
    /\ lease' = "none"
    /\ exhaustedFrom' = IF job = "failed" THEN "failed" ELSE lease
    /\ UNCHANGED <<stage, attempt, acknowledged, staleWrite, observedLiveFinal,
                   renewedLiveFinal, reclaimedExpired>>

Next ==
    \/ Claim \/ Expire \/ Acknowledge \/ ObserveLiveFinal \/ Exhaust
    \/ \E token \in 1..attempt : Renew(token) \/ Advance(token) \/ Fail(token) \/ Publish(token)

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ stage \in {"source", "chapters", "enriched", "completed"}
    /\ job \in {"pending", "in_progress", "failed", "budget_exhausted", "completed"}
    /\ novel \in {"pending", "parsing", "error", "ready"}
    /\ attempt \in Nat
    /\ lease \in {"none", "live", "expired"}
    /\ exhaustedFrom \in {"none", "failed", "live", "expired"}
    /\ acknowledged \in BOOLEAN
    /\ staleWrite \in BOOLEAN
    /\ observedLiveFinal \in BOOLEAN
    /\ renewedLiveFinal \in BOOLEAN
    /\ reclaimedExpired \in BOOLEAN

ClaimCap == attempt <= MaxClaims
OwnerFence == ~staleWrite
LiveFinalLeasePreserved == exhaustedFrom # "live"

AtomicPublication ==
    /\ (novel = "ready") <=> (job = "completed")
    /\ (stage = "completed") <=> (job = "completed")
    /\ (lease # "none") <=> (job = "in_progress")
    /\ acknowledged => job = "completed"

RecoveredImportPublished ==
    /\ reclaimedExpired /\ renewedLiveFinal /\ novel = "ready" /\ ~acknowledged

ExpiredFinalImportExhausted == exhaustedFrom = "expired"

=============================================================================
