import Init

namespace WorldBusyRecovery

structure Revision where
  turn : Nat
  source : Nat
  timestamp : Nat
  recoverable : Bool
  deriving DecidableEq

def newer (cached incoming : Revision) : Bool :=
  decide (incoming.turn < cached.turn ∨ incoming.source < cached.source ∨
    incoming.timestamp < cached.timestamp)

structure Cache where
  view : Revision
  bootstrapMayPublish : Bool
  deriving DecidableEq

def finishBootstrap (cache : Cache) (old : Revision) : Cache :=
  if cache.bootstrapMayPublish then ⟨old, false⟩ else cache

def recoverBusy (cache : Cache) (reply : Option Revision) (inScope : Bool) : Cache :=
  match reply with
  | none => cache
  | some incoming =>
      if inScope && !newer cache.view incoming then ⟨incoming, false⟩ else cache

theorem cancelled_bootstrap_cannot_overwrite (cache : Cache) (old confirmed : Revision)
    (eligible : newer cache.view confirmed = false) :
    finishBootstrap (recoverBusy cache (some confirmed) true) old = ⟨confirmed, false⟩ := by
  simp [recoverBusy, finishBootstrap, eligible]

theorem early_bootstrap_can_be_replaced (cache : Cache) (old confirmed : Revision)
    (pending : cache.bootstrapMayPublish = true) (eligible : newer old confirmed = false) :
    recoverBusy (finishBootstrap cache old) (some confirmed) true = ⟨confirmed, false⟩ := by
  simp [recoverBusy, finishBootstrap, pending, eligible]

theorem newer_cache_is_preserved (cache : Cache) (confirmed : Revision)
    (advanced : newer cache.view confirmed = true) :
    recoverBusy cache (some confirmed) true = cache := by
  simp [recoverBusy, advanced]

theorem failed_refresh_does_not_cancel (cache : Cache) (old : Revision) :
    finishBootstrap (recoverBusy cache none true) old = finishBootstrap cache old := rfl

def permitsAdmission (locked terminal : Bool) (turnSource : Option Nat)
    (entrySource currentSource : Nat) : Bool :=
  !locked && terminal && decide (turnSource.getD entrySource = currentSource)

theorem old_turn_cannot_admit_after_expansion (turnSource : Option Nat)
    (entrySource currentSource : Nat) (advanced : turnSource.getD entrySource < currentSource) :
    permitsAdmission false true turnSource entrySource currentSource = false := by
  simp [permitsAdmission, Nat.ne_of_lt advanced]

example : permitsAdmission false true none 1 2 = false ∧
    permitsAdmission false true (some 2) 1 2 = true := by decide

private def startup : Cache := ⟨⟨19, 1, 0, false⟩, true⟩
example :
    let confirmed := recoverBusy startup (some ⟨19, 1, 0, true⟩) true
    (finishBootstrap confirmed startup.view).view.recoverable = true := by decide

def publishSource (cache : Cache) (confirmed : Revision) (current cachedSelf : Bool)
    (freshProgress cachedProgress : Nat) : Cache :=
  if current && cachedSelf && decide (cachedProgress ≤ freshProgress) then
    recoverBusy cache (some confirmed) true
  else cache

theorem cancelled_read_cannot_readmit (cache : Cache) (old confirmed : Revision)
    (freshProgress cachedProgress : Nat) (progressIsCurrent : cachedProgress ≤ freshProgress)
    (worldIsCurrent : newer cache.view confirmed = false)
    (turnSource entrySource : Nat) (advanced : turnSource < confirmed.source) :
    let published := publishSource cache confirmed true true freshProgress cachedProgress
    permitsAdmission false true (some turnSource) entrySource
      (finishBootstrap published old).view.source = false := by
  simpa [publishSource, progressIsCurrent,
    cancelled_bootstrap_cannot_overwrite cache old confirmed worldIsCurrent] using
    old_turn_cannot_admit_after_expansion (some turnSource) entrySource confirmed.source advanced

theorem newer_progress_blocks_source_publication (cache : Cache) (confirmed : Revision)
    (current cachedSelf : Bool) (freshProgress cachedProgress : Nat) (newer : freshProgress < cachedProgress) :
    publishSource cache confirmed current cachedSelf freshProgress cachedProgress = cache := by
  simp [publishSource, Nat.not_le_of_lt newer]

theorem cached_character_blocks_source_publication (cache : Cache) (confirmed : Revision)
    (current : Bool) (freshProgress cachedProgress : Nat) :
    publishSource cache confirmed current false freshProgress cachedProgress = cache := by
  simp [publishSource]

example :
    publishSource startup ⟨19, 2, 1, false⟩ true true 10 10 =
      ⟨⟨19, 2, 1, false⟩, false⟩ := by decide

example :
    let retained : Cache := ⟨⟨19, 2, 1, false⟩, true⟩
    permitsAdmission false true (some 1) 1 (finishBootstrap retained startup.view).view.source =
      true := by decide

-- The UTC calendar prefix orders whole seconds. A right-padded fraction is in nanoseconds.
theorem utc_order (leftSecond rightSecond leftFraction rightFraction : Nat)
    (leftBound : leftFraction < 1000000000) (rightBound : rightFraction < 1000000000) :
    (leftSecond < rightSecond ∨
      (leftSecond = rightSecond ∧ leftFraction < rightFraction)) ↔
    leftSecond * 1000000000 + leftFraction < rightSecond * 1000000000 + rightFraction := by
  omega

example : 123100000 / 1000000 = 123100001 / 1000000 ∧ 123100000 < 123100001 := by decide

end WorldBusyRecovery
