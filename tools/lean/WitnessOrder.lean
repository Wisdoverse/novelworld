import Init

namespace WitnessOrder

-- Fit can only remove a leading row, including the final singleton.
def select {α : Type} (eligible : α → Bool) (fitDrops : Nat) (events : List α) : List α :=
  (((events.reverse.filter eligible).take 4).reverse).drop fitDrops

theorem suffix_of_eligible {α : Type} (eligible : α → Bool) (fitDrops : Nat) (events : List α) :
    select eligible fitDrops events =
      (events.filter eligible).drop ((events.filter eligible).length - 4 + fitDrops) := by
  rw [select, List.filter_reverse, List.take_reverse, List.reverse_reverse, List.drop_drop]

theorem ordered_sublist {α : Type} (eligible : α → Bool) (fitDrops : Nat) (events : List α) :
    List.Sublist (select eligible fitDrops events) events := by
  rw [suffix_of_eligible]
  exact (List.drop_sublist _ _).trans List.filter_sublist

theorem preserves_nondecreasing_turns {α : Type} (turn : α → Int)
    (eligible : α → Bool) (fitDrops : Nat) (events : List α)
    (ordered : events.Pairwise (fun left right => turn left ≤ turn right)) :
    (select eligible fitDrops events).Pairwise (fun left right => turn left ≤ turn right) :=
  ordered.sublist (ordered_sublist eligible fitDrops events)

def unordered : List Int := [11, 3, 7]
example : select (fun _ => true) 0 unordered = [11, 3, 7] := by decide
example : ¬ (select (fun _ => true) 0 unordered).Pairwise (fun a b => a ≤ b) := by decide

-- Distinct event IDs expose reorder or the wrong cutoff inside equal turns.
def tied : List (Int × Nat × Bool) :=
  [(7, 1, true), (7, 2, true), (7, 3, true), (7, 4, true), (7, 5, true), (8, 6, false)]

example : (select (fun row => row.2.2) 0 tied).map (fun row => row.2.1) =
    [2, 3, 4, 5] := by decide
example : (select (fun row => row.2.2) 1 tied).map (fun row => row.2.1) =
    [3, 4, 5] := by decide

end WitnessOrder
