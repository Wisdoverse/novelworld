import Init

namespace ErasureRestore

structure Database where
  users : List Nat
  records : List Nat
  token : Option Nat
  parent : Option Nat := none
  deriving DecidableEq, Repr

structure Snapshot where
  liveToken : Option Nat
  liveRecords : List Nat
  sidecar : List Nat
  deriving DecidableEq, Repr

inductive Choice where
  | retain | erase
  deriving DecidableEq, Repr

structure Decision where
  user : Nat
  choice : Choice
  deriving DecidableEq, Repr

structure Plan where
  snapshot : Snapshot
  decisions : Option (List Decision)
  deriving DecidableEq, Repr

def continuation (artifact : Database) (snapshot : Snapshot) : Bool :=
  artifact.token.isSome && (snapshot.liveToken == artifact.token)

def collected (artifact : Database) (snapshot : Snapshot) : List Nat :=
  artifact.records ++ snapshot.sidecar ++
    (if continuation artifact snapshot then snapshot.liveRecords else [])

def remaining (users records : List Nat) : List Nat :=
  users.filter (fun user => !records.contains user)

def covers (required : List Nat) (file : List Decision) : Bool :=
  let users := file.map Decision.user
  decide users.Nodup &&
    required.all (fun user => users.contains user) &&
    users.all (fun user => required.contains user)

def authorize (artifact : Database) (plan : Plan) : Bool :=
  if continuation artifact plan.snapshot then plan.decisions.isNone
  else match plan.decisions with
       | none => false
       | some file => covers (remaining artifact.users (collected artifact plan.snapshot)) file

def erasedDecisions (file : List Decision) : List Nat :=
  file.filterMap (fun decision => if decision.choice = .erase then some decision.user else none)

def recorded (artifact : Database) (plan : Plan) : List Nat :=
  artifact.records ++ collected artifact plan.snapshot ++ erasedDecisions (plan.decisions.getD [])

inductive Phase where
  | idle
  | collected (snapshot : Snapshot)
  | refused
  | authorized (plan : Plan)
  | empty (plan : Plan)
  | loaded (plan : Plan)
  | interrupted
  | imported (plan : Plan)
  | replayed (plan : Plan)
  | serving (plan : Plan)
  deriving DecidableEq, Repr

def Phase.plan : Phase → Option Plan
  | .authorized p | .empty p | .loaded p | .imported p | .replayed p | .serving p => some p
  | _ => none

structure State where
  db : Database
  phase : Phase := .idle
  stopped : Bool := false
  deriving DecidableEq, Repr

inductive Action where
  | stopWriters
  | collect (sidecar : List Nat)
  | review (decisions : Option (List Decision))
  | clearDatabase
  | load (freshToken : Nat)
  | interrupt
  | importErasure
  | replay
  | startServices
  deriving Repr

def step (artifact : Database) (s : State) : Action → State
  | .stopWriters =>
      if s.phase = .idle then { s with stopped := true } else s
  | .collect sidecar =>
      if s.stopped = true ∧ (s.phase = .idle ∨ s.phase = .interrupted) then
        { s with phase := .collected ⟨s.db.token, s.db.records, sidecar⟩ }
      else s
  | .review decisions => match s.phase with
      | .collected snapshot =>
          let plan := ⟨snapshot, decisions⟩
          { s with phase := if authorize artifact plan then .authorized plan else .refused }
      | _ => s
  | .clearDatabase => match s.phase with
      | .authorized plan => { s with phase := .empty plan, db := ⟨[], [], none, none⟩ }
      | _ => s
  | .load fresh => match s.phase with
      | .empty plan =>
          if some fresh ≠ artifact.token ∧ some fresh ≠ plan.snapshot.liveToken then
            { s with phase := .loaded plan,
                     db := { artifact with token := some fresh, parent := artifact.token } }
          else s
      | _ => s
  | .interrupt => match s.phase with
      | .empty _ | .loaded _ => { s with phase := .interrupted }
      | _ => s
  | .importErasure => match s.phase with
      | .loaded plan => { s with phase := .imported plan, db := { s.db with records := recorded artifact plan } }
      | _ => s
  | .replay => match s.phase with
      | .imported plan | .replayed plan =>
          { s with phase := .replayed plan, db := { s.db with users := remaining s.db.users s.db.records } }
      | _ => s
  | .startServices => match s.phase with
      | .replayed plan => { s with phase := .serving plan, stopped := false }
      | _ => s

