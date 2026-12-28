import Init

namespace HistoryShapes

inductive Truth where
  | yes | no | unknown
  deriving DecidableEq

def truth (value : Bool) : Truth := if value then .yes else .no

def sqlAnd : Truth → Truth → Truth
  | .no, _ | _, .no => .no
  | .yes, value | value, .yes => value
  | .unknown, .unknown => .unknown

private theorem truth_and (left right : Bool) :
    truth (left && right) = sqlAnd (truth left) (truth right) := by
  cases left <;> cases right <;> rfl

def accepted (predicate : Truth) : Bool := decide (predicate ≠ .no)

private theorem accepted_truth (value : Bool) : accepted (truth value) = value := by
  cases value <;> rfl

def isTrue (predicate : Truth) : Bool := decide (predicate = .yes)

inductive Kind where
  | null | boolean | number | string | array | object
  deriving DecidableEq

def kindIs (actual : Option Kind) (required : Kind) : Truth :=
  match actual with
  | none => .unknown
  | some kind => truth (decide (kind = required))

def requiredKind (actual : Option Kind) (required : Kind) : Truth :=
  sqlAnd (truth actual.isSome) (kindIs actual required)

theorem required_kind_is_two_valued (actual : Option Kind) (required : Kind) :
    requiredKind actual required = truth (decide (actual = some required)) := by
  cases actual with
  | none => rfl
  | some kind => by_cases h : kind = required <;> simp [requiredKind, kindIs, sqlAnd, truth, h]

theorem missing_fails_positive_check_but_passes_unknown (kind : Kind) :
    accepted (kindIs none kind) = true ∧ isTrue (kindIs none kind) = false ∧
      accepted (requiredKind none kind) = false := ⟨rfl, rfl, rfl⟩

inductive TurnStatus where
  | inProgress | completed | failed

structure Turn where
  status : TurnStatus
  lease : Bool
  transition : Option Kind
  result : Option Kind
  failure : Option String
  completedAt : Bool

def worldTurnCheck (row : Turn) : Truth :=
  match row.status with
  | .inProgress => truth (row.lease && row.transition.isNone && row.result.isNone &&
      row.failure.isNone && !row.completedAt)
  | .completed => sqlAnd (truth (!row.lease && row.failure.isNone && row.completedAt))
      (sqlAnd (requiredKind row.transition .object) (requiredKind row.result .object))
  | .failed => truth (!row.lease && row.transition.isNone && row.result.isNone &&
      row.failure.any (fun text => decide (text ≠ "")) && !row.completedAt)

theorem completed_turn_requires_two_objects (lease : Bool) (transition result : Option Kind)
    (failure : Option String) (completedAt : Bool) :
    accepted (worldTurnCheck ⟨.completed, lease, transition, result, failure, completedAt⟩) = true ↔
      lease = false ∧ failure = none ∧ completedAt = true ∧
        transition = some .object ∧ result = some .object := by
  rw [worldTurnCheck, required_kind_is_two_valued, required_kind_is_two_valued]
  cases lease <;> cases failure <;> cases completedAt <;>
    by_cases htransition : transition = some .object <;> by_cases hresult : result = some .object <;>
      simp [accepted, truth, sqlAnd, htransition, hresult]

inductive TemplateStatus where
  | generating | ready | failed

structure Template where
  status : TemplateStatus
  lease : Bool
  content : Option Kind
  failure : Option String
  completedAt : Bool

def templateCheck (row : Template) : Truth :=
  match row.status with
  | .generating => truth (row.lease && row.content.isNone && row.failure.isNone && !row.completedAt)
  | .ready => sqlAnd (truth (!row.lease && row.failure.isNone && row.completedAt))
      (requiredKind row.content .object)
  | .failed => truth (!row.lease && row.content.isNone &&
      row.failure.any (fun text => decide (text ≠ "")) && !row.completedAt)

theorem ready_template_requires_object (lease : Bool) (content : Option Kind)
    (failure : Option String) (completedAt : Bool) :
    accepted (templateCheck ⟨.ready, lease, content, failure, completedAt⟩) = true ↔
      lease = false ∧ failure = none ∧ completedAt = true ∧ content = some .object := by
  rw [templateCheck, required_kind_is_two_valued]
  cases lease <;> cases failure <;> cases completedAt <;>
    by_cases object : content = some .object <;> simp [accepted, truth, sqlAnd, object]

inductive Key where
  | promptVersion | canonModelVersion | canonicalCheckpointChapter | renderedNarrative
  | events | relationshipChanges | locationChanges | threadChanges
  deriving DecidableEq

