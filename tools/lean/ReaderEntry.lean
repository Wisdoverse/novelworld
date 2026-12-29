import Init

namespace ReaderEntry

inductive Mode where
  | narrative | advanced
  deriving DecidableEq, Repr

structure SeriesBinding where
  seriesId : Nat
  revision : Nat
  deriving DecidableEq, Repr

structure Binding where
  canon : Nat
  schema : Nat
  prompt : Nat
  series : Option SeriesBinding
  deriving DecidableEq, Repr

structure Template where
  binding : Binding
  attributes : List Nat
  minimum : Int
  maximum : Int
  budget : Int
  deriving DecidableEq, Repr

abbrev Scores := List (Nat × Option Int)

def integerInRange (rules : Template) (scores : Scores) (key : Nat) : Bool :=
  match scores.find? (fun row => row.1 == key) with
  | some (_, some value) => decide (rules.minimum ≤ value ∧ value ≤ rules.maximum)
  | _ => false

def total (scores : Scores) : Option Int :=
  scores.foldlM (fun sum row => row.2.map (sum + ·)) 0

def validAllocation (rules : Template) (scores : Scores) : Bool :=
  scores.length == rules.attributes.length &&
    rules.attributes.all (integerInRange rules scores) &&
    total scores == some rules.budget

structure Form where
  mode : Mode
  pending : Bool
  timelineLocked : Bool
  template : Option Template
  scores : Scores
  location : Option Nat
  deriving DecidableEq, Repr

inductive Rules where
  | narrative
  | advanced (binding : Binding) (scores : Scores)
  deriving DecidableEq, Repr

structure Submission where
  location : Option Nat
  rules : Rules
  deriving DecidableEq, Repr

def advancedReady (s : Form) : Bool :=
  match s.mode with
  | .narrative => true
  | .advanced => (s.template.map (fun rules => validAllocation rules s.scores)).getD false

def canSubmit (s : Form) : Bool :=
  !(s.pending || s.timelineLocked) && advancedReady s

def disabled (s : Form) : Bool :=
  !canSubmit s

def submissionRules (s : Form) : Rules :=
  match s.mode, s.template with
  | .advanced, some rules => .advanced rules.binding s.scores
  | _, _ => .narrative

def nativeSubmit (s : Form) : Option Submission :=
  if canSubmit s then some ⟨s.location, submissionRules s⟩ else none

def requestSubmit (s : Form) (constraintsValid noValidate : Bool) : Option Submission :=
  if constraintsValid || noValidate then nativeSubmit s else none

theorem native_constraints_cannot_bypass_handler
    (submitted : requestSubmit s constraintsValid noValidate = some result) :
    nativeSubmit s = some result := by
  unfold requestSubmit at submitted
  split at submitted
  · exact submitted
  · contradiction

def oldHandler (s : Form) : Option Submission :=
  if s.pending || s.timelineLocked then none else some ⟨s.location, submissionRules s⟩

def initialLocation (locations : List Nat) : Option Nat := locations.head?

def normalizeLocation (location : Option Nat) (locations : List Nat) : Option Nat :=
  match location with
  | none => none
  | some id => if id ∈ locations then location else locations.head?

theorem disabled_matches_handler :
    disabled s = true ↔ nativeSubmit s = none := by
  cases can : canSubmit s <;> simp [disabled, nativeSubmit, can]

theorem advanced_submission_matches_template (advanced : s.mode = .advanced)
    (submitted : nativeSubmit s = some result) :
    ∃ rules, s.template = some rules ∧ s.pending = false ∧ s.timelineLocked = false ∧
      s.scores.length = rules.attributes.length ∧
      (∀ key ∈ rules.attributes, integerInRange rules s.scores key = true) ∧
      total s.scores = some rules.budget ∧
      result = ⟨s.location, .advanced rules.binding s.scores⟩ := by
  unfold nativeSubmit at submitted
  split at submitted
  · rename_i h
    cases t : s.template <;> simp_all [canSubmit, advancedReady, submissionRules, validAllocation,
      Bool.and_eq_true, List.all_eq_true]
  · contradiction

