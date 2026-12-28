import Init

namespace WireReserve

inductive Json where
  | object (entries : List (String × Json))
  | sequence (entries : List Json)
  | string (text : String) (canonicalUuid : Option Nat := none)
  | unsigned (number : Nat)
  | null
  | otherScalar

abbrev Fields := List (String × Json)

inductive Layout where
  | named | derived
  deriving DecidableEq

def field (entries : Fields) (key : String) : Option Json :=
  (entries.find? fun entry => entry.1 == key).map Prod.snd

def orderedFields (layout : Layout) (keys : List String) : Json → Option (List Json)
  | .object entries =>
    if List.Perm (entries.map Prod.fst) keys then keys.mapM (field entries) else none
  | .sequence values =>
    if layout = .derived ∧ values.length = keys.length then some values else none
  | _ => none

theorem accepted_named_fields_are_exact (keys : List String) (json : Json) (values : List Json)
    (accepted : orderedFields .named keys json = some values) :
    ∃ entries, json = .object entries ∧ List.Perm (entries.map Prod.fst) keys := by
  cases json with
  | object entries =>
    by_cases exactKeys : List.Perm (entries.map Prod.fst) keys
    · exact ⟨entries, rfl, exactKeys⟩
    · simp [orderedFields, exactKeys] at accepted
  | sequence entries => simp [orderedFields] at accepted
  | string | unsigned | null | otherScalar => simp [orderedFields] at accepted

theorem duplicates_or_unknown_fields_reject (keys : List String) (entries : Fields)
    (known : keys.Nodup)
    (invalid : ¬(entries.map Prod.fst).Nodup ∨ ∃ key ∈ entries.map Prod.fst, key ∉ keys) :
    orderedFields .named keys (.object entries) = none := by
  by_cases exactKeys : List.Perm (entries.map Prod.fst) keys
  · rcases invalid with repeats | ⟨key, present, unknown⟩
    · exact False.elim (repeats (exactKeys.nodup_iff.mpr known))
    · exact False.elim (unknown (exactKeys.mem_iff.mp present))
  · simp [orderedFields, exactKeys]

theorem missing_field_rejects (keys : List String) (entries : Fields) (key : String)
    (required : key ∈ keys) (missing : key ∉ entries.map Prod.fst) :
    orderedFields .named keys (.object entries) = none := by
  have mismatch : ¬List.Perm (entries.map Prod.fst) keys :=
    fun exactKeys => missing (exactKeys.mem_iff.mpr required)
  simp [orderedFields, mismatch]

theorem field_is_order_independent (first second : Fields) (key : String)
    (ordered : List.Perm first second) (unique : (first.map Prod.fst).Nodup) :
    field first key = field second key := by
  induction ordered with
  | nil => rfl
  | cons entry permutation ih =>
    have tail := (List.nodup_cons.mp unique).2
    by_cases matchKey : entry.1 = key
    · simp [field, matchKey]
    · simpa [field, List.find?_cons, matchKey] using ih tail
  | swap left right tail =>
    have distinct : left.1 ≠ right.1 := by
      intro same
      have head := (List.nodup_cons.mp unique).1
      exact head (by simp [same])
    by_cases leftKey : left.1 = key <;> by_cases rightKey : right.1 = key
    · exact False.elim (distinct (leftKey.trans rightKey.symm))
    all_goals simp [field, leftKey, rightKey]
  | trans p q ih₁ ih₂ =>
    exact (ih₁ unique).trans (ih₂ ((p.map Prod.fst).nodup_iff.mp unique))

theorem named_field_permutations_preserve_decoding (keys : List String) (first second : Fields)
    (same : List.Perm first second) (unique : keys.Nodup) :
    orderedFields .named keys (.object first) = orderedFields .named keys (.object second) := by
  have order := same.map Prod.fst
  by_cases valid : List.Perm (first.map Prod.fst) keys
  · have other := order.symm.trans valid
    simp [orderedFields, valid, other]
    have reads : field first = field second :=
      funext (fun key => field_is_order_independent first second key same (valid.nodup_iff.mpr unique))
    rw [reads]
  · have other : ¬List.Perm (second.map Prod.fst) keys := fun fields => valid (order.trans fields)
    simp [orderedFields, valid, other]

