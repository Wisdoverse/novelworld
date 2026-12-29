import Init

namespace BudgetLedger

structure Amount where
  attempts : Nat
  tokens : Nat
  microCny : Nat
  deriving DecidableEq

def zero : Amount := ⟨0, 0, 0⟩

def add (a b : Amount) : Amount :=
  ⟨a.attempts + b.attempts, a.tokens + b.tokens, a.microCny + b.microCny⟩

def sub (a b : Amount) : Amount :=
  ⟨a.attempts - b.attempts, a.tokens - b.tokens, a.microCny - b.microCny⟩

def within (a b : Amount) : Prop :=
  a.attempts ≤ b.attempts ∧ a.tokens ≤ b.tokens ∧ a.microCny ≤ b.microCny

instance (a b : Amount) : Decidable (within a b) := inferInstanceAs (Decidable (_ ∧ _ ∧ _))

structure Pricing where
  model : Nat
  inputCeiling : Nat
  outputCeiling : Nat
  inputRate : Nat
  outputRate : Nat
  embedding : Bool
  deriving DecidableEq

def consumption (price : Pricing) (input output : Nat) : Amount :=
  ⟨1, input + output, input * price.inputRate + output * price.outputRate⟩

def quote (price : Pricing) (limit : Nat) : Amount :=
  consumption price price.inputCeiling limit

theorem usage_within_quote (price : Pricing) (limit input output : Nat)
    (hi : input ≤ price.inputCeiling) (ho : output ≤ limit) :
    within (consumption price input output) (quote price limit) := by
  refine ⟨show 1 ≤ 1 from Nat.le_refl _, Nat.add_le_add hi ho, ?_⟩
  exact Nat.add_le_add (Nat.mul_le_mul_right _ hi) (Nat.mul_le_mul_right _ ho)

structure Usage where
  model : Nat
  input : Nat
  output : Nat
  cachedInput : Option Nat
  deriving DecidableEq

def validUsage (p : Pricing) (limit : Nat) (usage : Usage) : Prop :=
  usage.model = p.model ∧ usage.input ≤ p.inputCeiling ∧ usage.output ≤ limit ∧
  (usage.cachedInput.getD 0) ≤ usage.input

instance (p : Pricing) (limit : Nat) (usage : Usage) : Decidable (validUsage p limit usage) :=
  inferInstanceAs (Decidable (_ ∧ _ ∧ _ ∧ _))

structure Receipt where
  id : Nat
  price : Pricing
  limit : Nat
  settled : Option Usage := none
  deriving DecidableEq

def Receipt.charge (receipt : Receipt) : Amount :=
  match receipt.settled with
  | none => quote receipt.price receipt.limit
  | some usage => consumption receipt.price usage.input usage.output

def total : List Receipt → Amount
  | [] => zero
  | receipt :: rest => add receipt.charge (total rest)

def findReceipt (id : Nat) : List Receipt → Option Receipt
  | [] => none
  | receipt :: rest => if receipt.id = id then some receipt else findReceipt id rest

def replaceReceipt (id : Nat) (replacement : Receipt) : List Receipt → List Receipt
  | [] => []
  | receipt :: rest =>
    if receipt.id = id then replacement :: rest
    else receipt :: replaceReceipt id replacement rest

theorem attempts_eq_receipts (rows : List Receipt) : (total rows).attempts = rows.length := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    cases h : row.settled <;> simp [total, add, Receipt.charge, h, quote, consumption, ih] <;> omega

theorem replacement_found (rows : List Receipt) (id : Nat) (old replacement : Receipt)
    (found : findReceipt id rows = some old) (same : replacement.id = old.id) :
    findReceipt id (replaceReceipt id replacement rows) = some replacement := by
  induction rows with
  | nil => simp [findReceipt] at found
  | cons row rest ih =>
    by_cases h : row.id = id
    · simp [findReceipt, h] at found
      subst old
      simp [replaceReceipt, findReceipt, h, same]
    · simp [findReceipt, replaceReceipt, h] at found ⊢
      exact ih found

