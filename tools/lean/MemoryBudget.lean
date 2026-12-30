import Init

namespace NovelWorld.MemoryBudget

inductive Layer where
  | short
  | mid
  | long
  | permanent
  deriving DecidableEq, Repr

structure Value where
  layer : Layer
  scalarCount : Nat
  encodedPrefixChars : Nat → Nat

-- Costs inside the quotes may include escapes. Brackets, quotes, and commas
-- count as one scalar each, independent of the bytes in the original value.
def encodedChars (values : List Value) : Nat :=
  2 + (values.map fun value => 2 + value.encodedPrefixChars value.scalarCount).sum +
    (values.length - 1)

def halve (value : Value) : Value :=
  { value with scalarCount := value.scalarCount / 2 }

def work : List Value → Nat
  | [] => 0
  | value :: rest => 1 + value.scalarCount + work rest

-- The last candidate is the head of the reversed list.
def fitReversed (budget : Nat) (values : List Value) : List Value :=
  if encodedChars values.reverse ≤ budget then values
  else
    match values with
    | [] => []
    | [only] => if only.scalarCount = 0 then [] else fitReversed budget [halve only]
    | _ :: next :: rest => fitReversed budget (next :: rest)
termination_by work values
decreasing_by
  · have shorter : only.scalarCount / 2 < only.scalarCount := Nat.div_lt_self (by omega) (by decide)
    simp [work, halve]
    omega
  · simp [work]
    omega

def retain (budget itemLimit : Nat) (candidates : List Value) : List Value :=
  (fitReversed budget (candidates.take itemLimit).reverse).reverse

theorem reversed_budget (budget : Nat) (admissible : 2 ≤ budget) (values : List Value) :
    encodedChars (fitReversed budget values).reverse ≤ budget := by
  fun_induction fitReversed budget values <;> simp_all [encodedChars]

theorem retained_budget (budget itemLimit : Nat) (admissible : 2 ≤ budget) (candidates : List Value) :
    encodedChars (retain budget itemLimit candidates) ≤ budget :=
  reversed_budget budget admissible (candidates.take itemLimit).reverse

theorem oversized_step_progress (budget : Nat) (values : List Value)
    (admissible : 4 ≤ budget)
    (emptyCost : ∀ value ∈ values, value.encodedPrefixChars 0 = 0)
    (oversized : budget < encodedChars values.reverse) :
    match values with
    | [] => False
    | [only] => 0 < only.scalarCount ∧ work [halve only] < work [only]
    | _ :: next :: rest => work (next :: rest) < work values := by
  cases values with
  | nil =>
    simp [encodedChars] at oversized
    omega
  | cons first tail =>
    cases tail with
    | nil =>
      have positive : 0 < first.scalarCount := by
        by_cases zero : first.scalarCount = 0
        · have cost := emptyCost first (by simp)
          simp [encodedChars, zero, cost] at oversized
          omega
        · omega
      refine ⟨positive, ?_⟩
      have shorter := Nat.div_lt_self positive (by decide : 1 < 2)
      simp [work, halve]
      omega
    | cons next rest =>
      simp [work]
      omega

theorem reversed_layer_suffix (budget : Nat) (values : List Value) :
    ∃ removed, removed ++ (fitReversed budget values).map Value.layer = values.map Value.layer := by
  fun_induction fitReversed budget values
  · exact ⟨[], rfl⟩
  · exact ⟨[], rfl⟩
  · exact ⟨[_], rfl⟩
  · rename_i only _ _ ih
    simpa [halve] using ih
  · rename_i head next rest _ ih
    obtain ⟨removed, exactSuffix⟩ := ih
    exact ⟨head.layer :: removed, by simp [exactSuffix]⟩

theorem capped_layer_prefix (budget itemLimit : Nat) (values : List Value) :
    ∃ removed, (retain budget itemLimit values).map Value.layer ++ removed =
      (values.take itemLimit).map Value.layer := by
  obtain ⟨removed, exactSuffix⟩ := reversed_layer_suffix budget (values.take itemLimit).reverse
  exact ⟨removed.reverse, by
    simpa [retain, List.reverse_append, List.map_reverse] using congrArg List.reverse exactSuffix⟩

theorem retained_layers_prefix (budget itemLimit : Nat) (values : List Value) :
    ∃ removed, (retain budget itemLimit values).map Value.layer ++ removed = values.map Value.layer := by
  obtain ⟨withinLimit, layerPrefix⟩ := capped_layer_prefix budget itemLimit values
  refine ⟨withinLimit ++ (values.drop itemLimit).map Value.layer, ?_⟩
  rw [← List.append_assoc, layerPrefix, ← List.map_append, List.take_append_drop]

theorem retained_count_accounts_for_dropped_mid (budget itemLimit : Nat) (candidates : List Value) :
    ∃ dropped, (retain budget itemLimit candidates).length + dropped =
      (candidates.take itemLimit).length := by
  obtain ⟨suffix, exactPrefix⟩ := capped_layer_prefix budget itemLimit candidates
  exact ⟨suffix.length, by simpa using congrArg List.length exactPrefix⟩

def longCount (layers : List Layer) : Nat := layers.countP (fun layer => decide (layer = .long))