def readString : Json → Option String
  | .string text _ => some text
  | _ => none

def readUuid : Json → Option Nat
  | .string _ canonical => canonical
  | _ => none

def readU64 : Json → Option Nat
  | .unsigned number => if number < 2 ^ 64 then some number else none
  | _ => none

structure Binding where
  contract : String
  profile : String
  profileHash : String
  budgetId : Nat
  deriving DecidableEq

structure Amount where
  attempts : Nat
  tokens : Nat
  costMicroCny : Nat
  deriving DecidableEq

structure Ack where
  binding : Binding
  attemptId : Nat
  ordinal : Nat
  reservation : Amount
  deriving DecidableEq

def bindingKeys : List String := ["contract", "profile", "profile_sha256", "budget_id"]
def amountKeys : List String := ["attempts", "tokens", "cost_micro_cny"]
def reserveKeys : List String := ["binding", "attempt_id", "ordinal", "reservation"]

def decodeBinding (layout : Layout) (json : Json) : Option Binding := do
  match (← orderedFields layout bindingKeys json) with
  | [contract, profile, hash, budget] =>
    return ⟨← readString contract, ← readString profile, ← readString hash, ← readUuid budget⟩
  | _ => none

def decodeAmount (layout : Layout) (json : Json) : Option Amount := do
  match (← orderedFields layout amountKeys json) with
  | [attempts, tokens, cost] => return ⟨← readU64 attempts, ← readU64 tokens, ← readU64 cost⟩
  | _ => none

theorem binding_with_failed_scalar_rejects (json contract profile hash budget : Json)
    (fields : orderedFields .named bindingKeys json = some [contract, profile, hash, budget])
    (invalid : readString contract = none ∨ readString profile = none ∨
      readString hash = none ∨ readUuid budget = none) :
    decodeBinding .named json = none := by
  rcases invalid with bad | bad | bad | bad <;>
    simp [decodeBinding, fields, bad, Option.bind_none]

theorem amount_with_failed_scalar_rejects (json attempts tokens cost : Json)
    (fields : orderedFields .named amountKeys json = some [attempts, tokens, cost])
    (invalid : readU64 attempts = none ∨ readU64 tokens = none ∨ readU64 cost = none) :
    decodeAmount .named json = none := by
  rcases invalid with bad | bad | bad <;> simp [decodeAmount, fields, bad, Option.bind_none]

structure ReserveParts where
  binding : Json
  attemptId : Json
  ordinal : Json
  reservation : Json

def reserveParts (layout : Layout) (json : Json) : Option ReserveParts := do
  match (← orderedFields layout reserveKeys json) with
  | [binding, attempt, ordinal, amount] => return ⟨binding, attempt, ordinal, amount⟩
  | _ => none

def decodeReserve (layout : Layout) (json : Json) : Option Ack := do
  let parts ← reserveParts layout json
  return ⟨← decodeBinding layout parts.binding, ← readUuid parts.attemptId,
    ← readU64 parts.ordinal, ← decodeAmount layout parts.reservation⟩

theorem reserve_root_rejects_positional_values (values : List Json) :
    decodeReserve .named (.sequence values) = none := rfl

theorem reserve_binding_rejects_positional_values (json attempt ordinal amount : Json) (values : List Json)
    (parts : reserveParts .named json = some ⟨.sequence values, attempt, ordinal, amount⟩) :
    decodeReserve .named json = none := by
  simp [decodeReserve, parts, decodeBinding, orderedFields]