def run (artifact : Database) (s : State) (actions : List Action) : State :=
  actions.foldl (step artifact) s

theorem covers_exactly :
    covers required file = true ↔
      (file.map Decision.user).Nodup ∧
        ∀ user, user ∈ (file.map Decision.user) ↔ user ∈ required := by
  simp only [covers, Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, List.contains_iff_mem]
  constructor
  · intro h
    exact ⟨h.1.1, fun user => ⟨h.2 user, h.1.2 user⟩⟩
  · intro h
    exact ⟨⟨h.1, fun user member => (h.2 user).2 member⟩,
      fun user member => (h.2 user).1 member⟩

theorem replay_idempotent (users records : List Nat) :
    remaining (remaining users records) records = remaining users records := by
  simp [remaining, List.filter_filter]

theorem replay_removes_journaled_user (recorded : user ∈ records) :
    user ∉ remaining users records := by
  simp [remaining, recorded]

def dataConsistent (artifact : Database) (s : State) : Prop :=
  match s.phase with
  | .loaded _ => s.db.users = artifact.users ∧ s.db.records = artifact.records
  | .imported plan => s.db.users = artifact.users ∧ s.db.records = recorded artifact plan
  | .replayed plan | .serving plan =>
      s.db.users = remaining artifact.users (recorded artifact plan) ∧
        s.db.records = recorded artifact plan
  | _ => True

def consistent (artifact : Database) (s : State) : Prop :=
  (∀ plan, s.phase.plan = some plan → authorize artifact plan = true) ∧ dataConsistent artifact s

theorem step_consistent (h : consistent artifact s) :
    consistent artifact (step artifact s action) := by
  cases action <;> cases phaseEq : s.phase <;> simp only [step, phaseEq]
  all_goals first
    | exact h
    | (try split) <;> simp_all [consistent, Phase.plan, dataConsistent, replay_idempotent]

theorem trace_consistent (artifact live : Database) (actions : List Action) :
    consistent artifact (run artifact { db := live } actions) := by
  have preserve (s : State) (h : consistent artifact s) :
      consistent artifact (run artifact s actions) := by
    induction actions generalizing s with
    | nil => exact h
    | cons action rest ih => exact ih _ (step_consistent (action := action) h)
  exact preserve _ (by simp [consistent, Phase.plan, dataConsistent])

theorem serving_requires_gate_and_replay
    (serving : (run artifact { db := live } actions).phase = .serving plan) :
    authorize artifact plan = true ∧
      (run artifact { db := live } actions).db.users = remaining artifact.users (recorded artifact plan) := by
  have h := trace_consistent artifact live actions
  refine ⟨h.1 plan (by simp [serving, Phase.plan]), ?_⟩
  exact (by simpa [dataConsistent, serving] using h.2 :
    (run artifact { db := live } actions).db.users = remaining artifact.users (recorded artifact plan) ∧
      (run artifact { db := live } actions).db.records = recorded artifact plan).1

theorem erased_decision_membership :
    user ∈ erasedDecisions file ↔ ⟨user, .erase⟩ ∈ file := by
  simp only [erasedDecisions, List.mem_filterMap]
  constructor
  · rintro ⟨⟨subject, choice⟩, member, result⟩
    cases choice <;> simp_all
  · intro member
    exact ⟨⟨user, .erase⟩, member, by simp⟩

theorem serving_visibility
    (serving : (run artifact { db := live } actions).phase = .serving plan) :
    user ∈ (run artifact { db := live } actions).db.users ↔
      user ∈ artifact.users ∧
      user ∉ artifact.records ∧
      user ∉ plan.snapshot.sidecar ∧
      (artifact.token.isSome = true ∧ plan.snapshot.liveToken = artifact.token →
        user ∉ plan.snapshot.liveRecords) ∧
      (⟨user, .erase⟩ : Decision) ∉ plan.decisions.getD [] := by
  rw [(serving_requires_gate_and_replay serving).2]
  have lineageMatches : continuation artifact plan.snapshot = true ↔
      artifact.token.isSome = true ∧ plan.snapshot.liveToken = artifact.token := by
    simp [continuation]
  cases used : continuation artifact plan.snapshot
  · have different : ¬ (artifact.token.isSome = true ∧
        plan.snapshot.liveToken = artifact.token) := by simp [← lineageMatches, used]
    simp [remaining, recorded, collected, used, different, erased_decision_membership]
  · have same := lineageMatches.mp used
    simp [remaining, recorded, collected, used, same, erased_decision_membership]