theorem different_series_bindings_different_payload
    {left right : Form} {leftTemplate rightTemplate : Template}
    {leftPayload rightPayload : Submission}
    (leftMode : left.mode = .advanced) (rightMode : right.mode = .advanced)
    (leftSelected : left.template = some leftTemplate)
    (rightSelected : right.template = some rightTemplate)
    (leftSubmit : nativeSubmit left = some leftPayload)
    (rightSubmit : nativeSubmit right = some rightPayload)
    (different : leftTemplate.binding.series ≠ rightTemplate.binding.series) :
    leftPayload ≠ rightPayload := by
  obtain ⟨_, selected, _, _, _, _, _, projectLeft⟩ :=
    advanced_submission_matches_template leftMode leftSubmit
  cases Option.some.inj (selected.symm.trans leftSelected)
  obtain ⟨_, selected, _, _, _, _, _, projectRight⟩ :=
    advanced_submission_matches_template rightMode rightSubmit
  cases Option.some.inj (selected.symm.trans rightSelected)
  intro samePayload
  have sameRules := congrArg Submission.rules (projectLeft.symm.trans (samePayload.trans projectRight))
  exact different (congrArg Binding.series (Rules.advanced.inj sameRules).1)

theorem advanced_does_not_fall_back (advanced : s.mode = .advanced) :
    nativeSubmit s ≠ some ⟨location, .narrative⟩ := by
  intro submits
  obtain ⟨_, _, _, _, _, _, _, payload⟩ := advanced_submission_matches_template advanced submits
  have impossible := congrArg Submission.rules payload
  contradiction

theorem narrative_after_switch {s : Form} (idle : s.pending = false) (unlocked : s.timelineLocked = false) :
    nativeSubmit { s with mode := .narrative } = some ⟨s.location, .narrative⟩ := by
  simp [nativeSubmit, canSubmit, advancedReady, submissionRules, idle, unlocked]

theorem native_submit_keeps_location (submitted : nativeSubmit s = some result) :
    result.location = s.location := by
  unfold nativeSubmit at submitted
  split at submitted
  · cases submitted
    rfl
  · contradiction

theorem unspecified_location_stays_null (locations : List Nat) :
    normalizeLocation none locations = none := rfl

def sample : Template := ⟨⟨7, 2, 9, some ⟨12, 1⟩⟩, [1, 2], 8, 12, 20⟩
def advancedForm : Form :=
  ⟨.advanced, false, false, some sample, [(1, some 10), (2, some 10)], initialLocation []⟩
def missingTemplate : Form := { advancedForm with template := none }

example : nativeSubmit advancedForm =
    some ⟨none, .advanced sample.binding [(1, some 10), (2, some 10)]⟩ := by decide

example : disabled missingTemplate = true ∧
    oldHandler missingTemplate = some ⟨none, .narrative⟩ ∧
    requestSubmit missingTemplate true false = none := by decide

example : requestSubmit { advancedForm with scores := [(1, some 9), (2, some 10)] } true false
    = none := by decide
example : requestSubmit { advancedForm with scores := [(1, some 11), (2, some 10)] } true false
    = none := by decide
example : requestSubmit { advancedForm with scores := [(1, some 13), (2, some 7)] } false true
    = none := by decide
example : requestSubmit { advancedForm with scores := [(1, none), (2, none)] } false true
    = none := by decide
example : requestSubmit { advancedForm with scores := [(1, some 12), (2, some 8)] } true false
    = some ⟨none, .advanced sample.binding [(1, some 12), (2, some 8)]⟩ := by decide
example : nativeSubmit { advancedForm with timelineLocked := true } = none := by decide

example : requestSubmit { missingTemplate with mode := .narrative } true false =
    some ⟨none, .narrative⟩ := by decide

def revisedSample : Template := { sample with
  binding := { sample.binding with series := some ⟨13, 7⟩ } }

def revisedForm : Form := { advancedForm with
  template := some revisedSample, scores := [(1, some 12), (2, some 8)] }

example : nativeSubmit revisedForm =
    some ⟨none, .advanced revisedSample.binding [(1, some 12), (2, some 8)]⟩ := by decide

example : nativeSubmit { revisedForm with mode := .narrative } = some ⟨none, .narrative⟩ :=
  narrative_after_switch rfl rfl

end ReaderEntry