def selectedLong (candidates selected : List Value) : Nat :=
  longCount ((candidates.take selected.length).map Value.layer)

theorem selected_long_exact (budget itemLimit : Nat) (candidates : List Value) :
    selectedLong candidates (retain budget itemLimit candidates) =
      longCount ((retain budget itemLimit candidates).map Value.layer) := by
  obtain ⟨removed, layerPrefix⟩ := retained_layers_prefix budget itemLimit candidates
  unfold selectedLong
  rw [List.map_take, ← layerPrefix]
  simp

-- Keys are the contents after projection. Values carry the origin layer and encoder costs.
def distinctProjected [DecidableEq Key] : List Key → List (Key × Value) → List (Key × Value)
  | _, [] => []
  | excluded, row :: rest =>
    if row.1 ∈ excluded then distinctProjected excluded rest
    else row :: distinctProjected (row.1 :: excluded) rest

def scanProjected [DecidableEq Key] : List Key → Nat → List (Key × Value) → List (Key × Value)
  | _, 0, _ | _, _, [] => []
  | excluded, n + 1, row :: rest =>
    if row.1 ∈ excluded then scanProjected excluded (n + 1) rest
    else row :: scanProjected (row.1 :: excluded) n rest

theorem scan_projected_eq_take_distinct [DecidableEq Key]
    (excluded : List Key) (n : Nat) (rows : List (Key × Value)) :
    scanProjected excluded n rows = (distinctProjected excluded rows).take n := by
  induction rows generalizing n excluded with
  | nil => cases n <;> rfl
  | cons row rest ih =>
    cases n with
    | zero => rfl
    | succ n =>
      by_cases h : row.1 ∈ excluded <;> simp [scanProjected, distinctProjected, h, ih]

theorem selected_projected_long_exact [DecidableEq Key]
    (excluded : List Key) (budget itemLimit : Nat) (rows : List (Key × Value)) :
    selectedLong ((scanProjected excluded itemLimit rows).map Prod.snd)
      (retain budget itemLimit ((scanProjected excluded itemLimit rows).map Prod.snd)) =
      longCount ((retain budget itemLimit
        (((distinctProjected excluded rows).take itemLimit).map Prod.snd)).map Value.layer) := by
  rw [scan_projected_eq_take_distinct]
  exact selected_long_exact _ _ _

def fullPermanent : Value := ⟨.permanent, 3996, id⟩
def smallLong : Value := ⟨.long, 1, id⟩
def escaped : Value := ⟨.permanent, 3, fun chars => 2 * chars⟩
def fullAfterEscapes : Value := ⟨.long, 3987, id⟩
def oversizedLong : Value := ⟨.long, 4000, fun chars => chars + min chars 3⟩

example : encodedChars [fullPermanent] = 4000 := by decide
example : encodedChars [fullPermanent, smallLong] = 4004 := by decide
example : encodedChars [escaped, fullAfterEscapes] = 4000 := by decide
example : encodedChars [oversizedLong] = 4007 := by decide
example : (retain 4000 5 [fullPermanent]).map Value.scalarCount = [3996] := by
  simp [retain, fitReversed, encodedChars, fullPermanent]

example : (retain 4000 5 [oversizedLong]).map Value.scalarCount = [2000] := by
  simp [retain, fitReversed, encodedChars, oversizedLong, halve]
example : (retain 4000 5 [oversizedLong]).map Value.layer = [.long] := by
  simp [retain, fitReversed, encodedChars, oversizedLong, halve]
example : (retain 4000 5 [fullPermanent, smallLong]).map Value.layer = [.permanent] := by
  simp [retain, fitReversed, encodedChars, fullPermanent, smallLong]

example : selectedLong [fullPermanent, smallLong] (retain 4000 5 [fullPermanent, smallLong]) = 0 := by
  simp [selectedLong, longCount, retain, fitReversed, encodedChars, fullPermanent, smallLong]
example : longCount ([fullPermanent, smallLong].map Value.layer) = 1 := by decide

def fullMid : Value := { fullPermanent with layer := .mid }
def smallMid : Value := { smallLong with layer := .mid }

theorem mid_drops_tail_before_counting : (retain 4000 5 [fullMid, smallMid]).length = 1 := by
  simp [retain, fitReversed, encodedChars, fullMid, smallMid, fullPermanent, smallLong]

theorem early_limit_can_lose_first_eligible :
    let rows : List (Nat × Value) := [(0, smallLong), (1, fullPermanent), (2, smallLong)]
    (scanProjected [0] 2 rows).map (fun row => (row.1, row.2.layer)) = [(1, .permanent), (2, .long)] ∧
    (scanProjected [0] 2 (rows.take 2)).map (fun row => (row.1, row.2.layer)) = [(1, .permanent)] := by
  decide

theorem raw_keys_can_preserve_a_projected_duplicate :
    let projected : List (Nat × Value) := [(1, fullPermanent), (1, smallLong)]
    let raw : List (Nat × Value) := [(0, fullPermanent), (1, smallLong)]
    ((scanProjected [] 2 projected).map fun row => row.2.layer) = [.permanent] ∧
    ((scanProjected [] 2 raw).map fun row => row.2.layer) = [.permanent, .long] := by
  decide

end NovelWorld.MemoryBudget
