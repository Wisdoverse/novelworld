import Init

namespace RepairLines

def displayedStarts (lines : List (Nat × Bool)) : List Nat :=
  (lines.filter Prod.snd).map Prod.fst

theorem selected_starts_increase (lines : List (Nat × Bool)) (selected : List Nat)
    (sourceOrder : (lines.map Prod.fst).Pairwise (· < ·))
    (selection : selected.Sublist (displayedStarts lines)) :
    selected.Pairwise (· < ·) :=
  sourceOrder.sublist (selection.trans ((List.filter_sublist ..).map Prod.fst))

theorem displayed_indices_increase (lines : List (Nat × Bool))
    (sourceOrder : (lines.map Prod.fst).Pairwise (· < ·))
    {i j : Nat} (hi : i < (displayedStarts lines).length)
    (hj : j < (displayedStarts lines).length) (order : i < j) :
    (displayedStarts lines)[i] < (displayedStarts lines)[j] :=
  (selected_starts_increase lines _ sourceOrder (List.Sublist.refl _)).rel_getElem_of_lt hi hj order

def partitionAt {α : Type} (remaining : List α) : List Nat → List (List α)
  | [] => [remaining]
  | width :: widths =>
      remaining.take width :: partitionAt (remaining.drop width) widths

theorem untrimmed_partition_covers {α : Type} (source : List α) (widths : List Nat) :
    (partitionAt source widths).flatten = source := by
  induction widths generalizing source with
  | nil => simp [partitionAt]
  | cons width widths ih => simp [partitionAt, ih, List.take_append_drop]

example : displayedStarts [(0, true), (4, false), (6, true)] = [0, 6] := by decide

example : (partitionAt ['a', ' ', 'b'] [2]).flatten = ['a', ' ', 'b'] :=
  untrimmed_partition_covers _ _

set_option maxRecDepth 4096 in
example :
    let source := List.replicate 101 'a' ++ ['\n'] ++ List.replicate 101 'b'
    let parts := partitionAt source [102]
    let trimmed := parts.map fun part => (part.reverse.dropWhile (· == '\n')).reverse
    trimmed.map List.length = [101, 101] ∧ trimmed.flatten.length + 1 = source.length :=
  by decide

end RepairLines
