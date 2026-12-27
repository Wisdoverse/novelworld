import Init

namespace HistoryOrder

abbrev Key := List Int

def descending (rank : Nat) : Int := -(Int.ofNat rank)

def turnKey : Option Nat → Int × Int
  | none => (1, 0)
  | some id => (0, descending id)

inductive Role where
  | character | user | other

def roleRank : Role → Int
  | .character => 0
  | .user => 1
  | .other => 2

def chatKey (time : Nat) (turn : Option Nat) (role : Role) (id : Nat) : Key :=
  [descending time, (turnKey turn).1, (turnKey turn).2, roleRank role, descending id]

def memoryKey (importance : Int) (time id : Nat) : Key :=
  [-importance, descending time, descending id]

def journeyKey (time id : Nat) : Key := [descending time, descending id]

private def keyBefore (left right : Key) : Bool := (compare left right).isLE

def order (keys : List Key) : List Key := keys.mergeSort keyBefore

theorem order_preserves_candidates (keys : List Key) : (order keys).Perm keys :=
  List.mergeSort_perm _ _

theorem order_is_sorted (keys : List Key) :
    (order keys).Pairwise (fun left right => (compare left right).isLE) := by
  apply List.pairwise_mergeSort
  · intro _ _ _
    exact Std.TransOrd.isLE_trans
  · intro left right
    cases h : compare left right <;>
      simp [h, ← Std.OrientedCmp.isGE_eq_isLE (cmp := compare)]

theorem same_snapshot_same_order {left right : List Key} (sameRows : left.Perm right) :
    order left = order right := by
  have permutation := (order_preserves_candidates left).trans
    (sameRows.trans (order_preserves_candidates right).symm)
  apply permutation.eq_of_pairwise _ (order_is_sorted left) (order_is_sorted right)
  intro x y _ _ le ge
  exact Std.compare_eq_iff_eq.mp (Std.OrientedCmp.isLE_antisymm le ge)

theorem chat_tie_requires_same_id {t u : Nat} {s v : Option Nat} {r q : Role}
    {id other : Nat} (tie : compare (chatKey t s r id) (chatKey u v q other) = .eq) :
    id = other := by
  have keys := congrArg List.getLast? (Std.compare_eq_iff_eq.mp tie)
  simp [chatKey, descending] at keys
  omega

theorem memory_tie_requires_same_id {i j : Int} {t u id other : Nat}
    (tie : compare (memoryKey i t id) (memoryKey j u other) = .eq) : id = other := by
  have keys := congrArg List.getLast? (Std.compare_eq_iff_eq.mp tie)
  simp [memoryKey, descending] at keys
  omega

theorem journey_tie_requires_same_id {t u id other : Nat}
    (tie : compare (journeyKey t id) (journeyKey u other) = .eq) : id = other := by
  have keys := congrArg List.getLast? (Std.compare_eq_iff_eq.mp tie)
  simp [journeyKey, descending] at keys
  omega

def page (ordered : List α) (offset limit : Nat) : List α :=
  (ordered.drop offset).take limit

theorem nonempty_page_starts_at_offset (ordered : List α) (offset limit : Nat) :
    (page ordered offset (limit + 1)).head? = ordered[offset]? := by
  simp [page, List.head?_take]

def pages (ordered : List α) : List Nat → List α
  | [] => []
  | limit :: limits => page ordered 0 limit ++ pages (ordered.drop limit) limits

theorem adjacent_pages (ordered : List α) (offset first second : Nat) :
    page ordered offset first ++ page ordered (offset + first) second =
      page ordered offset (first + second) := by
  rw [page, page, page, ← List.drop_drop]
  let combined := (ordered.drop offset).take (first + second)
  change (ordered.drop offset).take first ++ ((ordered.drop offset).drop first).take second = combined
  have front : combined.take first = (ordered.drop offset).take first := by
    simp [combined, List.take_take, show min first (first + second) = first by omega]
  have rest : combined.drop first = ((ordered.drop offset).drop first).take second := by
    simp [combined, List.drop_take, show first + second - first = second by omega]
  rw [← front, ← rest, List.take_append_drop]