def choiceKeys : List (Key × Kind) := [
  (.promptVersion, .string), (.canonModelVersion, .number),
  (.canonicalCheckpointChapter, .number), (.renderedNarrative, .string),
  (.events, .array), (.relationshipChanges, .array), (.locationChanges, .array),
  (.threadChanges, .array)]

structure JsonValue where
  kind : Kind
  text : String

structure Choice where
  root : Kind
  schemaVersionOne : Bool
  fields : Key → Option JsonValue
  consequence : String

def allFields (fields : Key → Option JsonValue) (keys : List (Key × Kind)) : Truth :=
  match keys with
  | [] => .yes
  | (key, kind) :: rest =>
    sqlAnd (requiredKind ((fields key).map JsonValue.kind) kind) (allFields fields rest)

theorem required_fields_have_present_values_of_expected_kinds
    (fields : Key → Option JsonValue) (keys : List (Key × Kind)) :
    allFields fields keys = truth (keys.all fun pair =>
      decide ((fields pair.1).map JsonValue.kind = some pair.2)) := by
  induction keys with
  | nil => rfl
  | cons pair keys ih =>
    obtain ⟨key, kind⟩ := pair
    simp only [allFields, required_kind_is_two_valued, ih, ← truth_and, List.all_cons]

def choiceShape (choice : Choice) : Truth :=
  sqlAnd (truth (decide (choice.root = .object) && choice.schemaVersionOne))
    (allFields choice.fields choiceKeys)

def renderedText (field : Option JsonValue) : Option String :=
  field.bind fun value => if value.kind = .null then none else some value.text

def equalsConsequence (rendered : Option String) (consequence : String) : Truth :=
  match rendered with
  | none => .unknown
  | some text => truth (decide (text = consequence))

def projectionCheck (choice : Choice) : Truth :=
  let rendered := renderedText (choice.fields .renderedNarrative)
  sqlAnd (truth rendered.isSome) (equalsConsequence rendered choice.consequence)

theorem projection_requires_rendered_text (choice : Choice) :
    accepted (projectionCheck choice) = true ↔
      renderedText (choice.fields .renderedNarrative) = some choice.consequence := by
  cases h : renderedText (choice.fields .renderedNarrative) with
  | none => simp [projectionCheck, h, equalsConsequence, accepted, truth, sqlAnd]
  | some text =>
    by_cases same : text = choice.consequence <;>
      simp [projectionCheck, h, equalsConsequence, accepted, truth, sqlAnd, same]

theorem choice_shape_rejects_missing_or_wrong_kind (choice : Choice) :
    accepted (choiceShape choice) = true ↔
      choice.root = .object ∧ choice.schemaVersionOne = true ∧
      ∀ pair ∈ choiceKeys, (choice.fields pair.1).map JsonValue.kind = some pair.2 := by
  rw [choiceShape, required_fields_have_present_values_of_expected_kinds, ← truth_and, accepted_truth]
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, and_assoc]

private def fullChoice : Choice := ⟨.object, true,
  fun key => (choiceKeys.find? (fun pair => decide (pair.1 = key))).map
    (fun pair => ⟨pair.2, "canon"⟩), "canon"⟩

example : accepted (worldTurnCheck ⟨.completed, false, some .object, some .object, none, true⟩) = true ∧
    accepted (worldTurnCheck ⟨.completed, false, none, some .object, none, true⟩) = false ∧
    accepted (worldTurnCheck ⟨.completed, false, some .object, some .null, none, true⟩) = false ∧
    accepted (sqlAnd (kindIs none .object) (kindIs (some .object) .object)) = true := by decide

example : accepted (templateCheck ⟨.ready, false, some .object, none, true⟩) = true ∧
    accepted (templateCheck ⟨.ready, false, none, none, true⟩) = false ∧
    accepted (templateCheck ⟨.ready, false, some .array, none, true⟩) = false ∧
    accepted (kindIs none .object) = true := by decide

example : accepted (choiceShape fullChoice) = true ∧ accepted (projectionCheck fullChoice) = true ∧
    accepted (projectionCheck { fullChoice with consequence := "other" }) = false := by decide

example : accepted (choiceShape { fullChoice with
    fields := fun key => if key = .events then none else fullChoice.fields key }) = false ∧
    accepted (choiceShape { fullChoice with
      fields := fun key => if key = .events then some ⟨.null, "null"⟩ else fullChoice.fields key }) = false ∧
    kindIs none .array = .unknown ∧ kindIs (some .null) .array = .no ∧
    accepted (equalsConsequence none "canon") = true := by decide

end HistoryShapes