theorem reserve_amount_rejects_positional_values (json binding attempt ordinal : Json) (values : List Json)
    (parts : reserveParts .named json = some ⟨binding, attempt, ordinal, .sequence values⟩) :
    decodeReserve .named json = none := by
  simp [decodeReserve, parts, decodeAmount, orderedFields, Option.bind_none]

theorem failed_reserve_scalar_rejects (json : Json) (parts : ReserveParts)
    (observed : reserveParts .named json = some parts)
    (invalid : readUuid parts.attemptId = none ∨ readU64 parts.ordinal = none) :
    decodeReserve .named json = none := by
  rcases invalid with badId | badOrdinal
  · simp [decodeReserve, observed, badId, Option.bind_none]
  ·
    simp [decodeReserve, observed, badOrdinal, Option.bind_none]

theorem failed_nested_decode_rejects (json : Json) (parts : ReserveParts)
    (observed : reserveParts .named json = some parts)
    (invalid : decodeBinding .named parts.binding = none ∨ decodeAmount .named parts.reservation = none) :
    decodeReserve .named json = none := by
  rcases invalid with bad | bad <;> simp [decodeReserve, observed, bad, Option.bind_none]

theorem reserve_decode_requires_all_three_named_slots (json : Json) (ack : Ack)
    (accepted : decodeReserve .named json = some ack) :
    ∃ parts root binding amount,
      reserveParts .named json = some parts ∧ json = .object root ∧
      List.Perm (root.map Prod.fst) reserveKeys ∧
      parts.binding = .object binding ∧ List.Perm (binding.map Prod.fst) bindingKeys ∧
      parts.reservation = .object amount ∧ List.Perm (amount.map Prod.fst) amountKeys := by
  cases h : reserveParts .named json with
  | none => simp [decodeReserve, h] at accepted
  | some parts =>
    cases root : orderedFields .named reserveKeys json with
    | none => simp [reserveParts, root] at h
    | some rootValues =>
      obtain ⟨rootEntries, rootShape, rootKeys⟩ := accepted_named_fields_are_exact _ _ _ root
      cases b : orderedFields .named bindingKeys parts.binding with
      | none => simp [decodeReserve, h, decodeBinding, b] at accepted
      | some bindingValues =>
        obtain ⟨bindingEntries, bindingShape, bindingNames⟩ :=
          accepted_named_fields_are_exact _ _ _ b
        cases a : orderedFields .named amountKeys parts.reservation with
        | none =>
          simp [decodeReserve, h, decodeAmount, a, Option.bind_none] at accepted
        | some amountValues =>
          obtain ⟨amountEntries, amountShape, amountNames⟩ :=
            accepted_named_fields_are_exact _ _ _ a
          exact ⟨parts, rootEntries, bindingEntries, amountEntries, rfl, rootShape, rootKeys,
            bindingShape, bindingNames, amountShape, amountNames⟩

def controlLimit : Nat := 4096

structure Envelope where
  status : Nat
  contentLength : Option Nat
  bodyBytes : Nat
  delivered : Bool
  json : Option Json
  receivedAt : Nat

def controlBody (response : Envelope) : Option Json :=
  if response.status = 200 ∧ response.contentLength.getD 0 ≤ controlLimit ∧
      response.bodyBytes ≤ controlLimit ∧ response.delivered then response.json
  else none

theorem decoded_envelope_requires_valid_status_sizes_and_delivery (response : Envelope) (json : Json)
    (accepted : controlBody response = some json) :
    response.status = 200 ∧ response.contentLength.getD 0 ≤ controlLimit ∧
    response.bodyBytes ≤ controlLimit ∧ response.delivered = true := by
  unfold controlBody at accepted
  split at accepted
  · assumption
  · contradiction

structure Expected where
  binding : Binding
  attemptId : Nat
  maxOrdinal : Nat
  quote : Amount
  deadline : Nat

