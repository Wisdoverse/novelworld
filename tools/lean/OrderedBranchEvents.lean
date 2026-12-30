import Init

namespace OrderedBranchEvents

structure Event where
  eligible : Bool
  payload : Nat
  deriving DecidableEq

structure Choice where
  chapter : Int
  uuid : Nat
  events : List Event
  deriving DecidableEq

structure Row where
  chapter : Int
  uuid : Nat
  ordinal : Nat
  event : Event
  deriving DecidableEq

def adjacent : List Choice → Bool
  | first :: second :: rest =>
    decide (first.chapter < second.chapter) && adjacent (second :: rest)
  | _ => true

theorem adjacent_implies_pairwise (choices : List Choice) (strict : adjacent choices = true) :
    choices.Pairwise (fun left right => left.chapter < right.chapter) := by
  induction choices with
  | nil => exact .nil
  | cons first tail ih =>
    cases tail with
    | nil => exact .cons (by simp) .nil
    | cons second rest =>
      have ⟨step, tail⟩ : first.chapter < second.chapter ∧ adjacent (second :: rest) = true :=
        by simpa [adjacent] using strict
      have ordered := ih tail
      apply List.Pairwise.cons _ ordered
      intro other member
      rcases List.mem_cons.mp member with same | later
      · exact same ▸ step
      · exact Int.lt_trans step (List.rel_of_pairwise_cons ordered later)

def keyLE (left right : Row) : Bool :=
  decide (left.chapter < right.chapter ∨
    left.chapter = right.chapter ∧ (left.uuid < right.uuid ∨
      left.uuid = right.uuid ∧ left.ordinal ≤ right.ordinal))

def rows (choice : Choice) : List Row :=
  choice.events.zipIdx.map (fun entry => ⟨choice.chapter, choice.uuid, entry.2, entry.1⟩)

theorem one_choice_ordered (choice : Choice) : (rows choice).Pairwise (fun a b => keyLE a b = true) := by
  rw [rows, List.pairwise_map, List.pairwise_iff_getElem]
  intro i j hi hj lt
  simp [keyLE, List.getElem_zipIdx, Nat.le_of_lt lt]

theorem eligible_ordered (choices : List Choice) (strict : adjacent choices = true) :
    ((choices.flatMap rows).filter (fun row => row.event.eligible)).Pairwise (fun a b => keyLE a b = true) := by
  apply List.Pairwise.sublist List.filter_sublist
  rw [List.pairwise_flatMap]
  refine ⟨fun choice _ => one_choice_ordered choice, ?_⟩
  apply (adjacent_implies_pairwise choices strict).imp
  intro left right ordered a ha b hb
  obtain ⟨first, _, rfl⟩ := List.mem_map.mp ha
  obtain ⟨second, _, rfl⟩ := List.mem_map.mp hb
  simp [keyLE, ordered]

def suffix (rows : List Row) : List Row := rows.drop (rows.length - 4)

def stock (choices : List Choice) : List Row :=
  suffix (((choices.flatMap rows).filter (fun row => row.event.eligible)).mergeSort keyLE)

def fast (choices : List Choice) : List Row :=
  (((choices.flatMap rows).reverse.filter (fun row => row.event.eligible)).take 4).reverse

theorem stable_sort_is_identity (choices : List Choice) (strict : adjacent choices = true) :
    ((choices.flatMap rows).filter (fun row => row.event.eligible)).mergeSort keyLE =
      (choices.flatMap rows).filter (fun row => row.event.eligible) :=
  List.mergeSort_of_pairwise (eligible_ordered choices strict)

theorem fast_is_chronological_suffix (choices : List Choice) :
    fast choices = suffix ((choices.flatMap rows).filter (fun row => row.event.eligible)) := by
  rw [fast, suffix, List.filter_reverse, List.take_reverse, List.reverse_reverse]

theorem guarded_fast_matches_stock (choices : List Choice) (strict : adjacent choices = true) :
    fast choices = stock choices := by
  rw [fast_is_chronological_suffix, stock, stable_sort_is_identity choices strict]

def select (choices : List Choice) : List Row :=
  if adjacent choices then fast choices else stock choices

theorem select_preserves_stock (choices : List Choice) : select choices = stock choices := by
  unfold select
  split
  · rename_i strict
    exact guarded_fast_matches_stock choices strict
  · rfl

def singleton (chapter : Int) (uuid : Nat) : Choice := ⟨chapter, uuid, [⟨true, uuid⟩]⟩
def tied : List Choice := [singleton 1 9, singleton 1 3]
def lateInversion : List Choice :=
  [singleton 1 1, singleton 2 2, singleton 3 3, singleton 9 9, singleton 4 4]
def sparse : List Choice :=
  [singleton 1 1, singleton 2 2, singleton 3 3, singleton 4 4, ⟨5, 5, [⟨false, 5⟩]⟩]

example : adjacent tied = false ∧ fast tied ≠ stock tied := by
  simp [adjacent, tied, singleton, fast, stock, suffix, rows, keyLE]
example : adjacent (lateInversion.take 4) = true ∧ adjacent lateInversion = false ∧
    fast lateInversion ≠ stock lateInversion := by
  simp [adjacent, lateInversion, singleton, fast, stock, suffix, rows, keyLE, List.mergeSort]
example : select tied = stock tied ∧ select lateInversion = stock lateInversion := by
  simp [adjacent, tied, lateInversion, singleton, stock, suffix, select, rows, keyLE, List.mergeSort]
example : select sparse = stock sparse ∧
    ((sparse.flatMap rows).reverse.take 4 |>.filter (fun row => row.event.eligible) |>.reverse) ≠
      stock sparse := by
  simp [adjacent, sparse, singleton, fast, stock, suffix, select, rows, keyLE, List.mergeSort]

example : (select [⟨1, 2, [⟨true, 11⟩]⟩, ⟨1, 2, [⟨true, 12⟩]⟩]).map
    (fun row => row.event.payload) = [11, 12] := by
  simp [adjacent, stock, suffix, select, rows, keyLE]


theorem guarded_result_length (choices : List Choice) (strict : adjacent choices = true) :
    (select choices).length =
      min 4 ((choices.flatMap rows).filter (fun row => row.event.eligible)).length := by
  simp [select, strict, fast, List.filter_reverse]

theorem single_choice_count (choice : Choice) :
    ((rows choice).filter (fun row => row.event.eligible)).length =
      choice.events.countP Event.eligible := by
  rw [← List.countP_eq_length_filter, rows, List.countP_map]
  change choice.events.zipIdx.countP (Event.eligible ∘ Prod.fst) = _
  simpa only [List.countP_map] using
    (congrArg (List.countP Event.eligible) (List.zipIdx_map_fst 0 choice.events))

theorem isolated_event_changes_result (chapter : Int) (uuid before after payload : Nat) :
    let choice (eligible : Bool) : Choice := ⟨chapter, uuid,
      List.replicate before ⟨false, 0⟩ ++ [⟨eligible, payload⟩] ++
        List.replicate after ⟨false, 0⟩⟩
    (select [choice false]).length = 0 ∧ (select [choice true]).length = 1 := by
  dsimp only
  rw [guarded_result_length _ rfl, guarded_result_length _ rfl]
  simp [single_choice_count, List.countP_replicate]

end OrderedBranchEvents
