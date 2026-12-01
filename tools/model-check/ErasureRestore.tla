--------------------------- MODULE ErasureRestore ---------------------------
EXTENDS Naturals

Accounts == {"alice", "bob"}
Tokens == 1..4
NoToken == 0
NoDatabase == [rows |-> {}, records |-> {}, token |-> NoToken, parent |-> NoToken]
Entries == [Accounts -> {"none", "retain", "erase", "duplicate"}]
NoDecisions == [present |-> FALSE, entries |-> [id \in Accounts |-> "none"]]
Files == {NoDecisions} \cup {[present |-> TRUE, entries |-> e] : e \in Entries}
DecisionSubjects(file) == {id \in Accounts : file.entries[id] # "none"}

VARIABLES dump, newer, db, phase, writersStopped, number, crash, a
vars == <<dump, newer, db, phase, writersStopped, number, crash, a>>

EmptyAttempt == [live |-> NoDatabase, sidecar |-> {}, continuation |-> FALSE,
                 collected |-> {}, file |-> NoDecisions, lateErasure |-> {},
                 replays |-> 0, firstReplayRows |-> {}]

\* Inputs are verified and non-conflicting. The primary export comes from the
\* dump snapshot. A newer verified sidecar can come from another lineage.
Init ==
    /\ dump \in [rows : SUBSET Accounts, records : SUBSET Accounts, token : 0..1]
    /\ dump.rows \cap dump.records = {}
    /\ newer \in SUBSET Accounts
    /\ db \in [rows : SUBSET Accounts, records : SUBSET Accounts, token : 0..2, parent : {0}]
    /\ db = NoDatabase \/ db.rows = Accounts \ db.records
    /\ (dump.token = 1 /\ db.token = 1) => dump.records \subseteq db.records
    /\ phase = "idle"
    /\ writersStopped = FALSE
    /\ number = 0
    /\ crash = [phase |-> "none", liveRecords |-> {}]
    /\ a = EmptyAttempt

\* restore.sh step 2: preflight plus the operator's ongoing quiescence duty.
StopWriters ==
    /\ phase = "idle"
    /\ ~writersStopped
    /\ writersStopped' = TRUE
    /\ UNCHANGED <<dump, newer, db, phase, number, crash, a>>

\* Step 3: take a fresh snapshot of the inputs on each attempt.
Collect(sidecar) ==
    /\ phase \in {"idle", "interrupted"}
    /\ writersStopped
    /\ number' = number + 1
    /\ phase' = "collected"
    /\ LET liveSource == dump.token # NoToken /\ db.token = dump.token
       IN a' = [EmptyAttempt EXCEPT !.live = db, !.sidecar = sidecar,
                    !.continuation = liveSource,
                    !.collected = dump.records \cup sidecar
                                      \cup (IF liveSource THEN db.records ELSE {})]
    /\ UNCHANGED <<dump, newer, db, writersStopped, crash>>

\* Negative control: external deletion commits after the export. Migration
\* 0016 records the deletion atomically in the database that will be replaced.
DeleteAfterExport(id) ==
    /\ phase = "collected"
    /\ ~writersStopped
    /\ a.continuation
    /\ id \in dump.rows \cap db.rows
    /\ db' = [db EXCEPT !.rows = @ \ {id}, !.records = @ \cup {id}]
    /\ a' = [a EXCEPT !.lateErasure = @ \cup {id}]
    /\ UNCHANGED <<dump, newer, phase, writersStopped, number, crash>>

\* Step 4: a present file has a validated identity and any needed admin
\* designation. "duplicate" represents two lines for the same account.
Authorize(file) ==
    IF a.continuation THEN ~file.present
    ELSE /\ file.present
         /\ DecisionSubjects(file) = (dump.rows \ a.collected)
         /\ \A id \in DecisionSubjects(file) : file.entries[id] # "duplicate"

Review(file) ==
    /\ phase = "collected"
    /\ phase' = IF Authorize(file) THEN "authorized" ELSE "refused"
    /\ a' = [a EXCEPT !.file = file]
    /\ UNCHANGED <<dump, newer, db, writersStopped, number, crash>>

\* Step 5: after clean creation the transaction installs data and its new
\* lineage together. The old token is never exposed by the loaded database.
ClearDatabase ==
    /\ phase = "authorized"
    /\ phase' = "empty"
    /\ db' = NoDatabase
    /\ UNCHANGED <<dump, newer, writersStopped, number, crash, a>>

LoadDump ==
    /\ phase = "empty"
    /\ phase' = "loaded"
    /\ db' = [rows |-> dump.rows, records |-> dump.records,
              token |-> number + 2, parent |-> dump.token]
    /\ UNCHANGED <<dump, newer, writersStopped, number, crash, a>>

