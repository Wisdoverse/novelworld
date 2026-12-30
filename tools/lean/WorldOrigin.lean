import Init

namespace WorldOrigin

structure Search (α : Type _) where
  visited : List α
  rest : List α
  found : Bool

-- A search compares each visited entry, including the first match.
def seek [DecidableEq α] (item : α) : List α → Search α
  | [] => ⟨[], [], false⟩
  | candidate :: rest =>
    if candidate = item then ⟨[candidate], rest, true⟩
    else
      let tail := seek item rest
      { tail with visited := candidate :: tail.visited }

def stock [DecidableEq α] (current : List α) : List α → Bool × Nat
  | [] => (true, 0)
  | item :: origin =>
    let hit := seek item current
    if hit.found then
      let later := stock current origin
      (later.1, hit.visited.length + later.2)
    else (false, hit.visited.length)

-- The cursor starts between `earlier` and `remaining`. On a miss only
-- `earlier` is searched as fallback, and the next cursor is at the end.
def scan [DecidableEq α] : List α → List α → List α → Bool × Nat
  | _, _, [] => (true, 0)
  | earlier, remaining, item :: origin =>
    let hit := seek item remaining
    if hit.found then
      let later := scan (earlier ++ hit.visited) hit.rest origin
      (later.1, hit.visited.length + later.2)
    else
      let fallback := seek item earlier
      if fallback.found then
        let later := scan (earlier ++ remaining) [] origin
        (later.1, remaining.length + fallback.visited.length + later.2)
      else (false, remaining.length + fallback.visited.length)

private theorem seek_partition [DecidableEq α] (item : α) (rows : List α) :
    (seek item rows).visited ++ (seek item rows).rest = rows := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    by_cases h : row = item <;> simp [seek, h, ih]