theorem replacement_accounting (rows : List Receipt) (id : Nat) (old replacement : Receipt)
    (found : findReceipt id rows = some old) :
    within old.charge (total rows) ∧
    total (replaceReceipt id replacement rows) = add (sub (total rows) old.charge) replacement.charge := by
  induction rows with
  | nil => simp [findReceipt] at found
  | cons row rest ih =>
    by_cases h : row.id = id
    · simp [findReceipt, h] at found
      subst old
      simp [replaceReceipt, h, total]
      constructor
      · simp [within, add, Nat.le_add_right]
      · simp [add, sub, Nat.add_comm]
    · have hfound : findReceipt id rest = some old := by simpa [findReceipt, h] using found
      obtain ⟨bound, equation⟩ := ih hfound
      simp [replaceReceipt, h, total, equation]
      obtain ⟨ha, ht, hc⟩ := bound
      constructor
      · simp only [within, add]
        omega
      · simp only [add, sub]
        congr 1 <;> omega

structure Registration where
  binding : Nat
  expiry : Nat
  limit : Amount
  pricing : Nat → Option Pricing

structure Ledger where
  sealed : Bool := false
  receipts : List Receipt := []
  deriving DecidableEq

inductive Request where
  | reserve (id operation outputLimit now : Nat)
  | settle (id : Nat) (usage : Usage)
  | seal

inductive Result where
  | reserved (ordinal : Nat) (amount : Amount)
  | settled | sealed | invalid | closed | conflict | exhausted | notFound
  deriving DecidableEq

def step (reg : Registration) (ledger : Ledger) (scope : Nat) (request : Request) :
    Ledger × Result :=
  if scope ≠ reg.binding then (ledger, .invalid) else
  match request with
  | .seal => ({ ledger with sealed := true }, .sealed)
  | .reserve id operation limit now =>
    match reg.pricing operation with
    | none => (ledger, .invalid)
    | some price =>
      if price.embedding ≠ decide (limit = 0) || limit > price.outputCeiling then
        (ledger, .invalid)
      else if (findReceipt id ledger.receipts).isSome then (ledger, .conflict)
      else if ledger.sealed || now ≥ reg.expiry then (ledger, .closed)
      else
        let receipt : Receipt := ⟨id, price, limit, none⟩
        let charged := add receipt.charge (total ledger.receipts)
        if within charged reg.limit then
          ({ ledger with receipts := receipt :: ledger.receipts },
           .reserved charged.attempts receipt.charge)
        else (ledger, .exhausted)
  | .settle id usage =>
    match findReceipt id ledger.receipts with
    | none => (ledger, .notFound)
    | some receipt =>
      match receipt.settled with
      | some previous =>
        if previous = usage then (ledger, .settled) else (ledger, .conflict)
      | none =>
        if validUsage receipt.price receipt.limit usage then
          let replacement := { receipt with settled := some usage }
          ({ ledger with receipts := replaceReceipt id replacement ledger.receipts }, .settled)
        else (ledger, .invalid)

theorem reserve_records_full_quote (reg : Registration) (ledger : Ledger)
    (id operation limit now : Nat) (price : Pricing)
    (priced : reg.pricing operation = some price)
    (shape : price.embedding = decide (limit = 0)) (bounded : limit ≤ price.outputCeiling)
    (fresh : findReceipt id ledger.receipts = none) (openLedger : ledger.sealed = false)
    (early : now < reg.expiry) (fits : within (add (quote price limit) (total ledger.receipts)) reg.limit) :
    let next := step reg ledger reg.binding (.reserve id operation limit now)
    let receipt : Receipt := ⟨id, price, limit, none⟩
    next.2 = .reserved ((total ledger.receipts).attempts + 1) (quote price limit) ∧
    findReceipt id next.1.receipts = some receipt ∧
    total next.1.receipts = add (quote price limit) (total ledger.receipts) := by
  simp [step, priced, shape, Nat.not_lt_of_ge bounded, fresh, openLedger,
    Nat.not_le_of_lt early, Receipt.charge, fits]
  simp [findReceipt, total, Receipt.charge, add, quote, consumption, Nat.add_comm]

theorem fresh_reserve_closes_after_seal_or_expiry (reg : Registration) (ledger : Ledger)
    (id operation limit now : Nat) (price : Pricing)
    (priced : reg.pricing operation = some price)
    (shape : price.embedding = decide (limit = 0)) (bounded : limit ≤ price.outputCeiling)
    (fresh : findReceipt id ledger.receipts = none)
    (closed : ledger.sealed = true ∨ now ≥ reg.expiry) :
    step reg ledger reg.binding (.reserve id operation limit now) = (ledger, .closed) := by
  rcases closed with sealed | expired <;>
    simp [step, Nat.not_lt_of_ge bounded, *]

