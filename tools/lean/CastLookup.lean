import Init

namespace CastLookup

abbrev Chapter := Int × (Nat → Bool)

def firstCanonical (chapters : List Chapter) (index : Nat) : Option Int :=
  (chapters.find? fun chapter => chapter.2 index).map Prod.fst

def chapterPass (chapters : List Chapter) (found : Nat → Option Int) :
    Nat → Option Int :=
  chapters.foldl (fun found chapter index =>
    (found index).orElse fun () => if chapter.2 index then some chapter.1 else none) found

theorem chapter_pass_matches_per_name (chapters : List Chapter)
    (found : Nat → Option Int) (index : Nat) :
    chapterPass chapters found index =
      (found index).orElse fun () => firstCanonical chapters index := by
  induction chapters generalizing found with
  | nil => cases h : found index <;> simp [chapterPass, firstCanonical, h]
  | cons chapter rest ih =>
    change chapterPass rest _ index = _
    rw [ih]
    cases h : found index <;> cases hit : chapter.2 index <;>
      simp [firstCanonical, h, hit]

def appearance (canonical : Option Int) (aliasChapters : List Int) : Option Int :=
  canonical.orElse fun () => aliasChapters.min?

example : appearance (chapterPass [(9, fun _ => true), (2, fun _ => true)] (fun _ => none) 0)
    [7, 1] = some 9 := by decide

example : appearance (firstCanonical [] 0) [7, 1] = some 1 := by decide

end CastLookup