def matchesGrant (request : Expected) (ack : Ack) (atTime : Nat) : Prop :=
  ack.binding = request.binding ∧ ack.attemptId = request.attemptId ∧
  0 < ack.ordinal ∧ ack.ordinal ≤ request.maxOrdinal ∧ ack.reservation = request.quote ∧
  atTime < request.deadline

instance (request : Expected) (ack : Ack) (atTime : Nat) :
    Decidable (matchesGrant request ack atTime) :=
  inferInstanceAs (Decidable (_ ∧ _ ∧ _ ∧ _ ∧ _ ∧ _))

theorem an_exact_quote_has_no_positive_cost_requirement (request : Expected) (ordinal atTime : Nat)
    (positive : 0 < ordinal) (within : ordinal ≤ request.maxOrdinal)
    (timely : atTime < request.deadline) :
    matchesGrant request ⟨request.binding, request.attemptId, ordinal, request.quote⟩ atTime :=
  ⟨rfl, rfl, positive, within, rfl, timely⟩

def grant (request : Expected) (response : Envelope) : Option Ack := do
  let json ← controlBody response
  let ack ← decodeReserve .named json
  if matchesGrant request ack response.receivedAt then some ack else none

theorem grant_requires_timely_exact_ack (request : Expected) (response : Envelope) (ack : Ack)
    (accepted : grant request response = some ack) :
    matchesGrant request ack response.receivedAt ∧
      ∃ json, controlBody response = some json ∧ decodeReserve .named json = some ack := by
  cases h : controlBody response with
  | none => simp [grant, h] at accepted
  | some json =>
    cases d : decodeReserve .named json with
    | none => simp [grant, h, d] at accepted
    | some received =>
      by_cases good : matchesGrant request received response.receivedAt
      · simp [grant, h, d, good] at accepted
        subst ack
        exact ⟨good, json, rfl, d⟩
      · simp [grant, h, d, good] at accepted

theorem any_identity_amount_or_deadline_failure_denies_grant
    (request : Expected) (response : Envelope) (ack : Ack) (json : Json)
    (body : controlBody response = some json) (decoded : decodeReserve .named json = some ack)
    (rejected : ack.binding ≠ request.binding ∨ ack.attemptId ≠ request.attemptId ∨
      ack.ordinal = 0 ∨ request.maxOrdinal < ack.ordinal ∨ ack.reservation ≠ request.quote ∨
      request.deadline ≤ response.receivedAt) :
    grant request response = none := by
  have mismatch : ¬matchesGrant request ack response.receivedAt := by
    intro permitted
    obtain ⟨binding, attempt, positive, ordinal, amount, timely⟩ := permitted
    rcases rejected with wrong | wrong | wrong | wrong | wrong | wrong <;> first | contradiction | omega
  simp [grant, body, decoded, mismatch]

inductive Route where
  | chat | stream | embedding
  deriving DecidableEq

structure Attempt where
  route : Route
  ready : Bool
  budgeted : Bool
  requestBytes : Nat
  startedAt : Nat

structure Dispatch where
  reservePosts : Nat := 0
  provider : Option Route := none
  deriving DecidableEq

def tryDispatch (attempt : Attempt) (expected : Expected) (response : Envelope) : Dispatch :=
  if !attempt.ready then {}
  else if !attempt.budgeted then { provider := some attempt.route }
  else if attempt.requestBytes > controlLimit || attempt.startedAt ≥ expected.deadline then {}
  else ⟨1, if (grant expected response).isSome then some attempt.route else none⟩

theorem rejected_ack_makes_one_reserve_and_no_dispatch
    (attempt : Attempt) (expected : Expected) (response : Envelope)
    (ready : attempt.ready = true) (budgeted : attempt.budgeted = true)
    (size : attempt.requestBytes ≤ controlLimit) (early : attempt.startedAt < expected.deadline)
    (rejected : grant expected response = none) :
    tryDispatch attempt expected response = ⟨1, none⟩ := by
  simp [tryDispatch, ready, budgeted, Nat.not_lt_of_ge size, Nat.not_le_of_lt early, rejected]

