------------------------------ MODULE WorldTurn ------------------------------
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Keys, MaxAttempt
ASSUME /\ Cardinality(Keys) = 2
       /\ MaxAttempt = 2

\* One reader and novel start at source chapter 1. Actions represent
\* transactions or protocol observations.
VARIABLES source, rows, worldTime, journal, grants, facts, factAcks, receipts, reply
vars == <<source, rows, worldTime, journal, grants, facts, factAcks, receipts, reply>>

Clocks == 0..Cardinality(Keys)
Attempts == 1..MaxAttempt
Requests == [fingerprint : {"action-a", "action-b"}, turn : Clocks, source : 1..2]
NoRequest == [fingerprint |-> "action-a", turn |-> 0, source |-> 1]
Response(kind, key, value) ==
    [kind |-> kind, key |-> key, value |-> value, request |-> NoRequest, publicEvidence |-> FALSE]
NoReply == Response("none", CHOOSE key \in Keys : TRUE, 0)

Init ==
    /\ source = 1
    /\ rows = [key \in Keys |-> [phase |-> "absent", attempt |-> 0,
                                 request |-> NoRequest, projection |-> "pending",
                                 reclaimedExpired |-> FALSE, skipSawRole |-> FALSE]]
    /\ worldTime = 0
    /\ journal = <<>>
    /\ grants = [key \in Keys |-> 0]
    /\ facts = [key \in Keys |-> [count |-> 0, insertSawRole |-> FALSE]]
    /\ factAcks = {}
    /\ receipts = {}
    /\ reply = NoReply

Live == {key \in Keys : rows[key].phase = "live"}
Expired == {key \in Keys : rows[key].phase = "expired"}
Completed == {key \in Keys : rows[key].phase = "completed"}
Pending == {key \in Completed : rows[key].projection = "pending"}
Witnessed(key) == \E index \in DOMAIN journal :
    journal[index].key = key /\ journal[index].publicEvidence

\* Assume a consistent choice projection and follow begin_turn's guard order.
\* The busy labels distinguish causes of the same InProgress reply.
RequestOutcome(key, request) ==
    LET row == rows[key]
    IN  IF row.phase # "absent" /\ row.request # request THEN "conflict"
        ELSE IF row.phase = "completed" THEN "replay"
        ELSE IF row.phase = "superseded" THEN "conflict"
        ELSE IF request.turn # worldTime \/ request.source # source THEN "stale"
        ELSE IF Live # {} THEN "busy-live"
        ELSE IF Pending = {} THEN "granted"
        ELSE "busy-projection"

Request(key, request) ==
    LET outcome == RequestOutcome(key, request)
    IN  CASE outcome = "granted" ->
              /\ rows[key].attempt < MaxAttempt
              /\ rows' = [other \in Keys |->
                    IF other = key THEN [rows[key] EXCEPT !.phase = "live",
                        !.attempt = @ + 1, !.request = request,
                        !.reclaimedExpired = @ \/ key \in Expired]
                    ELSE IF other \in Expired THEN [rows[other] EXCEPT !.phase = "superseded"]
                    ELSE rows[other]]
              /\ grants' = [grants EXCEPT ![key] = @ + 1]
              /\ reply' = Response(outcome, key, grants'[key])
              /\ UNCHANGED <<worldTime, journal, facts, factAcks, receipts>>
          [] outcome = "replay" ->
              /\ receipts' = receipts \cup {key}
              /\ reply' = [Response(IF key \in receipts THEN "replay" ELSE "replay-after-loss",
                                    key, rows[key].request.turn + 1)
                           EXCEPT !.request = request, !.publicEvidence = Witnessed(key)]
              /\ UNCHANGED <<rows, worldTime, journal, grants, facts, factAcks>>
          [] OTHER ->
              /\ reply' = Response(outcome, key, 0)
              /\ UNCHANGED <<rows, worldTime, journal, grants, facts, factAcks, receipts>>

Expire(key) ==
    /\ key \in Live
    /\ rows' = [rows EXCEPT ![key].phase = "expired"]
    /\ reply' = NoReply
    /\ UNCHANGED <<worldTime, journal, grants, facts, factAcks, receipts>>

\* renew_turn can refresh an expired, still-current row before a takeover.
Renew(key, attempt) ==
    /\ key \in Expired
    /\ rows[key].attempt = attempt
    /\ rows' = [rows EXCEPT ![key].phase = "live"]
    /\ reply' = NoReply
    /\ UNCHANGED <<worldTime, journal, grants, facts, factAcks, receipts>>

