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

namespace RepairLines

abbrev Repairs (α : Type) := Nat → Option (List α)

def chunk (repairs : Repairs α) (row : α × Nat) : List α :=
  (repairs row.2).getD [row.1]

def eraseRepair (repairs : Repairs α) (index : Nat) : Repairs α :=
  fun i => if i = index then none else repairs i

def consumeRepairs (repairs : Repairs α) : List (α × Nat) → List α
  | [] => []
  | row :: rest => chunk repairs row ++ consumeRepairs (eraseRepair repairs row.2) rest

theorem consume_matches_lookup (rows : List (α × Nat)) (repairs : Repairs α)
    (distinct : (rows.map Prod.snd).Nodup) :
    consumeRepairs repairs rows = rows.flatMap (chunk repairs) := by
  induction rows generalizing repairs with
  | nil => rfl
  | cons row rest ih =>
    obtain ⟨unused, tail⟩ := List.nodup_cons.mp distinct
    simp only [consumeRepairs, List.flatMap_cons, ih _ tail]
    congr 1
    simp only [List.flatMap_def]
    congr 1
    apply List.map_congr_left
    intro next member
    have ne : next.2 ≠ row.2 := fun same =>
      unused (same ▸ List.mem_map_of_mem member)
    simp [chunk, eraseRepair, ne]

theorem enumerated_reads_unique (rows : List α) : (rows.zipIdx.map Prod.snd).Nodup := by
  rw [List.zipIdx_map_snd]
  exact List.nodup_range'

theorem plan_indices_unique (sizes : List Nat) (threshold : Nat) :
    (((sizes.zipIdx).filter (fun entry => threshold < entry.1)).map Prod.snd).Nodup :=
  (enumerated_reads_unique sizes).sublist ((List.filter_sublist ..).map Prod.snd)

private def completed : Repairs Nat
  | 0 => some [10, 11]
  | 2 => some [30, 31]
  | _ => none

example : consumeRepairs completed ([1, 2, 3].zipIdx) = [10, 11, 2, 30, 31] := by decide

example : consumeRepairs completed [(1, 0), (1, 0)] ≠
    [(1, 0), (1, 0)].flatMap (chunk completed) := by decide

end RepairLines
