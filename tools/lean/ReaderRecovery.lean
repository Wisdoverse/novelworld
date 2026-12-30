import Init

namespace ReaderRecovery

structure Scope where
  user : Nat
  novel : Nat
  deriving DecidableEq, Repr

structure Request where
  key : Nat
  turn : Nat
  source : Option Nat := none
  deriving DecidableEq, Repr

inductive Projection where
  | pending | saved | skipped
  deriving DecidableEq, Repr

structure JournalEntry where
  key : Nat
  turn : Nat
  projection : Projection
  source : Option Nat := none
  deriving DecidableEq, Repr

structure Snapshot where
  objectId : Nat
  player : Scope
  world : Scope
  turn : Nat
  updatedAt : Int
  active : Option Request := none
  journal : List JournalEntry := []
  playerId : Nat := 0
  effectiveSource : Nat := 0
  deriving DecidableEq, Repr

def pendingFromView (s : Snapshot) : Option Request :=
  match s.journal.find? (fun row => row.projection == .pending) with
  | some row => if row.turn ≥ 1 then some ⟨row.key, row.turn - 1, row.source⟩ else s.active
  | none => s.active

def rawUnresolved (s : Snapshot) : Bool :=
  s.active.isSome || s.journal.any (fun row => row.projection == .pending)

structure Cache where
  view : Option Snapshot
  updateCount : Nat
  deriving DecidableEq, Repr

def view (entry : Option Cache) : Option Snapshot := entry.bind Cache.view

def inScope (s : Snapshot) (scope : Scope) : Bool :=
  scope.user != 0 && s.player == scope && s.world == scope

def sameTimeline (cached incoming : Snapshot) : Bool :=
  inScope cached incoming.player && inScope incoming incoming.player &&
    cached.playerId != 0 && cached.playerId == incoming.playerId

def regresses (cached incoming : Snapshot) : Bool :=
  sameTimeline cached incoming &&
    decide (incoming.turn < cached.turn ∨ incoming.effectiveSource < cached.effectiveSource)

structure RefreshResult where
  cached : Option Snapshot
  refreshed : Option Snapshot := none
  deriving DecidableEq, Repr

def publish (scope : Scope) (before current : Option Cache) (fresh : Snapshot) : RefreshResult :=
  let keep : RefreshResult := ⟨view current, none⟩
  match view current with
  | none => keep
  | some cached =>
      if !inScope fresh scope || !inScope cached scope
          || some cached.objectId != (view before).map Snapshot.objectId
          || (current.map Cache.updateCount != before.map Cache.updateCount && rawUnresolved cached)
          || regresses cached fresh
          || decide (fresh.turn < cached.turn ∨ fresh.updatedAt < cached.updatedAt) then keep
      else ⟨some fresh, some fresh⟩

theorem delayed_refresh_preserves_replacement
    (cached : view current = some snapshot)
    (changed : some snapshot.objectId ≠ (view before).map Snapshot.objectId) :
    publish scope before current fresh = ⟨some snapshot, none⟩ := by
  simp [publish, cached, changed]

theorem delayed_refresh_preserves_shared_update
    (cached : view current = some snapshot)
    (changed : current.map Cache.updateCount ≠ before.map Cache.updateCount)
    (pending : rawUnresolved snapshot = true) :
    publish scope before current fresh = ⟨some snapshot, none⟩ := by
  simp [publish, cached, changed, pending]

theorem delayed_refresh_preserves_newer_view
    (cached : view current = some snapshot)
    (newer : fresh.turn < snapshot.turn ∨ fresh.updatedAt < snapshot.updatedAt) :
    publish scope before current fresh = ⟨some snapshot, none⟩ := by
  simp [publish, cached, newer]

inductive Status where
  | inProgress | completed | failed | invalid
  deriving DecidableEq, Repr

structure Confirmation where
  key : Nat
  status : Status
  projection : Option Projection := none
  deriving DecidableEq, Repr

def refreshAfterConfirmation (key : Nat) (c : Confirmation) : Option Bool :=
  if c.key ≠ key ∨ c.status = .invalid then none
  else some (c.status == .failed ||
    (c.status == .completed && (c.projection == some .saved || c.projection == some .skipped)))

def chooseRequest (server saved : Option Request) : Option Request :=
  server.orElse (fun _ => saved)

def clearKey (saved : Option Request) (key : Nat) : Option Request :=
  saved.filter (fun request => request.key != key)

theorem foreign_cache_cannot_be_replaced (cached : view current = some snapshot)
    (foreign : inScope snapshot scope = false) :
    publish scope before current fresh = ⟨some snapshot, none⟩ := by
  simp [publish, cached, foreign]

