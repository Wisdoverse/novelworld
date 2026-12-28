import Init

namespace CanonRows

structure ChapterRow where
  novel : Nat
  number : Int
  deriving DecidableEq

def rowsValid (novel : Nat) (requested seen : List Int) : List ChapterRow → Bool
  | [] => true
  | row :: rest => decide (row.novel = novel ∧ row.number ∈ requested ∧ row.number ∉ seen) &&
      rowsValid novel requested (row.number :: seen) rest

def sourceRows (novel : Nat) (requested : List Int) (rows : List ChapterRow) :
    Option (List ChapterRow) :=
  if requested.isEmpty then some []
  else if rowsValid novel requested [] rows then some rows else none

theorem validated_rows_are_scoped_and_distinct (novel : Nat) (requested seen : List Int)
    (rows : List ChapterRow) (accepted : rowsValid novel requested seen rows = true) :
    (∀ row ∈ rows, row.novel = novel ∧ row.number ∈ requested ∧ row.number ∉ seen) ∧
      (rows.map ChapterRow.number).Nodup := by
  induction rows generalizing seen with
  | nil => simp
  | cons row rest ih =>
    simp [rowsValid] at accepted
    obtain ⟨⟨owner, wanted, fresh⟩, acceptedRest⟩ := accepted
    obtain ⟨restScoped, restUnique⟩ := ih (row.number :: seen) acceptedRest
    constructor
    · intro selected member
      obtain rfl | inRest := List.mem_cons.mp member
      · exact ⟨owner, wanted, fresh⟩
      · have ⟨sameNovel, requestedNumber, notSeen⟩ := restScoped selected inRest
        exact ⟨sameNovel, requestedNumber, fun previous => notSeen (List.mem_cons_of_mem _ previous)⟩
    · rw [List.map_cons, List.nodup_cons]
      refine ⟨?_, restUnique⟩
      intro duplicate
      obtain ⟨other, selected, equalNumber⟩ := List.mem_map.mp duplicate
      exact (restScoped other selected).2.2 (List.mem_cons.mpr (.inl equalNumber))

theorem returned_rows_need_the_requested_novel_without_duplicates {novel : Nat}
    {requested : List Int} {rows observed : List ChapterRow}
    (returned : sourceRows novel requested rows = some observed) :
    (∀ row ∈ observed, row.novel = novel ∧ row.number ∈ requested) ∧
      (observed.map ChapterRow.number).Nodup := by
  cases empty : requested.isEmpty with
  | true => simp [sourceRows, empty] at returned; subst observed; simp
  | false =>
    simp [sourceRows, empty] at returned
    obtain ⟨valid, rfl⟩ := returned
    simpa using validated_rows_are_scoped_and_distinct novel requested [] rows valid

theorem scoped_distinct_rows_are_valid (novel : Nat) (requested seen : List Int)
    (rows : List ChapterRow)
    (inScope : ∀ row ∈ rows, row.novel = novel ∧ row.number ∈ requested ∧ row.number ∉ seen)
    (distinct : (rows.map ChapterRow.number).Nodup) :
    rowsValid novel requested seen rows = true := by
  induction rows generalizing seen with
  | nil => rfl
  | cons row rest ih =>
    rw [List.map_cons, List.nodup_cons] at distinct
    simp only [rowsValid, Bool.and_eq_true, decide_eq_true_eq]
    refine ⟨inScope row (by simp), ih (row.number :: seen) ?_ distinct.2⟩
    intro other member
    have ⟨owner, wanted, fresh⟩ := inScope other (List.mem_cons_of_mem _ member)
    refine ⟨owner, wanted, ?_⟩
    intro h
    obtain same | previous := List.mem_cons.mp h
    · exact distinct.1 (List.mem_map.mpr ⟨other, member, same⟩)
    · exact fresh previous

theorem nonempty_request_accepts_iff {novel : Nat} {requested : List Int}
    (nonempty : requested.isEmpty = false) (rows : List ChapterRow) :
    sourceRows novel requested rows = some rows ↔
      (∀ row ∈ rows, row.novel = novel ∧ row.number ∈ requested) ∧
        (rows.map ChapterRow.number).Nodup := by
  constructor
  · exact returned_rows_need_the_requested_novel_without_duplicates
  · intro ⟨inScope, distinct⟩
    have valid := scoped_distinct_rows_are_valid novel requested [] rows
      (by simpa using inScope) distinct
    simp [sourceRows, nonempty, valid]

