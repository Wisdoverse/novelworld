------------------------------ MODULE WorldTurn ------------------------------
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Keys, MaxAttempt
ASSUME /\ Cardinality(Keys) = 2
       /\ MaxAttempt = 2

\* One reader and novel at a fixed source chapter. Each action represents a
\* transaction or protocol observation, not an individual SQL statement.
VARIABLES rows, worldTime, journal, grants, facts, factAcks, receipts, reply
vars == <<rows, worldTime, journal, grants, facts, factAcks, receipts, reply>>

Clocks == 0..Cardinality(Keys)
Attempts == 1..MaxAttempt
Requests == [fingerprint : {"action-a", "action-b"}, turn : Clocks, source : 1..2]
NoRequest == [fingerprint |-> "action-a", turn |-> 0, source |-> 1]
Response(kind, key, value) ==
    [kind |-> kind, key |-> key, value |-> value, request |-> NoRequest, witnessed |-> FALSE]
NoReply == Response("none", CHOOSE key \in Keys : TRUE, 0)

Init ==
    /\ rows = [key \in Keys |-> [phase |-> "absent", attempt |-> 0,
                                 request |-> NoRequest, projection |-> "pending",
                                 reclaimedExpired |-> FALSE]]
    /\ worldTime = 0
    /\ journal = <<>>
    /\ grants = [key \in Keys |-> 0]
    /\ facts = [key \in Keys |-> 0]
    /\ factAcks = {}
    /\ receipts = {}
    /\ reply = NoReply

Live == {key \in Keys : rows[key].phase = "live"}
Expired == {key \in Keys : rows[key].phase = "expired"}
Completed == {key \in Keys : rows[key].phase = "completed"}
Pending == {key \in Completed : rows[key].projection = "pending"}
Witnessed(key) == \E index \in DOMAIN journal :
    journal[index].key = key /\ journal[index].witnessed

\* Assuming a consistent choice projection and fixed source, follow begin_turn's
\* guard order. The busy labels distinguish causes of the same InProgress reply.
RequestOutcome(key, request) ==
    LET row == rows[key]
    IN  IF row.phase # "absent" /\ row.request # request THEN "conflict"
        ELSE IF row.phase = "completed" THEN "replay"
        ELSE IF row.phase = "superseded" THEN "conflict"
        ELSE IF request.turn # worldTime \/ request.source # 1 THEN "stale"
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
                           EXCEPT !.request = request, !.witnessed = Witnessed(key)]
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

\* The reducer commits the witness outcome with the journal entry. Its evidence
\* policy is outside this model; either outcome is possible for each request.
Complete(key, attempt, witnessed) ==
    /\ attempt <= rows[key].attempt
    /\ IF key \in Live /\ rows[key].attempt = attempt /\ rows[key].request.turn = worldTime
       THEN
           /\ rows' = [rows EXCEPT ![key].phase = "completed"]
           /\ worldTime' = worldTime + 1
           /\ journal' = Append(journal, [key |-> key, returnedTurn |-> rows[key].request.turn + 1,
                request |-> rows[key].request, token |-> attempt, wasLive |-> key \in Live,
                witnessed |-> witnessed])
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

\* Agent can commit a fact even when Narrative has not observed its response.
WriteFact(key) ==
    /\ key \in Pending
    /\ Witnessed(key)
    /\ facts' = IF facts[key] = 0 THEN [facts EXCEPT ![key] = @ + 1] ELSE facts
    /\ reply' = Response(IF facts[key] = 0 THEN "fact-written" ELSE "fact-replay", key, 0)
    /\ UNCHANGED <<rows, worldTime, journal, grants, factAcks, receipts>>

AcknowledgeFact(key) ==
    /\ key \in Pending
    /\ facts[key] > 0
    /\ key \notin factAcks
    /\ factAcks' = factAcks \cup {key}
    /\ reply' = NoReply
    /\ UNCHANGED <<rows, worldTime, journal, grants, facts, receipts>>

FinishProjection(key) ==
    /\ key \in Pending
    /\ (key \in factAcks \/ ~Witnessed(key))
    /\ rows' = [rows EXCEPT ![key].projection = IF key \in factAcks THEN "saved" ELSE "skipped"]
    /\ reply' = NoReply
    /\ UNCHANGED <<worldTime, journal, grants, facts, factAcks, receipts>>

Next ==
    \E key \in Keys :
        \/ \E request \in Requests : Request(key, request)
        \/ Expire(key)
        \/ \E attempt \in Attempts :
               \/ \E witnessed \in BOOLEAN : Complete(key, attempt, witnessed)
               \/ Renew(key, attempt)
               \/ Fail(key, attempt)
        \/ DeliverReceipt(key)
        \/ WriteFact(key)
        \/ AcknowledgeFact(key)
        \/ FinishProjection(key)

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ rows \in [Keys -> [phase : {"absent", "live", "expired", "failed", "superseded", "completed"},
                         attempt : 0..MaxAttempt, request : Requests,
                         projection : {"pending", "saved", "skipped"}, reclaimedExpired : BOOLEAN]]
    /\ worldTime \in Clocks
    /\ journal \in Seq([key : Keys, returnedTurn : Clocks, request : Requests,
                        token : Attempts, wasLive : BOOLEAN, witnessed : BOOLEAN])
    /\ grants \in [Keys -> 0..MaxAttempt]
    /\ facts \in [Keys -> 0..MaxAttempt]
    /\ factAcks \subseteq Keys
    /\ receipts \subseteq Keys
    /\ reply \in [kind : {"none", "granted", "conflict", "stale", "busy-live", "busy-projection",
                          "replay", "replay-after-loss", "rejected-completion", "fact-written", "fact-replay"},
                  key : Keys, value : Clocks \cup Attempts, request : Requests, witnessed : BOOLEAN]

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
               /\ journal[index].witnessed = reply.witnessed

ProjectionFollowsDurableFact ==
    /\ \A key \in Keys :
           /\ facts[key] <= 1
           /\ facts[key] > 0 => key \in Completed
           /\ key \in factAcks => facts[key] = 1
           /\ rows[key].projection = "saved" => key \in factAcks /\ key \in Completed
           /\ rows[key].projection = "skipped" => facts[key] = 0 /\ key \in Completed
    /\ \A index \in DOMAIN journal :
           LET entry == journal[index]
           IN  /\ facts[entry.key] > 0 => entry.witnessed
               /\ rows[entry.key].projection = "skipped" => ~entry.witnessed

\* Running TLC with either negation as an invariant must find a witness.
ReclaimedLostReceiptReplayed ==
    reply.kind = "replay-after-loss" /\ rows[reply.key].reclaimedExpired
FactReplayedBeforeAck == reply.kind = "fact-replay" /\ reply.key \notin factAcks

=============================================================================