theorem settled_replay_and_conflict (reg : Registration) (ledger : Ledger)
    (id : Nat) (previous next : Usage) (receipt : Receipt)
    (found : findReceipt id ledger.receipts = some receipt)
    (settled : receipt.settled = some previous) :
    step reg ledger reg.binding (.settle id next) =
      (ledger, if previous = next then .settled else .conflict) := by
  by_cases h : previous = next <;> simp [step, found, settled, h]

theorem first_settlement_replays_without_change (reg : Registration) (ledger : Ledger)
    (id : Nat) (usage : Usage) (receipt : Receipt)
    (found : findReceipt id ledger.receipts = some receipt)
    (unsettled : receipt.settled = none) (valid : validUsage receipt.price receipt.limit usage) :
    let saved := (step reg ledger reg.binding (.settle id usage)).1
    step reg saved reg.binding (.settle id usage) = (saved, .settled) := by
  let cleared := { receipt with settled := some usage }
  have newly := replacement_found ledger.receipts id receipt cleared found rfl
  simp [step, found, unsettled, valid, cleared] at newly ⊢
  simp [newly]

theorem settle_exact_refund (reg : Registration) (ledger : Ledger) (id : Nat) (usage : Usage)
    (receipt : Receipt) (found : findReceipt id ledger.receipts = some receipt)
    (unsettled : receipt.settled = none) (valid : validUsage receipt.price receipt.limit usage) :
    let next := step reg ledger reg.binding (.settle id usage)
    let old := total ledger.receipts
    let used := consumption receipt.price usage.input usage.output
    next.2 = .settled ∧
    (total next.1.receipts).attempts = old.attempts ∧
    (total next.1.receipts).tokens = old.tokens - (receipt.charge.tokens - used.tokens) ∧
    (total next.1.receipts).microCny = old.microCny - (receipt.charge.microCny - used.microCny) := by
  let replacement := { receipt with settled := some usage }
  obtain ⟨bound, equation⟩ := replacement_accounting ledger.receipts id receipt replacement found
  have withinQuote := usage_within_quote receipt.price receipt.limit usage.input usage.output valid.2.1 valid.2.2.1
  simp [step, found, unsettled, valid]
  change (total (replaceReceipt id replacement ledger.receipts)).attempts = _ ∧ _ ∧ _
  rw [equation]
  obtain ⟨ba, bt, bc⟩ := bound
  obtain ⟨_, ut, uc⟩ := withinQuote
  simp only [Receipt.charge, unsettled, quote, consumption] at ba bt bc ut uc
  simp only [add, sub, replacement, Receipt.charge, unsettled, quote, consumption]
  omega

theorem step_preserves_limits (reg : Registration) (ledger : Ledger) (scope : Nat)
    (request : Request) (before : within (total ledger.receipts) reg.limit) :
    within (total (step reg ledger scope request).1.receipts) reg.limit := by
  by_cases binding : scope = reg.binding
  · subst scope
    cases request with
    | «seal» => simpa [step] using before
    | reserve id operation limit now =>
      cases p : reg.pricing operation with
      | none => simpa [step, p] using before
      | some price =>
        simp [step, p]
        split
        · exact before
        split
        · exact before
        split
        · exact before
        split
        · assumption
        · exact before
    | settle id usage =>
      cases h : findReceipt id ledger.receipts with
      | none => simpa [step, h] using before
      | some receipt =>
        cases status : receipt.settled with
        | some previous =>
          by_cases eq : previous = usage <;> simpa [step, h, status, eq] using before
        | none =>
          by_cases valid : validUsage receipt.price receipt.limit usage
          · obtain ⟨_, ha, ht, hc⟩ := settle_exact_refund reg ledger id usage receipt h status valid
            unfold within at before ⊢
            rw [ha, ht, hc]
            omega
          · simpa [step, h, status, valid] using before
  · simpa [step, binding] using before

def run (reg : Registration) : Ledger → List (Nat × Request) → Ledger
  | ledger, [] => ledger
  | ledger, (scope, action) :: rest => run reg (step reg ledger scope action).1 rest