theorem acceptance_independent_of_row_order {novel : Nat} {requested : List Int}
    {rows reordered : List ChapterRow} (sameRows : rows.Perm reordered) :
    (sourceRows novel requested rows).isSome = (sourceRows novel requested reordered).isSome := by
  cases empty : requested.isEmpty with
  | true => simp [sourceRows, empty]
  | false =>
    have accepts (r : List ChapterRow) :
        (sourceRows novel requested r).isSome = true ↔
          (∀ row ∈ r, row.novel = novel ∧ row.number ∈ requested) ∧
            (r.map ChapterRow.number).Nodup := by
      rw [← nonempty_request_accepts_iff empty]
      cases valid : rowsValid novel requested [] r <;> simp [sourceRows, empty, valid]
    rw [Bool.eq_iff_iff, accepts rows, accepts reordered]
    exact and_congr
      ⟨fun h row member => h row (sameRows.mem_iff.mpr member),
        fun h row member => h row (sameRows.mem_iff.mp member)⟩
      (sameRows.map ChapterRow.number).nodup_iff

example : sourceRows 4 [1, 2] [⟨4, 1⟩] = some [⟨4, 1⟩] ∧
    (2 : Int) ∉ ([⟨4, 1⟩] : List ChapterRow).map ChapterRow.number := by decide

example : sourceRows 4 [1, 2] [⟨5, 1⟩] = none ∧
    sourceRows 4 [1, 2] [⟨4, 3⟩] = none ∧
    sourceRows 4 [1, 2] [⟨4, 1⟩, ⟨4, 1⟩] = none ∧
    sourceRows 4 [] [⟨5, 1⟩] = some [] := by decide

structure ScriptClass where
  letter : Bool
  han : Bool
  kana : Bool
  deriving DecidableEq

def classify (code : Nat) (alphabetic : Bool) : ScriptClass :=
  ⟨alphabetic,
    decide ((0x3400 ≤ code ∧ code ≤ 0x9fff) ∨ (0xf900 ≤ code ∧ code ≤ 0xfaff) ∨
      (0x20000 ≤ code ∧ code ≤ 0x2fa1f)),
    decide ((0x3040 ≤ code ∧ code ≤ 0x30ff) ∨ (0x31f0 ≤ code ∧ code ≤ 0x31ff) ∨
      (0xff66 ≤ code ∧ code ≤ 0xff9d))⟩

def skipTranslation (source : List ScriptClass) : Bool :=
  let letters := source.countP ScriptClass.letter
  let han := source.countP ScriptClass.han
  let kana := source.countP ScriptClass.kana
  decide (0 < han ∧ letters * 2 ≤ han * 3 ∧ kana * 20 < letters)

theorem han_and_kana_thresholds (source : List ScriptClass) :
    skipTranslation source = true ↔
      source.countP ScriptClass.han > 0 ∧
        source.countP ScriptClass.han * 3 ≥ source.countP ScriptClass.letter * 2 ∧
        source.countP ScriptClass.kana * 20 < source.countP ScriptClass.letter := by
  simp [skipTranslation]

theorem uncounted_scalar_does_not_change_the_ratio (source : List ScriptClass) :
    skipTranslation (⟨false, false, false⟩ :: source) = skipTranslation source := by
  simp [skipTranslation]

private def han : ScriptClass := classify 0x4e00 true
private def romanLetter : ScriptClass := classify 0x2160 true
private def digit : ScriptClass := classify 0x30 false
private def kana : ScriptClass := classify 0x3042 true

example : skipTranslation [han, han, romanLetter, digit] = true ∧
    skipTranslation [han, han, romanLetter, romanLetter] = false := by decide

example : skipTranslation (kana :: List.replicate 19 han) = false ∧
    skipTranslation (kana :: List.replicate 20 han) = true ∧
    skipTranslation [digit] = false := by decide

theorem skipTranslation_perm {source reordered : List ScriptClass}
    (order : source.Perm reordered) :
    skipTranslation source = skipTranslation reordered := by
  simp only [skipTranslation,
    order.countP_eq ScriptClass.letter,
    order.countP_eq ScriptClass.han,
    order.countP_eq ScriptClass.kana]

def translationProbes (scalar : ScriptClass) : List Bool :=
  let asciiLetter := classify 0x41 true
  [[], [asciiLetter], [han, han],
    List.replicate 14 han ++ List.replicate 7 asciiLetter].map
      (fun initial => skipTranslation (initial ++ [scalar]))

theorem classified_scripts_disjoint (code : Nat) (alphabetic : Bool) :
    ¬ ((classify code alphabetic).han = true ∧ (classify code alphabetic).kana = true) := by
  simp [classify]
  omega

theorem translationProbes_injective (left right : ScriptClass)
    (leftDisjoint : ¬ (left.han = true ∧ left.kana = true))
    (rightDisjoint : ¬ (right.han = true ∧ right.kana = true))
    (same : translationProbes left = translationProbes right) : left = right := by
  rcases left with ⟨ll, lh, lk⟩
  rcases right with ⟨rl, rh, rk⟩
  cases ll <;> cases lh <;> cases lk <;> cases rl <;> cases rh <;> cases rk <;>
    first
    | rfl
    | exact False.elim (leftDisjoint (by decide))
    | exact False.elim (rightDisjoint (by decide))
    | revert same; decide +kernel

end CanonRows