theorem budgeted_dispatch_requires_decoded_grant
    (attempt : Attempt) (expected : Expected) (response : Envelope) (route : Route)
    (budgeted : attempt.budgeted = true)
    (dispatched : (tryDispatch attempt expected response).provider = some route) :
    (tryDispatch attempt expected response).reservePosts = 1 ∧
    ∃ ack, grant expected response = some ack ∧ matchesGrant expected ack response.receivedAt := by
  by_cases ready : attempt.ready
  · by_cases limited : attempt.requestBytes > controlLimit || attempt.startedAt ≥ expected.deadline
    · simp [tryDispatch, ready, budgeted, limited] at dispatched
    · cases h : grant expected response with
      | none => simp [tryDispatch, ready, budgeted, limited, h] at dispatched
      | some ack =>
        exact ⟨by simp [tryDispatch, ready, budgeted, limited], ack, rfl,
          (grant_requires_timely_exact_ack expected response ack h).1⟩
  · simp [tryDispatch, ready] at dispatched

theorem recognized_grant_dispatches_once
    (attempt : Attempt) (expected : Expected) (response : Envelope) (json : Json) (ack : Ack)
    (ready : attempt.ready = true) (budgeted : attempt.budgeted = true)
    (size : attempt.requestBytes ≤ controlLimit) (early : attempt.startedAt < expected.deadline)
    (body : controlBody response = some json) (decoded : decodeReserve .named json = some ack)
    (recognized : matchesGrant expected ack response.receivedAt) :
    tryDispatch attempt expected response = ⟨1, some attempt.route⟩ := by
  simp [tryDispatch, ready, budgeted, Nat.not_lt_of_ge size, Nat.not_le_of_lt early,
    grant, body, decoded, recognized]

theorem ordinary_ready_attempt_does_not_reserve
    (attempt : Attempt) (expected : Expected) (response : Envelope)
    (ready : attempt.ready = true) (ordinary : attempt.budgeted = false) :
    tryDispatch attempt expected response = ⟨0, some attempt.route⟩ := by
  simp [tryDispatch, ready, ordinary]

structure Usage where
  model : String
  inputTokens : Nat
  outputTokens : Nat
  cachedInputTokens : Option Nat
  deriving DecidableEq

structure Settlement where
  binding : Binding
  attemptId : Nat
  usage : Usage
  deriving DecidableEq

def decodeCachedInput : Json → Option (Option Nat)
  | .null => some none
  | other => (readU64 other).map some

def usageRequired : List String := ["model", "input_tokens", "output_tokens"]
def usageKeys : List String := usageRequired ++ ["cached_input_tokens"]
def settlementKeys : List String := ["binding", "attempt_id", "usage"]

def usageFields (json : Json) : Option (List Json) :=
  (orderedFields .derived usageKeys json).orElse fun () =>
    (orderedFields .named usageRequired json).map (· ++ [.null])

def decodeUsage (json : Json) : Option Usage := do
  match (← usageFields json) with
  | [model, input, output, cached] =>
    return ⟨← readString model, ← readU64 input, ← readU64 output, ← decodeCachedInput cached⟩
  | _ => none

def decodeSettlement (json : Json) : Option Settlement := do
  match (← orderedFields .derived settlementKeys json) with
  | [binding, attempt, usage] =>
    return ⟨← decodeBinding .derived binding, ← readUuid attempt, ← decodeUsage usage⟩
  | _ => none

def settles (expected : Settlement) (response : Envelope) : Bool :=
  ((controlBody response).bind decodeSettlement) == some expected

def binding : Binding :=
  ⟨"llm-diagnostic-budget-v2", "four-layer-journey-diagnostic-v4",
    "0000000000000000000000000000000000000000000000000000000000000001", 1⟩
def amount : Amount := ⟨1, 8192, 0⟩
def expected : Expected := ⟨binding, 2, 3, amount, 10⟩
def acknowledgement : Ack := ⟨binding, 2, 1, amount⟩

