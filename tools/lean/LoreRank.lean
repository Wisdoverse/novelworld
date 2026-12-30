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

-- Chapter, whole-text score, and word score observed in #1127, scaled by 10^7.
private def scorerFixture : List (Nat × Nat × Nat) :=
  [(1, 5925926, 5000000), (2, 4347826, 6250000), (3, 5294118, 5625000), (4, 10000000, 10000000)]

private def scorerOrder (score : Nat → Nat → Nat) (order : List Nat) : List (Nat × Nat) :=
  let hits := scoreThenFilter (fun row => score row.2.1 row.2.2)
    (fun n => decide (800000 ≤ n)) scorerFixture
  order.filterMap fun chapter =>
    (hits.find? fun pair => pair.1.1 == chapter).map fun pair => (chapter, pair.2)

theorem scorer_omissions_change_strict_top_three :
    let full := scorerOrder max [4, 2, 1, 3]
    let noWhole := scorerOrder (fun _ word => word) [4, 2, 3, 1]
    let noWord := scorerOrder (fun whole _ => whole) [4, 1, 3, 2]
    let strict := fun (a b : Nat × Nat) => b.2 < a.2
    [full, noWhole, noWord].map List.length = [4, 4, 4] ∧
      [full, noWhole, noWord].map (fun rows => (rows.take 3).map Prod.fst) =
        [[4, 2, 1], [4, 2, 3], [4, 1, 3]] ∧
      full.Pairwise strict ∧ noWhole.Pairwise strict ∧ noWord.Pairwise strict := by decide

end NovelWorld.LoreRank
