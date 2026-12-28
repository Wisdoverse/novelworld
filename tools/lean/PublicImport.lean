import Init

namespace PublicImport

inductive Reason where
  | sourceMissing | storageUnavailable | chaptersUnusable | sourceInvalid
  | processingBudget | outputTruncated | providerBalance | providerRejected
  | canonProvider | canonValidation | canonCheckpoint
  | chapterAnalysis | characterAnalysis | canonAnalysis | unknown
  deriving DecidableEq

def code : Reason → String
  | .sourceMissing => "source_missing"
  | .storageUnavailable => "source_storage_unavailable"
  | .chaptersUnusable => "source_unavailable"
  | .sourceInvalid => "source_invalid"
  | .processingBudget => "processing_budget_exceeded"
  | .outputTruncated => "model_output_truncated"
  | .providerBalance => "provider_balance_unavailable"
  | .providerRejected => "provider_request_rejected"
  | .canonProvider => "canon_provider_failed"
  | .canonValidation => "canon_validation_failed"
  | .canonCheckpoint => "canon_checkpoint_failed"
  | .chapterAnalysis => "chapter_analysis_failed"
  | .characterAnalysis => "character_analysis_failed"
  | .canonAnalysis => "canon_analysis_failed"
  | .unknown => "processing_failed"

def isProvider : Reason → Bool
  | .providerBalance | .providerRejected => true
  | _ => false

def isAnalysis : Reason → Bool
  | .chapterAnalysis | .characterAnalysis | .canonAnalysis => true
  | _ => false

structure Cause where
  typedReason : Option Reason
  detail : String

def typed (chain : List Cause) : List Reason := chain.filterMap Cause.typedReason

def classify (facts : List Reason) : Reason :=
  if facts.contains .sourceMissing then .sourceMissing
  else if facts.contains .storageUnavailable then .storageUnavailable
  else if facts.contains .chaptersUnusable then .chaptersUnusable
  else if facts.contains .sourceInvalid then .sourceInvalid
  else if facts.contains .processingBudget then .processingBudget
  else if facts.contains .outputTruncated then .outputTruncated
  else match facts.find? isProvider with
    | some provider => provider
    | none =>
      if facts.contains .canonProvider then .canonProvider
      else if facts.contains .canonValidation then .canonValidation
      else if facts.contains .canonCheckpoint then .canonCheckpoint
      else (facts.find? isAnalysis).getD .unknown

theorem typed_missing_source_precedes_other_causes (facts : List Reason)
    (missing : .sourceMissing ∈ facts) : classify facts = .sourceMissing := by
  simp [classify, missing]

def maxAttempts : Nat := 3

def nextClaim (attempt : Nat) : Option Nat :=
  if attempt < maxAttempts then some (attempt + 1) else none

def afterClaims : Nat → Nat → Nat
  | 0, attempt => attempt
  | count + 1, attempt => afterClaims count ((nextClaim attempt).getD attempt)

theorem no_fourth_claim (attempt : Nat) (ceiling : maxAttempts ≤ attempt) :
    nextClaim attempt = none := by
  simp [nextClaim, Nat.not_lt_of_ge ceiling]

theorem claim_histories_stay_within_budget (count attempt : Nat) (bounded : attempt ≤ maxAttempts) :
    afterClaims count attempt ≤ maxAttempts := by
  induction count generalizing attempt with
  | zero => exact bounded
  | succ count ih =>
    by_cases room : attempt < maxAttempts
    · simpa [afterClaims, nextClaim, room] using ih (attempt + 1) (by omega)
    · simpa [afterClaims, nextClaim, room] using ih attempt bounded

inductive Message where
  | base (reason : Reason)
  | exhausted | validationAtCap | balanceAtCap | rejectionAtCap | legacy
  deriving DecidableEq

def text : Message → String
  | .base .sourceMissing => "The retained source file is missing; re-upload the source"
  | .base .storageUnavailable => "Source storage is unavailable; retry the import"
  | .base .chaptersUnusable => "No parsed chapters are available; re-upload the source"
  | .base .sourceInvalid => "The retained source file cannot be parsed; re-upload the source"
  | .base .processingBudget => "Import exceeded the processing budget; re-upload a shorter source"
  | .base .outputTruncated => "AI response reached its output limit; import a shorter source"
  | .base .providerBalance => "AI provider balance is unavailable; contact the site administrator before retrying"
  | .base .providerRejected => "AI provider rejected the request; contact the site administrator before retrying"
  | .base .canonProvider => "AI request for story model analysis failed; retry the import"
  | .base .canonValidation => "AI story model response could not be validated; retry the import"
  | .base .canonCheckpoint => "Story model checkpoint could not be saved; retry the import"
  | .base .chapterAnalysis => "Chapter boundary analysis did not finish; retry the import"
  | .base .characterAnalysis => "Character analysis did not finish; retry the import"
  | .base .canonAnalysis => "Story model analysis did not finish; retry the import"
  | .base .unknown => "Import processing failed; retry the import"
  | .exhausted => "Import provider budget exhausted; re-upload the source"
  | .validationAtCap => "AI story model response could not be validated; re-upload the source"
  | .balanceAtCap => "AI provider balance is unavailable; contact the site administrator, then re-upload the source"
  | .rejectionAtCap => "AI provider rejected the request; contact the site administrator, then re-upload the source"
  | .legacy => "Previous import failed; retry or re-upload the source"