private theorem seek_found [DecidableEq α] (item : α) (rows : List α) :
    (seek item rows).found = true ↔ item ∈ rows := by
  induction rows with
  | nil => simp [seek]
  | cons row rest ih =>
    by_cases h : row = item
    · subst row; simp [seek]
    · have h' : item ≠ row := Ne.symm h
      simp [seek, h, h', ih]

private theorem seek_prefix_cost [DecidableEq α] (item : α) (earlier remaining : List α) :
    (seek item earlier).visited.length ≤ (seek item (earlier ++ remaining)).visited.length := by
  induction earlier with
  | nil => simp [seek]
  | cons row rest ih =>
    by_cases h : row = item <;> simp [seek, h, ih]

private theorem seek_miss_append [DecidableEq α] (item : α) (earlier remaining : List α)
    (miss : (seek item remaining).found = false) :
    (seek item (earlier ++ remaining)).found = (seek item earlier).found := by
  have absent : item ∉ remaining := fun mem => by
    rw [(seek_found item remaining).2 mem] at miss
    contradiction
  exact Bool.eq_iff_iff.mpr (by simp [seek_found, List.mem_append, absent])

private theorem stock_decision [DecidableEq α] (current origin : List α) :
    (stock current origin).1 = origin.all (fun item => decide (item ∈ current)) := by
  induction origin with
  | nil => rfl
  | cons item rest ih =>
    by_cases h : item ∈ current
    · simp [stock, (seek_found item current).2 h, h, ih]
    · have miss : (seek item current).found = false := by
        cases located : (seek item current).found
        · rfl
        · exact False.elim (h ((seek_found item current).1 located))
      simp [stock, miss, h]

private theorem scan_bounds [DecidableEq α] (earlier remaining origin : List α) :
    (scan earlier remaining origin).1 = (stock (earlier ++ remaining) origin).1 ∧
      (scan earlier remaining origin).2 ≤ (stock (earlier ++ remaining) origin).2 + remaining.length := by
  induction origin generalizing earlier remaining with
  | nil => simp [scan, stock]
  | cons item origin ih =>
    cases forward : (seek item remaining).found with
    | true =>
      have member := (seek_found item remaining).1 forward
      have whole := (seek_found item (earlier ++ remaining)).2 (List.mem_append_right _ member)
      have partition := seek_partition item remaining
      have length := congrArg List.length partition
      simp only [List.length_append] at length
      have later := ih (earlier ++ (seek item remaining).visited) (seek item remaining).rest
      rw [List.append_assoc, partition] at later
      simp only [scan, stock, forward, whole, ite_true]
      exact ⟨later.1, by have := later.2; omega⟩
    | false =>
      have whole := seek_miss_append item earlier remaining forward
      have price := seek_prefix_cost item earlier remaining
      cases fallback : (seek item earlier).found with
      | true =>
        have later := ih (earlier ++ remaining) []
        simp [scan, stock, forward, whole, fallback] at *
        exact ⟨later.1, by have := later.2; omega⟩
      | false =>
        simp [scan, stock, forward, whole, fallback]
        omega

theorem decision_eq_contains [DecidableEq α] [BEq α] [LawfulBEq α] (origin current : List α) :
    (scan [] current origin).1 = origin.all (fun item => current.contains item) := by
  rw [(scan_bounds [] current origin).1, List.nil_append, stock_decision]
  congr 1
  funext item
  exact Bool.eq_iff_iff.mpr (by simp)

theorem count_le_stock_add_length [DecidableEq α] (origin current : List α) :
    (scan [] current origin).2 ≤ (stock current origin).2 + current.length := by
  simpa using (scan_bounds [] current origin).2

private theorem seek_sublist [DecidableEq α] (item : α) (origin remaining : List α)
    (ordered : List.Sublist (item :: origin) remaining) :
    (seek item remaining).found = true ∧ List.Sublist origin (seek item remaining).rest := by
  induction remaining with
  | nil => simp at ordered
  | cons row rest ih =>
    rcases List.sublist_cons_iff.mp ordered with skipped | ⟨tail, equal, matched⟩
    · by_cases h : row = item
      · have tailOrdered := (List.sublist_cons_self item origin).trans skipped
        simp [seek, h, tailOrdered]
      · simpa [seek, h] using ih skipped
    · cases equal
      simp [seek, matched]

theorem ordered_subsequence_bound [DecidableEq α] (earlier remaining origin : List α)
    (ordered : List.Sublist origin remaining) :
    (scan earlier remaining origin).1 = true ∧ (scan earlier remaining origin).2 ≤ remaining.length := by
  induction origin generalizing earlier remaining with
  | nil => simp [scan]
  | cons item rest ih =>
    obtain ⟨found, tailOrdered⟩ := seek_sublist item rest remaining ordered
    have later := ih (earlier ++ (seek item remaining).visited) (seek item remaining).rest tailOrdered
    have length := congrArg List.length (seek_partition item remaining)
    simp only [List.length_append] at length
    simp only [scan, found, ite_true]
    exact ⟨later.1, by have := later.2; omega⟩

theorem scan_prefix_exact [DecidableEq α] (earlier origin extension : List α) :
    scan earlier (origin ++ extension) origin = (true, origin.length) := by
  induction origin generalizing earlier with
  | nil => rfl
  | cons item rest ih => simp [scan, seek, ih, Nat.add_comm]

private theorem stock_skip_head [DecidableEq α] (head : α) (current origin : List α)
    (different : head ∉ origin) (members : ∀ item ∈ origin, item ∈ current) :
    (stock (head :: current) origin).2 = origin.length + (stock current origin).2 := by
  induction origin with
  | nil => rfl
  | cons item rest ih =>
    have unequal : head ≠ item := fun equal => different (by simp [equal])
    have found := (seek_found item current).2 (members item (by simp))
    have restDifferent : head ∉ rest := fun mem => different (List.mem_cons_of_mem _ mem)
    have restMembers : ∀ other ∈ rest, other ∈ current :=
      fun other mem => members other (List.mem_cons_of_mem _ mem)
    have later := ih restDifferent restMembers
    simp [stock, seek, unequal, found]
    omega

private theorem stock_distinct_prefix_doubled [DecidableEq α] (origin extension : List α)
    (distinct : origin.Nodup) :
    2 * (stock (origin ++ extension) origin).2 = origin.length * (origin.length + 1) := by
  induction origin with
  | nil => rfl
  | cons item rest ih =>
    obtain ⟨different, tailDistinct⟩ := List.nodup_cons.mp distinct
    have tail := ih tailDistinct
    have shift := stock_skip_head item (rest ++ extension) rest different
      (fun other mem => List.mem_append_left _ mem)
    simp only [List.cons_append, stock, seek, List.length_cons]
    rw [shift]
    simp [Nat.add_mul, Nat.mul_add] at *
    omega

theorem stock_distinct_prefix_exact [DecidableEq α] (origin extension : List α)
    (distinct : origin.Nodup) :
    (stock (origin ++ extension) origin).2 = origin.length * (origin.length + 1) / 2 := by
  have doubled := stock_distinct_prefix_doubled origin extension distinct
  omega

theorem limit_256 (extension : List Nat) :
    scan [] (List.range 256 ++ extension) (List.range 256) = (true, 256) ∧
      (stock (List.range 256 ++ extension) (List.range 256)).2 = 32896 := by
  simp [scan_prefix_exact, stock_distinct_prefix_exact _ _ List.nodup_range]

theorem fallback_required :
    let rows := [2, 1, 3]
    (seek 2 (seek 1 rows).rest).found = false ∧
      scan [] rows [1, 2, 3] = (true, 7) := by decide

theorem duplicate_membership : scan [] [7] [7, 7, 7] = (true, 3) := by decide

theorem id_only_accepts_rewrite :
    let current := [(1, 20)]
    let origin := [(1, 10)]
    (scan [] current origin).1 = false ∧
      (scan [] (current.map Prod.fst) (origin.map Prod.fst)).1 = true := by decide

theorem swapped_prefix_overhead (tail : List Nat) (absent : 2 ∉ tail) :
    stock (2 :: 1 :: tail) [1, 2] = (true, 3) ∧
      scan [] (2 :: 1 :: tail) [1, 2] = (true, tail.length + 3) := by
  have miss : (seek 2 tail).found = false := Bool.eq_false_iff.mpr (by simp [seek_found, absent])
  simp [stock, scan, seek, miss, Nat.add_comm, Nat.add_left_comm]

theorem swapped_order_can_cost_more :
    stock ([2, 1, 3, 4, 5] : List Nat) [1, 2] = (true, 3) ∧
      scan [] [2, 1, 3, 4, 5] [1, 2] = (true, 6) := by decide

end WorldOrigin