Interrupt ==
    /\ phase \in {"empty", "loaded"}
    /\ number = 1
    /\ phase' = "interrupted"
    /\ crash' = [phase |-> phase,
                  liveRecords |-> IF a.continuation THEN a.live.records ELSE {}]
    /\ UNCHANGED <<dump, newer, db, writersStopped, number, a>>

\* Step 6: import the verified union and the erasures from operator decisions.
ImportErasure ==
    /\ phase = "loaded"
    /\ phase' = "imported"
    /\ db' = [db EXCEPT !.records = @ \cup a.collected
                       \cup {id \in Accounts : a.file.entries[id] = "erase"}]
    /\ UNCHANGED <<dump, newer, writersStopped, number, crash, a>>

\* Step 7 and migration 0016: repeat the same user replay against the same
\* journal. The step-5 migration sees only the dump's own journal, whose users
\* are already absent. Refresh tokens and novel replay are outside this model.
Replay ==
    /\ phase \in {"imported", "replayed"}
    /\ a.replays < 2
    /\ phase' = "replayed"
    /\ db' = [db EXCEPT !.rows = @ \ db.records]
    /\ a' = [a EXCEPT !.replays = @ + 1,
                      !.firstReplayRows = IF a.replays = 0 THEN db'.rows ELSE @]
    /\ UNCHANGED <<dump, newer, writersStopped, number, crash>>

StartServices ==
    /\ phase = "replayed"
    /\ phase' = "serving"
    /\ writersStopped' = FALSE
    /\ UNCHANGED <<dump, newer, db, number, crash, a>>

Next ==
    \/ StopWriters \/ ClearDatabase \/ LoadDump \/ Interrupt
    \/ ImportErasure \/ Replay \/ StartServices
    \/ \E sidecar \in {{}, newer} : Collect(sidecar)
    \/ \E id \in Accounts : DeleteAfterExport(id)
    \/ \E file \in Files : Review(file)

Spec == Init /\ [][Next]_vars

\* Compute expected results from the per-attempt inputs. This oracle uses
\* neither the collected output nor the replayed database to decide visibility.
SamePresentLineage ==
    \E token \in Tokens : <<dump.token, a.live.token>> = <<token, token>>

ExpectedErased ==
    {id \in Accounts :
        \/ id \in dump.records
        \/ id \in a.sidecar
        \/ SamePresentLineage /\ id \in a.live.records}

ExpectedVisible ==
    {id \in dump.rows : /\ id \notin ExpectedErased
                       /\ (SamePresentLineage \/ a.file.entries[id] = "retain")}

\* Gate validation uses the collected facts. Visibility separately checks
\* whether each account in the source inputs made it through collection.
FileCoversUncovered ==
    /\ a.file.present
    /\ \A id \in Accounts :
        IF id \in dump.rows /\ id \notin a.collected
        THEN a.file.entries[id] \in {"retain", "erase"}
        ELSE a.file.entries[id] = "none"

GateAllows == IF SamePresentLineage THEN ~a.file.present ELSE FileCoversUncovered

Accepted == phase \in {"authorized", "empty", "loaded", "interrupted",
                       "imported", "replayed", "serving"}

LiveRequiresToken == number > 0 => (a.continuation = SamePresentLineage)
DecisionFileRequired == Accepted /\ ~SamePresentLineage => a.file.present
ExactDecisionCoverage ==
    /\ (Accepted /\ (SamePresentLineage \/ a.file.present)) => GateAllows
    /\ (phase = "refused") => ~GateAllows

AtomicLoad ==
    /\ (phase = "empty" \/ (phase = "interrupted" /\ crash.phase = "empty"))
       => db = NoDatabase
    /\ (phase = "loaded" \/ (phase = "interrupted" /\ crash.phase = "loaded"))
       => /\ db.rows = dump.rows
          /\ db.records = dump.records
          /\ db.token \in Tokens \ {dump.token, a.live.token}
          /\ db.parent = dump.token