def permanentAdvice : Reason → Bool
  | .sourceMissing | .chaptersUnusable | .sourceInvalid | .processingBudget | .outputTruncated => true
  | _ => false

def messageFor (reason : Reason) (attempt : Nat) : Message :=
  if attempt < maxAttempts || permanentAdvice reason then .base reason else
  match reason with
  | .canonValidation => .validationAtCap
  | .providerBalance => .balanceAtCap
  | .providerRejected => .rejectionAtCap
  | _ => .exhausted

def publish (chain : List Cause) (attempt : Nat) : String × String :=
  let reason := classify (typed chain)
  (code reason, text (messageFor reason attempt))

theorem private_error_text_does_not_change_public_projection (chain : List Cause)
    (rewrite : Cause → String) (attempt : Nat) :
    publish (chain.map fun c => { c with detail := rewrite c }) attempt = publish chain attempt := by
  have preserve : typed (chain.map fun c => { c with detail := rewrite c }) = typed chain := by
    simp [typed, Function.comp_def]
  simp [publish, preserve]

theorem cause_code_survives_attempt_budget (chain : List Cause) (before after : Nat) :
    (publish chain before).1 = (publish chain after).1 := rfl

theorem original_reupload_guidance_survives_ceiling (reason : Reason) (attempt : Nat)
    (permanent : permanentAdvice reason = true) : messageFor reason attempt = .base reason := by
  simp [messageFor, permanent]

def allowlist : List Message :=
  ([.sourceMissing, .storageUnavailable, .chaptersUnusable, .sourceInvalid, .processingBudget,
    .outputTruncated, .providerBalance, .providerRejected, .canonProvider, .canonValidation,
    .canonCheckpoint, .chapterAnalysis, .characterAnalysis, .canonAnalysis, .unknown].map
     Message.base) ++ [.exhausted, .validationAtCap, .balanceAtCap, .rejectionAtCap, .legacy]

inductive Action where
  | retry | reupload
  deriving DecidableEq

def action : Message → Action
  | .exhausted | .validationAtCap | .balanceAtCap | .rejectionAtCap => .reupload
  | .base reason => if permanentAdvice reason then .reupload else .retry
  | .legacy => .retry

structure Shelf where
  notice : Option Message
  action : Action
  deriving DecidableEq

def lookup (raw : Option String) : Option Message :=
  allowlist.find? fun message => raw == some (text message)

def shelf (raw : Option String) : Shelf :=
  match lookup raw with
  | some message => ⟨some message, action message⟩
  | none => ⟨none, .retry⟩

theorem allowlisted_messages_round_trip (message : Message) :
    shelf (some (text message)) = ⟨some message, action message⟩ := by
  cases message with
  | base reason => cases reason <;> decide
  | exhausted | validationAtCap | balanceAtCap | rejectionAtCap | legacy => decide

theorem unknown_persisted_messages_fall_back (raw : Option String)
    (unknown : ∀ message, raw ≠ some (text message)) : shelf raw = ⟨none, .retry⟩ := by
  cases found : lookup raw with
  | none => simp [shelf, found]
  | some message =>
    have recognized := List.find?_some found
    have exactText : raw = some (text message) := by simpa using recognized
    exact False.elim (unknown message exactText)

theorem attempt_ceiling_selects_reupload (reason : Reason) (attempt : Nat)
    (exhausted : maxAttempts ≤ attempt) :
    (shelf (some (text (messageFor reason attempt)))).action = .reupload := by
  rw [allowlisted_messages_round_trip]
  have noRoom := Nat.not_lt_of_ge exhausted
  cases reason <;> simp [messageFor, noRoom, permanentAdvice, action]

theorem retryable_advice_switches_to_reupload (reason : Reason) (before after : Nat)
    (retryable : permanentAdvice reason = false)
    (room : before < maxAttempts) (exhausted : maxAttempts ≤ after) :
    (shelf (some (text (messageFor reason before)))).action = .retry ∧
    (shelf (some (text (messageFor reason after)))).action = .reupload := by
  constructor
  · rw [allowlisted_messages_round_trip]
    simp [messageFor, room, action, retryable]
  · exact attempt_ceiling_selects_reupload reason after exhausted

example : classify [.providerBalance, .outputTruncated, .canonAnalysis] = .outputTruncated :=
  by decide
example : classify [.providerRejected, .providerBalance] = .providerRejected := by decide
example : classify [.canonAnalysis, .canonCheckpoint] = .canonCheckpoint := by decide
example : (shelf (some (publish [⟨some .providerBalance, "private"⟩] 2).2)).action = .retry :=
  by decide
example : (shelf (some (publish [⟨some .providerBalance, "private"⟩] 3).2)).notice =
    some .balanceAtCap := by decide
example : (shelf (some (publish [⟨some .storageUnavailable, "private"⟩] 3).2)).notice =
    some .exhausted := by decide
example : shelf (some (text .legacy)) = ⟨some .legacy, .retry⟩ := by decide
example : shelf (some "toString") = ⟨none, .retry⟩ := by decide
example : shelf (some "unrecognized stored message") = ⟨none, .retry⟩ := by decide

end PublicImport