def bindingEntries : Fields :=
  [("contract", .string binding.contract), ("profile", .string binding.profile),
   ("profile_sha256", .string binding.profileHash), ("budget_id", .string "00000000-0000-4000-8000-000000000001" (some 1))]
def amountEntries : Fields :=
  [("attempts", .unsigned 1), ("tokens", .unsigned 8192), ("cost_micro_cny", .unsigned 0)]

def reserveEntries (bindingJson amountJson : Json) : Fields :=
  [("binding", bindingJson), ("attempt_id", .string "00000000-0000-4000-8000-000000000002" (some 2)),
   ("ordinal", .unsigned 1), ("reservation", amountJson)]

def namedAck : Json := .object (reserveEntries (.object bindingEntries) (.object amountEntries))

def responseWith (json : Json) : Envelope := ⟨200, none, 100, true, some json, 9⟩
def attemptFor (route : Route) : Attempt := ⟨route, true, true, 100, 1⟩

example : decodeReserve .named (.object (reserveEntries
    (.object bindingEntries.reverse) (.object amountEntries.reverse)).reverse) =
    some acknowledgement := by decide
example : (tryDispatch (attemptFor .chat) expected (responseWith namedAck),
    tryDispatch (attemptFor .stream) expected (responseWith namedAck),
    tryDispatch (attemptFor .embedding) expected (responseWith namedAck)) =
    (⟨1, some .chat⟩, ⟨1, some .stream⟩, ⟨1, some .embedding⟩) := by decide
example : tryDispatch (attemptFor .chat) expected { responseWith namedAck with receivedAt := 10 } =
    ⟨1, none⟩ := by decide

def positionalAck : Json :=
  .sequence ((reserveEntries (.object bindingEntries) (.object amountEntries)).map Prod.snd)
def positionalBindingAck : Json :=
  .object (reserveEntries (.sequence (bindingEntries.map Prod.snd)) (.object amountEntries))
def positionalAmountAck : Json :=
  .object (reserveEntries (.object bindingEntries) (.sequence (amountEntries.map Prod.snd)))

example : decodeReserve .derived positionalAck = some acknowledgement := by decide
example : decodeReserve .derived positionalBindingAck = some acknowledgement := by decide
example : decodeReserve .derived positionalAmountAck = some acknowledgement := by decide
example : tryDispatch (attemptFor .chat) expected (responseWith positionalAck) = ⟨1, none⟩ :=
  by decide
example : tryDispatch (attemptFor .stream) expected (responseWith positionalBindingAck) = ⟨1, none⟩ :=
  by decide
example : tryDispatch (attemptFor .embedding) expected (responseWith positionalAmountAck) = ⟨1, none⟩ :=
  by decide

example : tryDispatch (attemptFor .chat) expected (responseWith (.object
    (("ordinal", .unsigned 1) :: reserveEntries (.object bindingEntries) (.object amountEntries)))) =
    ⟨1, none⟩ := by decide
example : tryDispatch (attemptFor .chat) expected (responseWith (.object
    [("binding", .object bindingEntries), ("attempt_id", .string "not-a-uuid"),
     ("ordinal", .unsigned 1), ("reservation", .object amountEntries)])) = ⟨1, none⟩ := by decide

def positionalSettlement : Json :=
  .sequence [.sequence (bindingEntries.map Prod.snd), .string "00000000-0000-4000-8000-000000000002" (some 2),
    .sequence [.string "model", .unsigned 5, .unsigned 0, .null]]

example : settles ⟨binding, 2, ⟨"model", 5, 0, none⟩⟩ (responseWith positionalSettlement) = true :=
  by decide

def migratedCostAllowed (microCny : Nat) : Prop := microCny ≤ 4292608

example : migratedCostAllowed amount.costMicroCny := by
  change 0 ≤ 4292608
  decide

end WireReserve
