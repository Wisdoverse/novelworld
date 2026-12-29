import Init

namespace WorldDraftLocale

inductive Locale where
  | en | zh

inductive Kind where
  | converse | investigate | travel | free
  deriving DecidableEq

structure Scene where
  fingerprint : Nat
  targets : List (Kind × Nat)

structure Suggestion where
  key : Nat
  prefill : String

structure Draft where
  kind : Kind := .free
  target : Option Nat := none
  intent : String := ""
  nonblank : Bool := false
  bound : Nat
  selected : Option Suggestion := none

structure Form where
  locale : Locale
  scene : Scene
  draft : Draft
  locked : Bool := false

def validTarget (scene : Scene) (draft : Draft) : Bool :=
  draft.target.any fun id => scene.targets.contains (draft.kind, id)

def needsConfirmation (form : Form) : Bool :=
  form.draft.nonblank && form.draft.bound != form.scene.fingerprint

def eligible (form : Form) : Bool :=
  !form.locked && !needsConfirmation form && form.draft.nonblank &&
    (form.draft.kind == .free || validTarget form.scene form.draft)

def afterSceneChange (scene : Scene) (draft : Draft) : Draft :=
  match draft.selected with
  | some suggestion =>
    if draft.intent = suggestion.prefill then { bound := scene.fingerprint }
    else { draft with kind := .free, target := none, selected := none }
  | none =>
    { draft with
      bound := if draft.nonblank then draft.bound else scene.fingerprint
      target := if validTarget scene draft then draft.target else none }

def deliver (form : Form) (scene : Scene) (locale : Locale) : Form :=
  { form with
    locale := locale
    scene := scene
    draft := if scene.fingerprint = form.scene.fingerprint then form.draft
      else afterSceneChange scene form.draft }

def localeOnly (form : Form) (locale : Locale) : Form := deliver form form.scene locale

private theorem locale_history_preserves_inputs (form : Form) (locales : List Locale) :
    let result := locales.foldl localeOnly form
    result.scene = form.scene ∧ result.draft = form.draft ∧ result.locked = form.locked := by
  induction locales generalizing form with
  | nil => simp
  | cons locale rest ih =>
    simpa [localeOnly, deliver] using ih (localeOnly form locale)

theorem locale_history_preserves_draft_and_eligibility (form : Form) (locales : List Locale) :
    let result := locales.foldl localeOnly form
    result.draft = form.draft ∧ eligible result = eligible form := by
  obtain ⟨scene, draft, locked⟩ := locale_history_preserves_inputs form locales
  exact ⟨draft, by simp [eligible, needsConfirmation, scene, draft, locked]⟩

theorem locale_history_cannot_confirm (form : Form) (locales : List Locale)
    (pending : needsConfirmation form = true) :
    let result := locales.foldl localeOnly form
    needsConfirmation result = true ∧ eligible result = false := by
  obtain ⟨scene, draft, _⟩ := locale_history_preserves_inputs form locales
  have pendingAfter : needsConfirmation (locales.foldl localeOnly form) = true := by
    simpa [needsConfirmation, scene, draft] using pending
  exact ⟨pendingAfter, by simp [eligible, pendingAfter]⟩

-- A scene numbered 1 would give fingerprints 2 and 3 if a locale bit were added.
example :
    let scene : Scene := ⟨2, [(.converse, 7)]⟩
    let draft : Draft := ⟨.converse, some 7, "my question", true, 2, some ⟨1, "ask about the scene"⟩⟩
    let form : Form := ⟨.en, scene, draft, false⟩
    let wrong := deliver form { scene with fingerprint := 3 } .zh
    eligible (localeOnly form .zh) = true ∧ needsConfirmation wrong = true ∧
      eligible wrong = false := by decide

-- One mounted dialog. The principal and create-mode check is supplied by the caller.
def deliverSeriesSourceDraft (inScope : Bool) (requested selected : Nat)
    (before current response : String) : String :=
  if inScope = true ∧ requested = selected ∧ before = current then response else current

theorem series_source_draft_preserves_text (inScope : Bool) (requested selected : Nat)
    (before current response : String)
    (stale : inScope = false ∨ requested ≠ selected ∨ before ≠ current) :
    deliverSeriesSourceDraft inScope requested selected before current response = current := by
  rcases stale with outOfScope | changedSource | changedText
  · simp [deliverSeriesSourceDraft, outOfScope]
  · simp [deliverSeriesSourceDraft, changedSource]
  · simp [deliverSeriesSourceDraft, changedText]

theorem series_source_draft_fills (selected : Nat) (before response : String) :
    deliverSeriesSourceDraft true selected selected before before response = response := by
  simp [deliverSeriesSourceDraft]

example : deliverSeriesSourceDraft true 1 2 "" "" "late draft" = "" := by decide

end WorldDraftLocale
