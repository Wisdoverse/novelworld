import Init

namespace NovelWorld.MemoryProvenance

inductive Layer where
  | short
  | mid
  | long
  | permanent
  deriving DecidableEq

def personaVisible (current : Int) (chapter highWater : Option Int) : Bool :=
  match chapter, highWater with
  | some ch, some source => decide (1 ≤ ch ∧ ch ≤ current ∧ 1 ≤ source ∧ source ≤ ch)
  | _, _ => false

def derivedLayer : Layer → Bool
  | .mid | .long => true
  | _ => false

def derivedVisible (layer : Layer) (current : Int) (chapter highWater : Option Int) : Bool :=
  derivedLayer layer && personaVisible current chapter highWater

def SafeProvenance (current : Int) (chapter highWater : Option Int) : Prop :=
  ∃ ch source, chapter = some ch ∧ highWater = some source ∧
    1 ≤ source ∧ source ≤ ch ∧ 1 ≤ ch ∧ ch ≤ current

theorem chat_provenance_exact (current : Int) (chapter highWater : Option Int) :
    personaVisible current chapter highWater = true ↔ SafeProvenance current chapter highWater := by
  cases chapter <;> cases highWater <;>
    simp [personaVisible, SafeProvenance, and_assoc, and_left_comm, and_comm]

theorem derived_provenance_exact (layer : Layer) (current : Int) (chapter highWater : Option Int) :
    derivedVisible layer current chapter highWater = true ↔
      (layer = .mid ∨ layer = .long) ∧ SafeProvenance current chapter highWater := by
  cases layer <;> simp [derivedVisible, derivedLayer, chat_provenance_exact]

theorem safe_under_later_progress (earlier later : Int) (chapter highWater : Option Int)
    (order : earlier ≤ later) (safe : SafeProvenance earlier chapter highWater) :
    SafeProvenance later chapter highWater := by
  obtain ⟨ch, source, hChapter, hSource, positive, sourceBound, chapterPositive, chapterBound⟩ := safe
  exact ⟨ch, source, hChapter, hSource, positive, sourceBound, chapterPositive,
    Int.le_trans chapterBound order⟩

theorem rewind_cannot_admit_chat (previous rewound : Int) (chapter highWater : Option Int)
    (order : rewound ≤ previous) (denied : personaVisible previous chapter highWater = false) :
    personaVisible rewound chapter highWater = false := by
  cases access : personaVisible rewound chapter highWater
  · rfl
  · have prior := (chat_provenance_exact previous chapter highWater).mpr
      (safe_under_later_progress rewound previous chapter highWater order
        ((chat_provenance_exact rewound chapter highWater).mp access))
    simp [denied] at prior

theorem rewind_cannot_admit_derived (layer : Layer) (previous rewound : Int)
    (chapter highWater : Option Int) (order : rewound ≤ previous)
    (denied : derivedVisible layer previous chapter highWater = false) :
    derivedVisible layer rewound chapter highWater = false := by
  cases access : derivedVisible layer rewound chapter highWater
  · rfl
  · obtain ⟨validLayer, safe⟩ := (derived_provenance_exact layer rewound chapter highWater).mp access
    have prior := (derived_provenance_exact layer previous chapter highWater).mpr
      ⟨validLayer, safe_under_later_progress rewound previous chapter highWater order safe⟩
    simp [denied] at prior

example : personaVisible 3 (some 3) (some 2) = true := by decide
example : personaVisible 2 (some 3) (some 2) = false := by decide
example : personaVisible 3 (some 2) (some 3) = false := by decide
example : personaVisible 3 none (some 1) = false := by decide
example : personaVisible 3 (some 1) none = false := by decide
example : personaVisible 3 (some 0) (some 1) = false := by decide
example : personaVisible 3 (some 1) (some 0) = false := by decide
example : personaVisible 3 (some 1) (some (-1)) = false := by decide
example : derivedVisible .mid 3 (some 3) (some 2) = true := by decide
example : derivedVisible .long 3 (some 3) (some 2) = true := by decide
example : derivedVisible .permanent 3 (some 3) (some 2) = false := by decide
example : derivedVisible .short 3 (some 3) (some 2) = false := by decide
example : derivedVisible .long 2 (some 3) (some 2) = false := by decide

example : derivedVisible .mid 1 (some 1) none = false := by decide
example : derivedVisible .long 1 (some 1) (some 2) = false := by decide

def semanticLayer : Layer → Bool
  | .long | .permanent => true
  | _ => false

def eligiblePrefix (allowed : α → Bool) : Nat → List α → List α
  | 0, _ | _, [] => []
  | n + 1, row :: rows =>
      if allowed row then row :: eligiblePrefix allowed n rows
      else eligiblePrefix allowed (n + 1) rows

theorem eligiblePrefix_eq_take_filter (allowed : α → Bool) (n : Nat) (rows : List α) :
    eligiblePrefix allowed n rows = (rows.filter allowed).take n := by
  induction rows generalizing n with
  | nil => cases n <;> rfl
  | cons row rows ih =>
    cases n with
    | zero => rfl
    | succ n =>
      cases h : allowed row <;> simp [eligiblePrefix, h, ih]

theorem limit_before_layer_filter_loses_long :
    ([Layer.mid, .long].filter semanticLayer).take 1 ≠
      ([Layer.mid, .long].take 1).filter semanticLayer := by decide

end NovelWorld.MemoryProvenance