inductive RestoredNovel where
  | absent | keyless | keyed
  deriving DecidableEq

structure NovelSource where
  row : RestoredNovel
  hadSource : Bool
  stamp : Option Nat
  due : Option Nat
  deriving DecidableEq

def replayNovelSource (now : Nat) (source : NovelSource) : NovelSource :=
  let keyed := decide (source.row = .keyed)
  let hadSource := source.hadSource || keyed
  let reconstruct := hadSource && source.stamp.isNone
  let physicalDue := if keyed then some (min (source.due.getD now) now) else source.due
  { row := .absent
    hadSource
    stamp := if reconstruct then some now else source.stamp
    due := if reconstruct then some (physicalDue.getD now) else physicalDue }

def consumeNovelSource (source : NovelSource) : NovelSource := { source with due := none }

theorem keyed_delete_records_source_and_accelerates_due
    (keyed : source.row = .keyed) :
    (replayNovelSource now source).hadSource = true ∧
      (replayNovelSource now source).due = some (min (source.due.getD now) now) := by
  cases stamp : source.stamp <;> simp [replayNovelSource, keyed, stamp]

theorem reconstruction_preserves_conflict
    (keyless : source.row ≠ .keyed) (pending : source.due = some due) :
    (replayNovelSource now source).due = some due := by
  simp [replayNovelSource, keyless, pending]

theorem reconstruction_queues_known_source (known : source.hadSource = true)
    (keyless : source.row ≠ .keyed) (unstamped : source.stamp = none) (empty : source.due = none) :
    (replayNovelSource now source).due = some now := by
  simp [replayNovelSource, known, keyless, unstamped, empty]

theorem no_source_preserves_queue_and_stamp (unknown : source.hadSource = false)
    (keyless : source.row ≠ .keyed) :
    (replayNovelSource now source).due = source.due ∧
      (replayNovelSource now source).stamp = source.stamp := by
  simp [replayNovelSource, unknown, keyless]

theorem existing_stamp_survives_replay (stamped : source.stamp = some stamp) :
    (replayNovelSource now source).stamp = some stamp := by
  simp [replayNovelSource, stamped]

theorem unstamped_source_records_time (unstamped : source.stamp = none)
    (known : source.hadSource = true ∨ source.row = .keyed) :
    (replayNovelSource now source).stamp = some now := by
  rcases known with observed | keyed <;> simp [replayNovelSource, *]

theorem consumed_replay_is_stable (first later : Nat) (source : NovelSource) :
    replayNovelSource later (consumeNovelSource (replayNovelSource first source)) =
      consumeNovelSource (replayNovelSource first source) := by
  rcases source with ⟨row, hadSource, stamp, due⟩
  cases row <;> cases hadSource <;> cases stamp <;> rfl

theorem consumed_replay_stays_stable (clocks : List Nat) (first : Nat) (source : NovelSource) :
    clocks.foldl (fun state atTime => replayNovelSource atTime state)
        (consumeNovelSource (replayNovelSource first source)) =
      consumeNovelSource (replayNovelSource first source) := by
  induction clocks with
  | nil => rfl
  | cons later rest ih => simpa [List.foldl, consumed_replay_is_stable] using ih

example : replayNovelSource 5 ⟨.keyed, true, some 2, none⟩ =
    ⟨.absent, true, some 2, some 5⟩ := by decide

def dump : Database := ⟨[1, 2], [], some 3, none⟩
def live : Database := ⟨[1], [2], some 3, none⟩

def sameLineageRecovery : State := run dump { db := live }
  [.stopWriters, .collect [], .review none, .clearDatabase, .load 4, .interrupt,
   .collect [2], .review (some [⟨1, .retain⟩]), .clearDatabase, .load 5,
   .importErasure, .replay, .replay, .startServices]

