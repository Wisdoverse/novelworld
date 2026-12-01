------------------------------ MODULE Summary ------------------------------
EXTENDS Naturals, FiniteSets, Sequences

CONSTANT AttemptBound
ASSUME AttemptBound \in Nat /\ AttemptBound >= 2

Attempts == 1..AttemptBound
Phases == {"pending", "claimed", "dispatched", "saved", "failed", "unknown"}
WorkerPhases == {"idle", "claimed", "awaiting", "permitted", "ackLost", "called", "done", "fenced"}
Failures == {"source_invalid", "output_invalid", "eligibility_changed", "dispatch_unknown"}
SaveAcks == {"none", "awaiting", "received", "lost"}
DispatchReceipts == {"none", "received", "receivedAfterFence", "lost", "lostAfterFence"}

\* The prospective anchor has already committed. Its scope and ten source
\* sequences are fixed, as is the Mid ID assigned in that transaction.
EnrolledInput == <<"reader", "book", "character", 1..10>>
EnrolledMidId == "mid-for-anchor"
Inputs == {EnrolledInput, <<"reader", "book", "character", 2..11>>}
MidIds == {EnrolledMidId, "wrong-id"}

VARIABLES row, worker, markers, dispatchAcks, calls, lateCalls,
          midWrites, saveAck, expiredClaims, staleDispatchRejected

vars == <<row, worker, markers, dispatchAcks, calls, lateCalls,
          midWrites, saveAck, expiredClaims, staleDispatchRejected>>

Init ==
    /\ row = [phase |-> "pending", token |-> 0, live |-> FALSE, failure |-> "none"]
    /\ worker = [token \in Attempts |-> "idle"]
    /\ markers = {}
    /\ dispatchAcks = [token \in Attempts |-> "none"]
    /\ calls = <<>>
    /\ lateCalls = {}
    /\ midWrites = <<>>
    /\ saveAck = "none"
    /\ expiredClaims = {}
    /\ staleDispatchRejected = FALSE

Live(phase, token) ==
    row.phase = phase /\ row.token = token /\ row.live

Claim(observed) ==
    /\ row.phase = "pending"
    /\ row.token = observed
    /\ observed < AttemptBound
    /\ row' = [row EXCEPT !.phase = "claimed", !.token = observed + 1, !.live = TRUE]
    /\ worker' = [worker EXCEPT ![observed + 1] = "claimed"]
    /\ UNCHANGED <<markers, dispatchAcks, calls, lateCalls, midWrites,
                   saveAck, expiredClaims, staleDispatchRejected>>

Expire ==
    /\ row.phase \in {"claimed", "dispatched"}
    /\ row.live
    /\ row' = [row EXCEPT !.live = FALSE]
    /\ UNCHANGED <<worker, markers, dispatchAcks, calls, lateCalls, midWrites,
                   saveAck, expiredClaims, staleDispatchRejected>>

SweepClaim ==
    /\ row.phase = "claimed"
    /\ ~row.live
    /\ row' = [row EXCEPT !.phase = "pending"]
    /\ expiredClaims' = expiredClaims \cup {row.token}
    /\ UNCHANGED <<worker, markers, dispatchAcks, calls, lateCalls, midWrites,
                   saveAck, staleDispatchRejected>>

SweepDispatch ==
    /\ row.phase = "dispatched"
    /\ ~row.live
    /\ row' = [row EXCEPT !.phase = "unknown", !.failure = "dispatch_unknown"]
    /\ UNCHANGED <<worker, markers, dispatchAcks, calls, lateCalls, midWrites,
                   saveAck, expiredClaims, staleDispatchRejected>>

DeferClaim(token) ==
    /\ Live("claimed", token)
    /\ worker[token] = "claimed"
    /\ row' = [row EXCEPT !.phase = "pending", !.live = FALSE]
    /\ worker' = [worker EXCEPT ![token] = "done"]
    /\ UNCHANGED <<markers, dispatchAcks, calls, lateCalls, midWrites,
                   saveAck, expiredClaims, staleDispatchRejected>>