WritersRemainStopped == (phase # "idle" /\ phase # "serving") => writersStopped
ServiceFollowsReplay == phase = "serving" => a.replays > 0
VisibilityMatchesAttempt == (phase = "serving" /\ a.replays > 0) => db.rows = ExpectedVisible
ReplayIdempotent == a.replays = 2 => db.rows = a.firstReplayRows
QuiescencePreservesErasure == phase = "serving" => db.rows \cap a.lateErasure = {}

EqualTokenContinuation ==
    /\ phase = "serving" /\ number = 1 /\ a.continuation /\ ~a.file.present
    /\ dump.rows = Accounts /\ a.sidecar = {} /\ a.live.records = {"bob"}
    /\ db.rows = {"alice"}

SiblingTokenRequiresReview ==
    /\ phase = "refused" /\ number = 1 /\ ~a.file.present
    /\ dump.token = 1 /\ a.live.token = 2 /\ a.live.records = {"bob"}
    /\ dump.rows = Accounts /\ a.collected = {}

AbsentTokensRequireReview ==
    /\ phase = "refused" /\ number = 1 /\ ~a.file.present
    /\ dump.token = NoToken /\ a.live.token = NoToken /\ a.live.records = {"bob"}
    /\ dump.rows = Accounts /\ a.collected = {}

PrimaryJournalPreserved ==
    /\ phase = "serving" /\ a.continuation /\ a.sidecar = {}
    /\ dump.rows = {"alice"} /\ dump.records = {"bob"} /\ db.records = {"bob"}
    /\ db.rows = {"alice"}

MixedDecisionsApplied ==
    /\ phase = "serving" /\ number = 1 /\ ~a.continuation /\ a.collected = {}
    /\ dump.rows = Accounts
    /\ a.file.entries = [id \in Accounts |-> IF id = "alice" THEN "retain" ELSE "erase"]
    /\ db.rows = {"alice"}

EmptyUniverseStillRequiresFile ==
    /\ phase = "refused" /\ ~a.continuation /\ ~a.file.present
    /\ dump.rows = Accounts /\ a.sidecar = Accounts

EmptyDecisionFileAccepted ==
    /\ phase = "serving" /\ ~a.continuation /\ a.file.present
    /\ DecisionSubjects(a.file) = {} /\ dump.rows = Accounts /\ a.sidecar = Accounts
    /\ db.rows = {}

MissingDecisionRefused ==
    /\ phase = "refused" /\ ~a.continuation /\ a.file.present
    /\ dump.rows = Accounts /\ a.collected = {}
    /\ a.file.entries = [id \in Accounts |-> IF id = "alice" THEN "retain" ELSE "none"]

CoveredDecisionRefused ==
    /\ phase = "refused" /\ ~a.continuation /\ a.file.present
    /\ dump.rows = Accounts /\ a.sidecar = {"bob"}
    /\ \A id \in Accounts : a.file.entries[id] = "retain"

DuplicateDecisionRefused ==
    /\ phase = "refused" /\ ~a.continuation /\ a.file.present
    /\ dump.rows = Accounts /\ a.collected = {}
    /\ a.file.entries = [id \in Accounts |-> IF id = "alice" THEN "retain" ELSE "duplicate"]

BeforeCommitRetryRequiresReview ==
    /\ phase = "refused" /\ number = 2 /\ crash.phase = "empty" /\ ~a.file.present
    /\ dump.token = 1 /\ a.live = NoDatabase /\ crash.liveRecords = {"bob"}

AfterCommitRetryRequiresReview ==
    /\ phase = "refused" /\ number = 2 /\ crash.phase = "loaded" /\ ~a.file.present
    /\ dump.token = 1 /\ a.live.token = 3 /\ a.live.parent = dump.token
    /\ dump.rows = Accounts /\ a.live.rows = Accounts /\ a.live.records = {}
    /\ crash.liveRecords = {"bob"}

\* The first attempt exports Bob's deletion, then crashes after loading the
\* old dump. On retry the same verified sidecar may or may not be available.
RetryInputs ==
    /\ number = 2 /\ crash.phase = "loaded" /\ crash.liveRecords = {"bob"}
    /\ dump.token = 1 /\ dump.rows = Accounts /\ a.live.rows = Accounts
    /\ a.live.token = 3 /\ a.live.records = {} /\ newer = {"bob"}
    /\ a.file.entries["alice"] = "retain"

RetryWithSidecar ==
    /\ RetryInputs /\ phase = "serving" /\ a.sidecar = {"bob"}
    /\ a.file.entries["bob"] = "none" /\ db.rows = {"alice"}

RetryWithoutSidecar ==
    /\ RetryInputs /\ phase = "serving" /\ a.sidecar = {}
    /\ a.file.entries["bob"] = "erase" /\ db.rows = {"alice"}

RetryWithoutSidecarNeedsDecision ==
    /\ RetryInputs /\ phase = "refused" /\ a.file.present /\ a.sidecar = {}
    /\ a.file.entries["bob"] = "none"

RetryWithUncorroboratedRetain ==
    /\ RetryInputs /\ phase = "serving" /\ a.sidecar = {}
    /\ a.file.entries["bob"] = "retain" /\ db.rows = Accounts

RepeatedReplay ==
    /\ EqualTokenContinuation /\ a.replays = 2
    /\ a.firstReplayRows = {"alice"} /\ dump.rows \ db.rows = {"bob"}

=============================================================================
