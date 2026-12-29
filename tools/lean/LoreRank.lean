import Init

namespace NovelWorld.LoreRank

variable {Row Score Result : Type}

def filterThenScore (score : Row → Score) (admits : Score → Bool)
    (rows : List Row) : List (Row × Score) :=
  (rows.filter fun row => admits (score row)).map fun row => (row, score row)

def scoreThenFilter (score : Row → Score) (admits : Score → Bool)
    (rows : List Row) : List (Row × Score) :=
  (rows.map fun row => (row, score row)).filter fun pair => admits pair.2

theorem ordered_pairs (score : Row → Score) (admits : Score → Bool) (rows : List Row) :
    filterThenScore score admits rows = scoreThenFilter score admits rows := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    unfold filterThenScore scoreThenFilter at ih ⊢
    cases hit : admits (score row) <;> simp [hit, ih]

theorem ranked_limit (score : Row → Score) (admits : Score → Bool)
    (rank : List (Row × Score) → List Result) (rows : List Row) (limit : Nat) :
    (rank (filterThenScore score admits rows)).take limit =
      (rank (scoreThenFilter score admits rows)).take limit := by
  rw [ordered_pairs]

-- For the observed plan shape, the first pass scores n rows and the second scores hits.
theorem two_pass_evaluations_le_twice_rows (score : Row → Score) (admits : Score → Bool)
    (rows : List Row) :
    rows.length + (filterThenScore score admits rows).length ≤ 2 * rows.length := by
  have hits := List.length_filter_le (fun row => admits (score row)) rows
  simp only [filterThenScore, List.length_map]
  omega

theorem premature_limit_can_drop_a_hit :
    let rows := [0, 5]
    let admits := fun (score : Nat) => decide (3 ≤ score)
    scoreThenFilter id admits (rows.take 1) = [] ∧
      (scoreThenFilter id admits rows).take 1 = [(5, 5)] := by decide

theorem strict_threshold_can_drop_ties :
    let rows := [(1, 4), (2, 4), (3, 5)]
    let score : Nat × Nat → Nat := Prod.snd
    scoreThenFilter score (fun n => decide (4 ≤ n)) rows =
      [((1, 4), 4), ((2, 4), 4), ((3, 5), 5)] ∧
    scoreThenFilter score (fun n => decide (4 < n)) rows = [((3, 5), 5)] := by decide

end NovelWorld.LoreRank