Fail(key, attempt) ==
    /\ key \in (Live \cup Expired)
    /\ rows[key].attempt = attempt
    /\ rows' = [rows EXCEPT ![key].phase = "failed"]
    /\ reply' = NoReply
    /\ UNCHANGED <<worldTime, journal, grants, facts, factAcks, receipts>>

\* The journal bit abstracts whether the committed payload contains an
\* admissible public fact explicitly witnessed by a fixed character. The
\* evidence policy and protagonist selection are outside this model.
Complete(key, attempt, publicEvidence) ==
    /\ attempt <= rows[key].attempt
    /\ IF key \in Live /\ rows[key].attempt = attempt /\ rows[key].request.turn = worldTime
          /\ rows[key].request.source = source
       THEN
           /\ rows' = [rows EXCEPT ![key].phase = "completed"]
           /\ worldTime' = worldTime + 1
           /\ journal' = Append(journal, [key |-> key, returnedTurn |-> rows[key].request.turn + 1,
                request |-> rows[key].request, token |-> attempt, wasLive |-> key \in Live,
                publicEvidence |-> publicEvidence])
           /\ reply' = NoReply
           /\ UNCHANGED <<grants, facts, factAcks, receipts>>
       ELSE
           /\ reply' = Response("rejected-completion", key, attempt)
           /\ UNCHANGED <<rows, worldTime, journal, grants, facts, factAcks, receipts>>

\* The completion receipt at the repository boundary can be lost separately.
DeliverReceipt(key) ==
    /\ key \in (Completed \ receipts)
    /\ receipts' = receipts \cup {key}
    /\ reply' = NoReply
    /\ UNCHANGED <<rows, worldTime, journal, grants, facts, factAcks>>

\* Each projection pass samples whether the fixed character is visible as a
\* protagonist. The reader is self and remains at or above the world's source;
\* a rewind within that range can change the next sample. We abstract the
\* sample and its use as one step, without identities for simultaneous RPCs
\* or late writes after a terminal projection.
WriteFact(key, roleVisible) ==
    /\ key \in Pending
    /\ Witnessed(key)
    /\ roleVisible
    /\ facts' = IF facts[key].count = 0
                 THEN [facts EXCEPT ![key].count = @ + 1, ![key].insertSawRole = roleVisible]
                 ELSE facts
    /\ reply' = Response(IF facts[key].count = 0 THEN "fact-written" ELSE "fact-replay", key, 0)
    /\ UNCHANGED <<rows, worldTime, journal, grants, factAcks, receipts>>

\* Agent can commit a fact independently of delivery of its acknowledgement.
AcknowledgeFact(key) ==
    /\ key \in Pending
    /\ facts[key].count > 0
    /\ key \notin factAcks
    /\ factAcks' = factAcks \cup {key}
    /\ reply' = NoReply
    /\ UNCHANGED <<rows, worldTime, journal, grants, facts, receipts>>

FinishSaved(key) ==
    /\ key \in Pending \cap factAcks
    /\ rows' = [rows EXCEPT ![key].projection = "saved"]
    /\ reply' = NoReply
    /\ UNCHANGED <<worldTime, journal, grants, facts, factAcks, receipts>>

FinishSkipped(key, roleVisible) ==
    /\ key \in Pending
    /\ (~roleVisible \/ ~Witnessed(key))
    /\ rows' = [rows EXCEPT ![key].projection = "skipped", ![key].skipSawRole = roleVisible]
    /\ reply' = NoReply
    /\ UNCHANGED <<worldTime, journal, grants, facts, factAcks, receipts>>