example : sameLineageRecovery.db.users = [1] ∧ sameLineageRecovery.db.parent = some 3 := by decide

example : (run dump { db := live } [.stopWriters, .collect [], .review (some [])]).phase =
    .refused := by decide

example : (run dump { db := live } [.stopWriters, .collect [], .review none, .startServices]).stopped =
    true := by decide

def sidecarRecovery : State := run dump { db := dump }
  [.stopWriters, .collect [2], .review none, .clearDatabase, .load 4,
   .importErasure, .replay, .startServices]

example : sidecarRecovery.db.users = [1] := by decide

def badRetain : State := run dump { db := live }
  [.stopWriters, .collect [], .review none, .clearDatabase, .load 4, .interrupt,
   .collect [], .review (some [⟨1, .retain⟩, ⟨2, .retain⟩]), .clearDatabase, .load 5,
   .importErasure, .replay, .startServices]

-- The first live snapshot proves user 2 was erased. The restarted gate
-- accepts an uncorroborated retain after that journal is lost.
example : 2 ∈ live.records ∧ 2 ∈ badRetain.db.users ∧ badRetain.stopped = false := by decide

inductive Subject where
  | account (id : Nat)
  | canonicalNovel (id : Nat)
  deriving DecidableEq

def novelID : Subject → Option Nat
  | .account _ => none
  | .canonicalNovel id => some id

def replayedNovels (dump : List Nat) (facts : List Subject) : List Nat :=
  dump.filter fun id => !(facts.filterMap novelID).contains id

theorem account_decisions_preserve_novel_projection
    (novels erasures : List Nat) (facts : List Subject) :
    replayedNovels novels (facts ++ erasures.map Subject.account) =
      replayedNovels novels facts := by
  have accounts : (erasures.map Subject.account).filterMap novelID = [] := by
    induction erasures with
    | nil => rfl
    | cons id rest ih => simp [novelID]
  simp [replayedNovels, accounts]

example : replayedNovels [1, 2] [.canonicalNovel 2, .account 1] = [1] := by decide

-- A novel omitted from an account's old retain list can still survive.
example :
    let novels := [1]
    let retained : List Nat := []
    novels.filter retained.contains ≠ replayedNovels novels [] := by decide

-- Erasing both accounts still supplies no canonical erasure for novel 3.
example : replayedNovels [3] [.account 1, .account 2] = [3] ∧
    replayedNovels [3] [.account 1, .account 2, .canonicalNovel 3] = [] := by decide

-- Models the payload left after the shell removes the literal "erase " prefix.
def lowerHex (ch : Char) : Bool :=
  decide (('0' ≤ ch ∧ ch ≤ '9') ∨ ('a' ≤ ch ∧ ch ≤ 'f'))

def uuidField (text : List Char) : Bool :=
  (text.length == 36) && text.zipIdx.all fun (ch, i) =>
    if [8, 13, 18, 23].contains i then ch == '-' else lowerHex ch

def exactErase (text : List Char) : Option (List Char) :=
  if uuidField text then some text else none

def truncatedErase (text : List Char) : Option (List Char) :=
  exactErase (text.takeWhile (· != ' '))

theorem exact_erase_preserves_valid_field {account : List Char} (valid : uuidField account = true) :
    exactErase account = some account := by simp [exactErase, valid]

theorem exact_erase_rejects_any_suffix {account suffix : List Char}
    (valid : uuidField account = true) (extra : suffix ≠ []) :
    exactErase (account ++ suffix) = none := by
  have length₁ : account.length = 36 := by
    simpa [uuidField] using (Bool.and_eq_true_iff.mp valid).1
  have nonzero : 0 < suffix.length := by
    cases suffix with
    | nil => contradiction
    | cons => simp
  have length₂ : (account ++ suffix).length ≠ 36 := by simp; omega
  simp only [exactErase, uuidField, Bool.and_eq_true_iff, beq_iff_eq, length₂, false_and, ite_false]

private def exampleAccount : List Char := "00000000-0000-4000-8000-000000000001".toList

theorem erase_truncation_witness :
    truncatedErase (exampleAccount ++ " extra".toList) = some exampleAccount ∧
    exactErase (exampleAccount ++ " extra".toList) = none ∧
    exactErase (exampleAccount ++ " ".toList) = none := by decide

end ErasureRestore