structure LocalRequest where
  scope : Scope
  pending : Option Request
  deriving DecidableEq, Repr

def clearLocal (state : LocalRequest) (scope : Scope) (key : Nat) : LocalRequest :=
  if state.scope = scope then { state with pending := clearKey state.pending key } else state

theorem server_request_beats_saved (server : Request) :
    chooseRequest (some server) saved = some server := rfl

theorem different_saved_key_survives (different : request.key ≠ key) :
    clearKey (some request) key = some request := by
  simp [clearKey, Option.filter, different]

theorem different_scope_survives {state : LocalRequest} (different : state.scope ≠ scope) :
    clearLocal state scope key = state := by simp [clearLocal, different]

structure ConfirmationRead where
  confirmation : Confirmation
  refreshed : Option Snapshot
  mutating : Bool := false
  fetching : Bool := false
  errored : Bool := false

def confirmedClear (scope : Scope) (displayed : Snapshot) (pending : Request)
    (read : ConfirmationRead) : Bool :=
  !read.mutating && !read.fetching && !read.errored && (pendingFromView displayed).isNone &&
    read.confirmation.key == pending.key &&
    (read.refreshed.any fun fresh =>
      fresh.player == scope && displayed.updatedAt == fresh.updatedAt &&
        displayed.turn == fresh.turn && (pendingFromView fresh).isNone &&
        (read.confirmation.status != .completed || decide (pending.turn + 1 ≤ fresh.turn)))

theorem mismatched_confirmation_cannot_clear {response : ConfirmationRead} {pending : Request}
    (wrong : response.confirmation.key ≠ pending.key) :
    confirmedClear scope displayed pending response = false := by simp [confirmedClear, wrong]

theorem authoritative_pending_cannot_clear (server : pendingFromView displayed = some request) :
    confirmedClear scope displayed pending response = false := by simp [confirmedClear, server]

theorem old_display_cannot_clear {response : ConfirmationRead} {displayed world : Snapshot}
    (fresh : response.refreshed = some world)
    (different : displayed.updatedAt ≠ world.updatedAt ∨ displayed.turn ≠ world.turn) :
    confirmedClear scope displayed pending response = false := by
  rcases different with h | h <;> simp [confirmedClear, fresh, h]

theorem completed_confirmation_waits_for_advance {response : ConfirmationRead}
    {pending : Request} {world : Snapshot} (fresh : response.refreshed = some world)
    (completed : response.confirmation.status = .completed) (stale : world.turn < pending.turn + 1) :
    confirmedClear scope displayed pending response = false := by
  simp [confirmedClear, fresh, completed, Nat.not_le.mpr stale]

def journalClears (displayed : Snapshot) (key : Nat) : Bool :=
  (pendingFromView displayed).isNone && displayed.journal.any (fun row =>
    row.key == key && (row.projection == .saved || row.projection == .skipped))

inductive ErrorCode where
  | inProgress | unknownOutcome | behindWorld | rateLimited | other
  deriving DecidableEq, Repr

inductive PostResult where
  | success
  | confirmationUnknown
  | noHttpResponse
  | http (status : Nat) (code : ErrorCode)
  | otherError
  deriving DecidableEq, Repr

def outcomeUnknown : PostResult → Bool
  | .confirmationUnknown | .noHttpResponse => true
  | .http status code =>
      code == .inProgress || code == .unknownOutcome || code == .behindWorld || decide (500 ≤ status)
  | .success | .otherError => false

def afterPost (saved : Option Request) (key : Nat) (outcome : PostResult) : Option Request :=
  if outcomeUnknown outcome then saved else clearKey saved key

def locked (mutating : Bool) (server saved : Option Request) : Bool :=
  mutating || (chooseRequest server saved).isSome

theorem unknown_post_keeps_request (unknown : outcomeUnknown outcome = true) :
    afterPost saved key outcome = saved := by simp [afterPost, unknown]

theorem explicit_rejection_unlocks (known : outcomeUnknown outcome = false) :
    locked false none (afterPost (some request) request.key outcome) = false := by
  simp [locked, afterPost, known, chooseRequest, clearKey, Option.filter]

structure AuthRequest where
  hasConfig : Bool
  credentialPath : Bool
  refreshAttempted : Bool
  bearer : Option Nat
  deriving Repr

def mayRefresh (status : Nat) (r : AuthRequest) : Bool :=
  status == 401 && r.hasConfig && !r.refreshAttempted && !r.credentialPath && r.bearer.isSome

def invalidate (status : Nat) (r : AuthRequest) (current : Option Nat) : Bool :=
  status == 401 && !r.credentialPath && current.isSome && r.bearer == current

theorem replay_never_refreshes (attempted : r.refreshAttempted = true) :
    mayRefresh status r = false := by simp [mayRefresh, attempted]