RepresentativeRequests(key) ==
    LET row == rows[key]
    IN IF row.phase = "absent" THEN Requests
       ELSE {row.request, CHOOSE other \in Requests : other # row.request}

TurnStep ==
    \E key \in Keys :
        \/ \E request \in RepresentativeRequests(key) : Request(key, request)
        \/ Expire(key)
        \/ \E attempt \in Attempts :
               \/ \E publicEvidence \in BOOLEAN : Complete(key, attempt, publicEvidence)
               \/ Renew(key, attempt)
               \/ Fail(key, attempt)
        \/ DeliverReceipt(key)
        \/ \E roleVisible \in BOOLEAN : WriteFact(key, roleVisible) \/ FinishSkipped(key, roleVisible)
        \/ AcknowledgeFact(key)
        \/ FinishSaved(key)

\* Admit an already authorized adjacent source without changing the turn clock.
AdmitSource ==
    /\ source = 1 /\ Live \cup Expired \cup Pending = {}
    /\ source' = 2
    /\ UNCHANGED <<rows, worldTime, journal, grants, facts, factAcks, receipts, reply>>

Next == IF reply = NoReply THEN AdmitSource \/ (UNCHANGED source /\ TurnStep)
        ELSE /\ UNCHANGED source
             /\ reply' = NoReply
             /\ UNCHANGED <<rows, worldTime, journal, grants, facts, factAcks, receipts>>

Spec == Init /\ [][Next]_vars

SourceAuthority ==
    /\ source \in 1..2
    /\ \A k \in Live \cup Expired \cup Pending : rows[k].request.source = source

TypeOK ==
    /\ rows \in [Keys -> [phase : {"absent", "live", "expired", "failed", "superseded", "completed"},
                         attempt : 0..MaxAttempt, request : Requests,
                         projection : {"pending", "saved", "skipped"},
                         reclaimedExpired : BOOLEAN, skipSawRole : BOOLEAN]]
    /\ worldTime \in Clocks
    /\ journal \in Seq([key : Keys, returnedTurn : Clocks, request : Requests,
                        token : Attempts, wasLive : BOOLEAN, publicEvidence : BOOLEAN])
    /\ grants \in [Keys -> 0..MaxAttempt]
    /\ facts \in [Keys -> [count : 0..MaxAttempt, insertSawRole : BOOLEAN]]
    /\ factAcks \subseteq Keys
    /\ receipts \subseteq Keys
    /\ reply \in [kind : {"none", "granted", "conflict", "stale", "busy-live", "busy-projection",
                          "replay", "replay-after-loss", "rejected-completion", "fact-written", "fact-replay"},
                  key : Keys, value : Clocks \cup Attempts, request : Requests, publicEvidence : BOOLEAN]

ClockJournalAtomicity ==
    /\ worldTime = Len(journal)
    /\ \A index \in DOMAIN journal : journal[index].returnedTurn = index
    /\ \A key \in Keys :
           Cardinality({index \in DOMAIN journal : journal[index].key = key})
               = IF key \in Completed THEN 1 ELSE 0

SingleAuthoritySlot == Cardinality(Live \cup Expired \cup Pending) <= 1

CompletionExercisedCurrentLease ==
    \A index \in DOMAIN journal :
        LET entry == journal[index]
            row == rows[entry.key]
        IN  /\ entry.wasLive
            /\ entry.token = row.attempt
            /\ entry.request = row.request

ReplayDoesNotGrant ==
    /\ \A key \in Keys : grants[key] = rows[key].attempt
    /\ receipts \subseteq Completed
    /\ reply.kind \in {"replay", "replay-after-loss"} =>
           \E index \in DOMAIN journal :
               /\ journal[index].key = reply.key
               /\ journal[index].returnedTurn = reply.value
               /\ journal[index].request = reply.request
               /\ journal[index].publicEvidence = reply.publicEvidence

ProjectionFollowsDurableFact ==
    /\ \A key \in Keys :
           /\ facts[key].count <= 1
           /\ facts[key].count > 0 => key \in Completed /\ facts[key].insertSawRole
           /\ key \in factAcks => facts[key].count = 1
           /\ rows[key].projection = "saved" => key \in factAcks /\ key \in Completed
           /\ rows[key].projection = "skipped" => key \in Completed
    /\ \A index \in DOMAIN journal :
           LET entry == journal[index]
           IN  /\ facts[entry.key].count > 0 => entry.publicEvidence
               /\ rows[entry.key].projection = "skipped" =>
                      ~rows[entry.key].skipSawRole \/ ~entry.publicEvidence

\* Running TLC with any of these negations as an invariant finds a witness.
ReclaimedLostReceiptReplayed ==
    reply.kind = "replay-after-loss" /\ rows[reply.key].reclaimedExpired
FactReplayedBeforeAck == reply.kind = "fact-replay" /\ reply.key \notin factAcks
SkippedAfterLostFactAck ==
    /\ worldTime = 1
    /\ \E key \in Completed :
           /\ rows[key].projection = "skipped"
           /\ ~rows[key].skipSawRole
           /\ facts[key].count = 1
           /\ key \notin factAcks /\ Witnessed(key)
SkippedWithEvidenceBeforeFact ==
    \E key \in Completed : rows[key].projection = "skipped"
        /\ ~rows[key].skipSawRole /\ facts[key].count = 0 /\ Witnessed(key)
PreviousSourceReplayed ==
    /\ reply.kind \in {"replay", "replay-after-loss"}
    /\ reply.request.source < source
NewSourceGranted ==
    /\ source = 2
    /\ reply.kind = "granted" /\ reply.value = 1
    /\ rows[reply.key].request.source = source

=============================================================================