\* Source and eligibility checks have passed when this fenced write succeeds.
\* The database may commit while the caller receives no acknowledgement.
MarkDispatch(token) ==
    /\ Live("claimed", token)
    /\ worker[token] = "claimed"
    /\ row' = [row EXCEPT !.phase = "dispatched"]
    /\ worker' = [worker EXCEPT ![token] = "awaiting"]
    /\ markers' = markers \cup {token}
    /\ UNCHANGED <<dispatchAcks, calls, lateCalls, midWrites, saveAck,
                   expiredClaims, staleDispatchRejected>>

ObserveDispatch(token, received) ==
    /\ worker[token] = "awaiting"
    /\ worker' = [worker EXCEPT ![token] = IF received THEN "permitted" ELSE "ackLost"]
    /\ dispatchAcks' = [dispatchAcks EXCEPT ![token] =
           IF Live("dispatched", token)
             THEN IF received THEN "received" ELSE "lost"
             ELSE IF received THEN "receivedAfterFence" ELSE "lostAfterFence"]
    /\ UNCHANGED <<row, markers, calls, lateCalls, midWrites, saveAck,
                   expiredClaims, staleDispatchRejected>>

\* The worker can pause after the ACK. The application does not recheck the
\* row before invoking the logical model call, even if a sweep set it unknown.
\* Transport retries inside that logical call are outside this model.
LogicalCall(token) ==
    /\ worker[token] = "permitted"
    /\ worker' = [worker EXCEPT ![token] = "called"]
    /\ calls' = Append(calls, token)
    /\ lateCalls' = IF row.phase = "unknown" THEN lateCalls \cup {token} ELSE lateCalls
    /\ UNCHANGED <<row, markers, dispatchAcks, midWrites, saveAck,
                   expiredClaims, staleDispatchRejected>>

RejectStaleDispatch(token) ==
    /\ token < row.token
    /\ worker[token] = "claimed"
    /\ ~Live("claimed", token)
    /\ ~staleDispatchRejected
    /\ staleDispatchRejected' = TRUE
    /\ UNCHANGED <<row, worker, markers, dispatchAcks, calls, lateCalls, midWrites,
                   saveAck, expiredClaims>>

ValidPublication(input, target) ==
    input = EnrolledInput /\ target = EnrolledMidId

MatchesPublication(token, input, target) ==
    Live("dispatched", token) /\ ValidPublication(input, target)

Publish(token, input, target) ==
    /\ worker[token] = "called"
    /\ MatchesPublication(token, input, target)
    /\ row' = [row EXCEPT !.phase = "saved", !.live = FALSE]
    /\ midWrites' = Append(midWrites, [token |-> token, input |-> input, id |-> target,
                                         owner |-> row.token, phase |-> row.phase, live |-> row.live])
    /\ worker' = [worker EXCEPT ![token] = "done"]
    /\ saveAck' = "awaiting"
    /\ UNCHANGED <<markers, dispatchAcks, calls, lateCalls, expiredClaims, staleDispatchRejected>>

RejectPublication(token, input, target) ==
    /\ worker[token] = "called"
    /\ ~MatchesPublication(token, input, target)
    /\ worker' = [worker EXCEPT ![token] =
           IF ValidPublication(input, target) THEN "fenced" ELSE "done"]
    /\ UNCHANGED <<row, markers, dispatchAcks, calls, lateCalls, midWrites, saveAck,
                   expiredClaims, staleDispatchRejected>>

ObservePublication(received) ==
    /\ saveAck = "awaiting"
    /\ saveAck' = IF received THEN "received" ELSE "lost"
    /\ UNCHANGED <<row, worker, markers, dispatchAcks, calls, lateCalls, midWrites,
                   expiredClaims, staleDispatchRejected>>