theorem replayed_401_invalidates_current_bearer
    (resource : r.credentialPath = false) (same : r.bearer = some token) :
    invalidate 401 r (some token) = true := by simp [invalidate, resource, same]

theorem resource_403_preserves_session :
    mayRefresh 403 r = false ∧ invalidate 403 r current = false := by simp [mayRefresh, invalidate]

structure Session where
  access : Option Nat
  refresh : Option Nat
  deriving DecidableEq, Repr

def afterResourceResponse (s : Session) (status : Nat) (r : AuthRequest) : Session :=
  if invalidate status r s.access then ⟨none, none⟩ else s

theorem current_401_clears_session {s : Session}
    (current : s.access = some token) (resource : r.credentialPath = false)
    (same : r.bearer = some token) :
    afterResourceResponse s 401 r = ⟨none, none⟩ := by
  simp [afterResourceResponse, current, replayed_401_invalidates_current_bearer resource same]

theorem resource_403_keeps_session :
    afterResourceResponse s 403 r = s := by simp [afterResourceResponse, invalidate]

theorem old_401_keeps_session {s : Session} (different : r.bearer ≠ s.access) :
    afterResourceResponse s 401 r = s := by simp [afterResourceResponse, invalidate, different]

def readerScope : Scope := ⟨2, 8⟩
def pending : Request := ⟨13, 4, some 2⟩
def idleView : Snapshot := ⟨5, readerScope, readerScope, 4, 17, none, [], 0, 0⟩
def activeView : Snapshot := { idleView with objectId := 6, active := some pending }
def regeneratedIdle : Snapshot := { idleView with objectId := 7 }
def confirmedFailure : Confirmation := ⟨13, .failed, none⟩

example : publish readerScope (some ⟨some idleView, 1⟩) (some ⟨some activeView, 2⟩)
    regeneratedIdle = ⟨some activeView, none⟩ := by decide
example : publish readerScope (some ⟨some activeView, 1⟩) (some ⟨some activeView, 2⟩)
    regeneratedIdle = ⟨some activeView, none⟩ := by decide
example : publish readerScope (some ⟨some idleView, 1⟩) (some ⟨some idleView, 2⟩)
    regeneratedIdle = ⟨some regeneratedIdle, some regeneratedIdle⟩ := by decide

def oldEqualRevisionWouldReplace (scope : Scope) (current fresh : Snapshot) : Bool :=
  inScope current scope && inScope fresh scope &&
    decide (current.turn ≤ fresh.turn ∧ current.updatedAt ≤ fresh.updatedAt)

def beforeCountGuard (scope : Scope) (before current fresh : Snapshot) : Bool :=
  current.objectId == before.objectId && oldEqualRevisionWouldReplace scope current fresh

example : oldEqualRevisionWouldReplace readerScope activeView regeneratedIdle = true := by decide
example : beforeCountGuard readerScope activeView activeView regeneratedIdle = true := by decide

def replayRequest : AuthRequest := ⟨true, false, true, some 15⟩
def refreshedSession : Session := ⟨some 15, some 16⟩
example : (mayRefresh 401 replayRequest, afterResourceResponse refreshedSession 401 replayRequest) =
    (false, ⟨none, none⟩) := by decide
example : (mayRefresh 403 replayRequest, afterResourceResponse refreshedSession 403 replayRequest) =
    (false, refreshedSession) := by decide

example : refreshAfterConfirmation 13 ⟨13, .completed, some .pending⟩ = some false := by decide
example : refreshAfterConfirmation 13 confirmedFailure = some true := by decide
example : confirmedClear readerScope idleView pending ⟨confirmedFailure, some regeneratedIdle, false, false, false⟩
    = true := by decide
example : confirmedClear readerScope activeView pending ⟨confirmedFailure, some regeneratedIdle, false, false, false⟩
    = false := by decide
example : afterPost (some pending) 13 (.http 503 .other) = some pending := by decide
example : locked false none (afterPost (some pending) 13 (.http 422 .other)) = false := by decide

def publishForeground (cached incoming : Snapshot) : Snapshot :=
  if regresses cached incoming then cached else incoming

theorem foreground_revision_is_monotone (cached incoming : Snapshot)
    (same : sameTimeline cached incoming = true) :
    let published := publishForeground cached incoming
    cached.turn ≤ published.turn ∧ cached.effectiveSource ≤ published.effectiveSource := by
  by_cases older : incoming.turn < cached.turn ∨ incoming.effectiveSource < cached.effectiveSource
  · simp [publishForeground, regresses, same, older]
  · have intended := not_or.mp older
    simp [publishForeground, regresses, same, older,
      Nat.le_of_not_gt intended.1, Nat.le_of_not_gt intended.2]

