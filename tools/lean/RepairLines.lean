import Init

namespace StreamedOffsets

inductive Error where
  | lookup | ordering | short
  deriving DecidableEq

def accept (previous : Nat) : Option Nat → Except Error Nat
  | none => .error .lookup
  | some offset =>
    if offset ≤ previous then .error .ordering else .ok offset

def oldStep (offsets : List Nat) (_p previous n : Nat) : Except Error Nat :=
  if n = 0 then .error .lookup else accept previous offsets[n - 1]?

def streamStep (offsets : List Nat) (p previous n : Nat) : Except Error Nat :=
  if n = 0 then .error .lookup
  else if n ≤ p then .error .ordering
  else accept previous (offsets.drop p)[n - 1 - p]?

theorem step_matches (offsets : List Nat) (sorted : offsets.Pairwise (· < ·))
    (p previous n : Nat) (consumed : 0 < p → offsets[p - 1]? = some previous) :
    streamStep offsets p previous n = oldStep offsets p previous n := by
  by_cases zero : n = 0
  · simp [streamStep, oldStep, zero]
  by_cases back : n ≤ p
  · have hp := consumed (by omega)
    obtain ⟨hpBound, hpValue⟩ := List.getElem?_eq_some_iff.mp hp
    have hnBound : n - 1 < offsets.length := by omega
    have bound : offsets[n - 1] ≤ previous := by
      rw [← hpValue]
      by_cases same : n = p
      · subst n
        exact Nat.le_refl _
      · exact Nat.le_of_lt (sorted.rel_getElem_of_lt hnBound hpBound (by omega))
    simp [streamStep, oldStep, zero, back, List.getElem?_eq_getElem hnBound, accept, bound]
  · have index : p + (n - 1 - p) = n - 1 := by omega
    simp [streamStep, oldStep, zero, back, List.getElem?_drop, index]

def cuts (step : Nat → Nat → Nat → Except Error Nat) (p previous : Nat) :
    List Nat → Except Error (List Nat)
  | [] => .ok []
  | n :: rest => do
    let offset ← step p previous n
    let tail ← cuts step n offset rest
    return offset :: tail

theorem cuts_match (offsets : List Nat) (sorted : offsets.Pairwise (· < ·))
    (requests : List Nat) (p previous : Nat)
    (consumed : 0 < p → offsets[p - 1]? = some previous) :
    cuts (streamStep offsets) p previous requests =
      cuts (oldStep offsets) p previous requests := by
  induction requests generalizing p previous with
  | nil => rfl
  | cons n rest ih =>
    simp only [cuts, step_matches offsets sorted p previous n consumed]
    cases h : oldStep offsets p previous n with
    | error error => rfl
    | ok offset =>
      have next : 0 < n → offsets[n - 1]? = some offset := by
        intro positive
        unfold oldStep at h
        rw [ite_eq_right (by omega)] at h
        cases lookup : offsets[n - 1]? with
        | none => simp [lookup, accept] at h
        | some position =>
          simp only [lookup, accept] at h
          split at h
          · contradiction
          · cases h
            rfl
      simp [Bind.bind, Except.bind, ih n offset next]

def finish (resolved : Except Error (List Nat)) (short : List Nat → Bool) :
    Except Error (List Nat) := do
  let offsets ← resolved
  if short offsets then throw .short else return offsets

theorem finished_matches (offsets : List Nat) (sorted : offsets.Pairwise (· < ·))
    (requests : List Nat) (short : List Nat → Bool) :
    finish (cuts (streamStep offsets) 0 0 requests) short =
      finish (cuts (oldStep offsets) 0 0 requests) short := by
  rw [cuts_match offsets sorted requests 0 0 (by omega)]

example : cuts (streamStep [0, 5]) 0 0 [1] = .error .ordering := by rfl
example : finish (cuts (streamStep [2, 5]) 0 0 [1, 3]) (fun _ => true) = .error .lookup := by rfl

end StreamedOffsets

namespace Whitespace

def trim (white : α → Bool) (xs : List α) : List α :=
  ((xs.dropWhile white).reverse.dropWhile white).reverse

private theorem drop_preserves_visible (white : α → Bool) (xs : List α) :
    (xs.dropWhile white).any (fun c => !white c) = xs.any (fun c => !white c) := by
  induction xs with
  | nil => rfl
  | cons c rest ih => cases h : white c <;> simp [List.dropWhile, List.any_cons, h, ih]

private theorem drop_nonempty (white : α → Bool) (xs : List α) :
    xs.any (fun c => !white c) = true ↔ xs.dropWhile white ≠ [] := by
  induction xs with
  | nil => simp
  | cons c rest ih => cases h : white c <;> simp [List.dropWhile, List.any_cons, h, ih]

theorem any_nonwhite_iff_trim_nonempty (white : α → Bool) (xs : List α) :
    xs.any (fun c => !white c) = true ↔ trim white xs ≠ [] := by
  unfold trim
  rw [List.reverse_ne_nil_iff, ← drop_nonempty, List.any_reverse, drop_preserves_visible]

end Whitespace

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