Fail(token, reason) ==
    /\ IF reason = "source_invalid"
          THEN Live("claimed", token) /\ worker[token] = "claimed"
          ELSE Live("dispatched", token) /\ worker[token] = "called"
    /\ row' = [row EXCEPT !.phase = IF reason = "dispatch_unknown" THEN "unknown" ELSE "failed",
                          !.live = FALSE, !.failure = reason]
    /\ worker' = [worker EXCEPT ![token] = "done"]
    /\ UNCHANGED <<markers, dispatchAcks, calls, lateCalls, midWrites, saveAck,
                   expiredClaims, staleDispatchRejected>>

Next ==
    \/ \E observed \in 0..AttemptBound : Claim(observed)
    \/ Expire
    \/ SweepClaim
    \/ SweepDispatch
    \/ \E token \in Attempts :
        \/ DeferClaim(token)
        \/ MarkDispatch(token)
        \/ \E received \in BOOLEAN : ObserveDispatch(token, received)
        \/ LogicalCall(token)
        \/ RejectStaleDispatch(token)
        \/ \E input \in Inputs, target \in MidIds :
            Publish(token, input, target) \/ RejectPublication(token, input, target)
        \/ \E reason \in Failures : Fail(token, reason)
    \/ \E received \in BOOLEAN : ObservePublication(received)

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ row \in [phase : Phases, token : 0..AttemptBound, live : BOOLEAN,
                failure : Failures \cup {"none"}]
    /\ worker \in [Attempts -> WorkerPhases]
    /\ markers \subseteq Attempts
    /\ dispatchAcks \in [Attempts -> DispatchReceipts]
    /\ Len(calls) \in 0..AttemptBound
    /\ \A i \in 1..Len(calls) : calls[i] \in Attempts
    /\ lateCalls \subseteq Attempts
    /\ Len(midWrites) \in 0..AttemptBound
    /\ \A i \in 1..Len(midWrites) :
         midWrites[i] \in [token : Attempts, input : Inputs, id : MidIds,
                          owner : 0..AttemptBound, phase : Phases, live : BOOLEAN]
    /\ saveAck \in SaveAcks
    /\ expiredClaims \subseteq Attempts
    /\ staleDispatchRejected \in BOOLEAN

AtMostOneLogicalCall == Len(calls) <= 1

CallTokens == {calls[i] : i \in 1..Len(calls)}

CallRequiresDispatchAck ==
    LET acknowledged == {token \in Attempts : dispatchAcks[token] \in {"received", "receivedAfterFence"}}
        observed == {token \in Attempts : dispatchAcks[token] # "none"}
    IN CallTokens \subseteq acknowledged /\ observed \subseteq markers /\ lateCalls \subseteq CallTokens

DispatchUsesCurrentFence ==
    row.phase \in {"dispatched", "saved", "unknown"} => row.token \in markers

AtomicMidPublication ==
    /\ Len(midWrites) <= 1
    /\ (row.phase = "saved") <=> (Len(midWrites) = 1)
    /\ (saveAck # "none") <=> (row.phase = "saved")

SavedMidMatchesEnrollmentAndFence ==
    \A i \in 1..Len(midWrites) :
        /\ midWrites[i].token = row.token
        /\ midWrites[i].token = midWrites[i].owner
        /\ midWrites[i].phase = "dispatched"
        /\ midWrites[i].live
        /\ midWrites[i].token \in CallTokens
        /\ midWrites[i].input = EnrolledInput
        /\ midWrites[i].id = EnrolledMidId

\* A separate TLC run can check the negation of each predicate to obtain a
\* concrete reachable trace without requiring that any worker makes progress.
ReclaimedSaveWithLostAck ==
    row.phase = "saved" /\ saveAck = "lost" /\ expiredClaims # {} /\ staleDispatchRejected

UnknownAfterLostDispatchAckWithoutCall ==
    row.phase = "unknown" /\ calls = <<>> /\ \E token \in Attempts : dispatchAcks[token] = "lost"

UnknownWithLateCallRejected ==
    row.phase = "unknown" /\ \E token \in lateCalls :
        dispatchAcks[token] = "received" /\ worker[token] = "fenced"

=============================================================================
