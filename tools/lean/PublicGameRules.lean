import Init

namespace PublicGameRules

inductive Rejection where
  | exhausted | unavailableAtProgress | sourcesUnavailable
  | seriesSourcePending | seriesBackgroundPending | canonUnavailable
  deriving DecidableEq

def rejectionPair : Rejection → Nat × String
  | .exhausted => (422, "game_rule_generation_exhausted")
  | .unavailableAtProgress => (422, "game_rules_unavailable_at_progress")
  | .sourcesUnavailable => (422, "game_rule_sources_unavailable")
  | .seriesSourcePending => (409, "series_rule_source_unavailable")
  | .seriesBackgroundPending => (409, "series_background_pending")
  | .canonUnavailable => (409, "canon_unavailable")

def rejections : List Rejection :=
  [.exhausted, .unavailableAtProgress, .sourcesUnavailable,
    .seriesSourcePending, .seriesBackgroundPending, .canonUnavailable]

inductive RetryHeader where
  | missing | invalid | decoded (seconds : Nat)
  deriving DecidableEq

def positiveDelay : RetryHeader → Option Nat
  | .decoded seconds => if seconds > 0 then some seconds else none
  | _ => none

structure Response where
  status : Nat
  code : Option String
  retry : RetryHeader
  detail : Option String := none

inductive Failure where
  | unavailable
  | inProgress (delay : Nat)
  | rejected (error : Rejection)
  deriving DecidableEq

def conflictDelay (response : Response) : Option Nat :=
  if response.status = 409 then positiveDelay response.retry else none

def recognized (response : Response) : Option Rejection :=
  rejections.find? fun reason =>
    let pair := rejectionPair reason
    response.status == pair.1 && response.code == some pair.2

def classify (response : Response) : Failure :=
  match conflictDelay response with
  | some seconds => .inProgress seconds
  | none => (recognized response).elim .unavailable .rejected

structure PublicError where
  status : Nat
  code : String
  retry : Option Nat := none
  deriving DecidableEq

def publish (failure : Failure) : PublicError :=
  match failure with
  | .unavailable => ⟨503, "service_unavailable", none⟩
  | .inProgress delay => ⟨409, "game_rule_generation_in_progress", some delay⟩
  | .rejected reason =>
    let pair := rejectionPair reason
    ⟨pair.1, pair.2, none⟩

theorem positive_conflict_hint_precedes_every_body (code detail : Option String) (delay : Nat)
    (positive : delay > 0) :
    classify ⟨409, code, .decoded delay, detail⟩ = .inProgress delay := by
  simp [classify, conflictDelay, positiveDelay, positive]

theorem exact_rejection_pairs_are_recognized (error : Rejection) :
    classify ⟨(rejectionPair error).1, some (rejectionPair error).2, .missing, none⟩ =
      .rejected error := by
  cases error <;> decide

theorem typed_rejection_needs_matching_status_and_code (response : Response) (error : Rejection)
    (classified : classify response = .rejected error) :
    response.status = (rejectionPair error).1 ∧ response.code = some (rejectionPair error).2 := by
  cases hint : conflictDelay response with
  | some seconds => simp [classify, hint] at classified
  | none =>
    cases matched : recognized response with
    | none => simp [classify, hint, matched] at classified
    | some found =>
      simp [classify, hint, matched] at classified
      subst found
      have matchedFields := List.find?_some matched
      simpa using matchedFields

theorem published_retry_iff_positive_conflict_delay (response : Response) (delay : Nat) :
    (publish (classify response)).retry = some delay ↔
      response.status = 409 ∧ response.retry = .decoded delay ∧ 0 < delay := by
  by_cases conflict : response.status = 409
  · cases h : response.retry with
    | missing | invalid =>
      cases found : recognized response <;>
        simp [classify, conflictDelay, conflict, positiveDelay, h, found, publish]
    | decoded seconds =>
      by_cases positive : 0 < seconds
      · simp [classify, conflictDelay, conflict, positiveDelay, h, publish, positive]
        omega
      · cases found : recognized response <;>
          simp [classify, conflictDelay, conflict, positiveDelay, h, positive, found, publish] <;> omega
  · cases found : recognized response <;> simp [classify, conflictDelay, conflict, found, publish]

theorem typed_public_response_keeps_stable_pair (response : Response) (error : Rejection)
    (classified : classify response = .rejected error) :
    let sent := publish (classify response)
    sent.status = response.status ∧ some sent.code = response.code ∧ sent.retry = none := by
  obtain ⟨status, code⟩ := typed_rejection_needs_matching_status_and_code response error classified
  simp [classified, publish, status, code]

theorem private_detail_does_not_change_public_response (response : Response) (replacement : Option String) :
    publish (classify { response with detail := replacement }) = publish (classify response) :=
  rfl

example : publish (classify ⟨409, some "series_rule_source_unavailable", .decoded 5, none⟩) =
    ⟨409, "game_rule_generation_in_progress", some 5⟩ := by decide
example : (classify ⟨409, some "series_rule_source_unavailable", .decoded 0, none⟩,
    classify ⟨409, some "series_rule_source_unavailable", .invalid, none⟩,
    classify ⟨409, some "series_rule_source_unavailable", .missing, none⟩) =
    (.rejected .seriesSourcePending, .rejected .seriesSourcePending,
      .rejected .seriesSourcePending) := by decide
example : publish (classify ⟨409, some "unrecognized_code", .missing, none⟩) =
    ⟨503, "service_unavailable", none⟩ := by decide
example : publish (classify ⟨422, some "series_rule_source_unavailable", .decoded 8, none⟩) =
    ⟨503, "service_unavailable", none⟩ := by decide
example : publish (classify ⟨422, some "game_rule_sources_unavailable", .decoded 13, none⟩) =
    ⟨422, "game_rule_sources_unavailable", none⟩ := by decide

end PublicGameRules