theorem pages_partition_order (ordered : List α) (limits : List Nat) :
    pages ordered limits ++ ordered.drop limits.sum = ordered := by
  induction limits generalizing ordered with
  | nil => simp [pages]
  | cons limit limits ih =>
    simp only [pages, List.sum_cons, page, List.drop_zero, List.append_assoc]
    rw [← List.drop_drop, ih, List.take_append_drop]

def recentPrompt (keys : List Key) (limit : Nat) : List Key :=
  (page (order keys) 0 limit).reverse

theorem prompt_displays_the_selected_newest (keys : List Key) (limit : Nat) :
    (recentPrompt keys limit).reverse = (order keys).take limit := by
  simp [recentPrompt, page]

theorem prompt_is_oldest_first (keys : List Key) (limit : Nat) :
    (recentPrompt keys limit).Pairwise (fun left right => (compare right left).isLE) := by
  apply List.pairwise_reverse.mpr
  exact (order_is_sorted keys).take

structure MemoryRank where
  importance : Int
  time : Nat
  id : Nat
  deriving DecidableEq

private def layerBefore (left right : MemoryRank) : Bool :=
  keyBefore (memoryKey left.importance left.time left.id)
    (memoryKey right.importance right.time right.id)

private def journeyBefore (left right : MemoryRank) : Bool :=
  keyBefore (journeyKey left.time left.id) (journeyKey right.time right.id)

-- Permanent candidates apply each bucket's limit before ordering the union.
def permanentCandidates (journey legacy : List MemoryRank) (jLimit lLimit : Nat) :
    List MemoryRank :=
  let journey := (journey.mergeSort journeyBefore).take jLimit
  let legacy := (legacy.mergeSort layerBefore).take lLimit
  journey.mergeSort layerBefore ++ legacy

theorem permanent_limits_apply_per_bucket (journey legacy : List MemoryRank)
    (jLimit lLimit : Nat) : (permanentCandidates journey legacy jLimit lLimit).length =
      min jLimit journey.length + min lLimit legacy.length := by
  simp [permanentCandidates]

example : order [chatKey 8 (some 6) .user 9, chatKey 8 (some 6) .character 7,
    chatKey 8 none .character 8, chatKey 8 (some 7) .user 5,
    chatKey 8 (some 6) .character 10] =
    [chatKey 8 (some 7) .user 5, chatKey 8 (some 6) .character 10,
     chatKey 8 (some 6) .character 7, chatKey 8 (some 6) .user 9,
     chatKey 8 none .character 8] := by
  simp (config := { decide := true }) [order, List.mergeSort, List.merge, keyBefore]

example : order [memoryKey 8 7 11, memoryKey 7 8 15, memoryKey 8 7 12] =
    [memoryKey 8 7 12, memoryKey 8 7 11, memoryKey 7 8 15] := by
  simp (config := { decide := true }) [order, List.mergeSort, keyBefore]

example : permanentCandidates [⟨9, 2, 1⟩, ⟨7, 3, 5⟩, ⟨8, 3, 6⟩] [⟨10, 4, 8⟩] 2 1 =
    [⟨8, 3, 6⟩, ⟨7, 3, 5⟩, ⟨10, 4, 8⟩] := by
  simp (config := { decide := true }) [permanentCandidates, List.mergeSort, journeyBefore, keyBefore]

-- Without the last column, distinct rows in the same turn can compare equal.
example : chatKey 8 (some 6) .character 7 ≠ chatKey 8 (some 6) .character 10 ∧
    (chatKey 8 (some 6) .character 7).dropLast =
      (chatKey 8 (some 6) .character 10).dropLast := by decide

-- A new first row shifts a second OFFSET page back onto the prior first page.
example :
    page (order [memoryKey 7 2 2, memoryKey 7 1 1]) 0 1 = [memoryKey 7 2 2] ∧
    page (order [memoryKey 7 3 3, memoryKey 7 2 2, memoryKey 7 1 1]) 1 1 =
      [memoryKey 7 2 2] := by
  simp (config := { decide := true }) [page, order, List.mergeSort]

end HistoryOrder