theorem history_conserves_charge (reg : Registration) (history : List (Nat × Request)) :
    within (total (run reg {} history).receipts) reg.limit ∧
    (total (run reg {} history).receipts).attempts = (run reg {} history).receipts.length := by
  have preserve (ledger : Ledger) (bound : within (total ledger.receipts) reg.limit) :
      within (total (run reg ledger history).receipts) reg.limit := by
    induction history generalizing ledger with
    | nil => exact bound
    | cons item rest ih =>
      exact ih _ (step_preserves_limits reg ledger item.1 item.2 bound)
  exact ⟨preserve {} (by simp [within, total, zero]), attempts_eq_receipts _⟩

def acknowledgement (delivered : Bool) (outcome : Option Result) : Option Result :=
  if delivered then outcome else none

theorem absent_acknowledgement_can_hide_a_committed_quote
    (reg : Registration) (ledger : Ledger) (id operation limit now : Nat) (price : Pricing)
    (priced : reg.pricing operation = some price)
    (shape : price.embedding = decide (limit = 0)) (bounded : limit ≤ price.outputCeiling)
    (fresh : findReceipt id ledger.receipts = none) (openLedger : ledger.sealed = false)
    (early : now < reg.expiry) (fits : within (add (quote price limit) (total ledger.receipts)) reg.limit) :
    let next := step reg ledger reg.binding (.reserve id operation limit now)
    next.2 = .reserved ((total ledger.receipts).attempts + 1) (quote price limit) ∧
      acknowledgement false (some next.2) = acknowledgement false none ∧
      acknowledgement true (some next.2) = some next.2 ∧
      total next.1.receipts = add (quote price limit) (total ledger.receipts) ∧
      within (total ledger.receipts) reg.limit ∧ within (total next.1.receipts) reg.limit := by
  obtain ⟨reservedResult, _, charged⟩ :=
    reserve_records_full_quote reg ledger id operation limit now price priced shape bounded
      fresh openLedger early fits
  have before : within (total ledger.receipts) reg.limit := by
    simp only [within, add] at fits ⊢
    refine ⟨?_, ?_, ?_⟩ <;> omega
  exact ⟨reservedResult, rfl, rfl, charged, before, charged.symm ▸ fits⟩

def examplePrice : Pricing := ⟨7, 100, 8, 0, 0, true⟩
def exampleRegistration : Registration :=
  ⟨1, 10, ⟨2, 200, 0⟩, fun operation => if operation = 0 then some examplePrice else none⟩

def reserved : Ledger := (step exampleRegistration {} 1 (.reserve 9 0 0 9)).1
def exampleUsage : Usage := ⟨7, 40, 0, some 12⟩

example : total reserved.receipts = ⟨1, 100, 0⟩ := by decide
example : (step exampleRegistration {} 1 (.reserve 9 0 0 10)).2 = .closed := by decide
example : (step exampleRegistration reserved 1 (.reserve 9 0 0 10)).2 = .conflict := by decide
example : (step exampleRegistration reserved 2 (.settle 9 exampleUsage)).2 = .invalid := by decide
example : (step exampleRegistration reserved 1 (.settle 9 { exampleUsage with model := 8 })).2 =
    .invalid := by decide
example : total (run exampleRegistration reserved
    [(1, .seal), (1, .settle 9 exampleUsage), (1, .settle 9 exampleUsage)]).receipts = ⟨1, 40, 0⟩ :=
  by decide

def paidRegistration : Registration :=
  ⟨1, 10, ⟨2, 200, 500⟩,
   fun _ => some { examplePrice with embedding := false, inputRate := 2, outputRate := 3 }⟩

example : total (run paidRegistration {}
    [(1, .reserve 9 0 8 9), (1, .settle 9 { exampleUsage with output := 4 }),
     (1, .settle 9 { exampleUsage with output := 4 })]).receipts = ⟨1, 44, 92⟩ := by decide

-- An acquisition canceled before any step also has no acknowledged result.
-- The same observation can hide a successful charge.
example :
    let initial : Ledger := {}
    let committed := step exampleRegistration initial 1 (.reserve 9 0 0 9)
    acknowledgement false (some committed.2) = acknowledgement false none ∧
      committed.2 ≠ .exhausted ∧
      (total initial.receipts).attempts = 0 ∧ (total committed.1.receipts).attempts = 1 :=
  by decide

end BudgetLedger