theorem equal_revision_can_change_recovery (cached incoming : Snapshot)
    (turn : cached.turn = incoming.turn) (source : cached.effectiveSource = incoming.effectiveSource) :
    publishForeground cached incoming = incoming := by
  simp [publishForeground, regresses, turn, source]

theorem receipt_does_not_report_regressed_source
    (cached : view current = some snapshot)
    (same : sameTimeline snapshot fresh = true)
    (older : fresh.effectiveSource < snapshot.effectiveSource) :
    publish scope before current fresh = ⟨some snapshot, none⟩ := by
  simp [publish, cached, regresses, same, older]

namespace NeutralReentry

inductive Phase where
  | idleSuccess | fetching | failed
  deriving DecidableEq

structure Cache where
  confirmed : Nat
  cached : Option Nat
  invalidated : Bool
  phase : Phase
  pendingNovels : List Nat

def Fresh (cache : Cache) : Prop :=
  ∀ chapter, cache.invalidated = false → cache.cached = some chapter → chapter = cache.confirmed

-- Acceptance invalidates even without a mounted observer. Settling the
-- mutation removes one matching pending entry after this invalidation.
def accept (cache : Cache) (chapter : Nat) : Cache :=
  { cache with confirmed := chapter, invalidated := true }

def settle (cache : Cache) (novel : Nat) : Cache :=
  { cache with pendingNovels := cache.pendingNovels.erase novel }

-- An accepted canonical refresh observes confirmed progress in this scope.
def refresh (cache : Cache) : Cache :=
  { cache with cached := some cache.confirmed, invalidated := false, phase := .idleSuccess }

theorem accept_preserves_freshness (cache : Cache) (chapter : Nat) :
    Fresh (accept cache chapter) := by
  intro chapter valid
  cases valid

theorem settle_preserves_freshness (cache : Cache) (novel : Nat) (fresh : Fresh cache) :
    Fresh (settle cache novel) := fresh

theorem refresh_establishes_freshness (cache : Cache) : Fresh (refresh cache) :=
  fun _ _ cached => (Option.some.inj cached).symm

def neutral (scope : Scope) (cache : Cache) : Option Nat :=
  if cache.pendingNovels.contains scope.novel || cache.invalidated then none
  else if cache.phase == .idleSuccess then cache.cached else none

def explicitSave (confirmed target : Nat) : Option Nat :=
  if target = confirmed then none else some target

theorem neutral_routes_to_confirmed (scope : Scope) (cache : Cache) (target : Nat)
    (fresh : Fresh cache) (routed : neutral scope cache = some target) :
    target = cache.confirmed := by
  unfold neutral at routed
  split at routed
  · contradiction
  · rename_i unblocked
    have clean : cache.invalidated = false := by
      cases h : cache.invalidated with
      | false => rfl
      | true =>
        have blocked : (cache.pendingNovels.contains scope.novel || cache.invalidated) = true := by
          rw [h, Bool.or_true]
        exact (unblocked blocked).elim
    split at routed
    · exact fresh target clean routed
    · contradiction

theorem neutral_cannot_create_a_save (scope : Scope) (cache : Cache) (target : Nat)
    (fresh : Fresh cache) (routed : neutral scope cache = some target) :
    explicitSave cache.confirmed target = none := by
  rw [neutral_routes_to_confirmed scope cache target fresh routed]
  unfold explicitSave
  rw [ite_eq_left rfl]

theorem unsuccessful_refresh_blocks_neutral (scope : Scope) (cache : Cache)
    (failed : cache.phase = .failed) : neutral scope cache = none := by
  unfold neutral
  split
  · rfl
  · rw [failed]
    rfl

def book : Scope := ⟨7, 9⟩
def pending : Cache := ⟨1, some 1, false, .idleSuccess, [9]⟩
def inactive : Cache := settle (accept pending 2) 9
def refreshed : Cache := refresh inactive

-- Without inactive invalidation the old cached chapter can become a route.
example : neutral book inactive = none := by rfl
example : neutral book { inactive with invalidated := false } = some 1 := by rfl

-- Without the matching pending gate, the old route can trigger save(1)
-- after acceptance of 2 and a fresh canonical read of 2.
example : neutral book pending = none := by rfl
example : (neutral book { pending with pendingNovels := [] }).bind
    (explicitSave refreshed.confirmed) = some 1 := by rfl
example : neutral book refreshed = some 2 := by rfl
example : neutral book { refreshed with pendingNovels := [99] } = some 2 := by rfl
example : neutral book { refreshed with phase := .failed } = none := by rfl
example : explicitSave refreshed.confirmed 1 = some 1 := by rfl

end NeutralReentry

end ReaderRecovery
