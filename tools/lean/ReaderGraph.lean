import Init

namespace ReaderGraph

structure Book where
  ready : Bool
  chapters : Nat
  deriving DecidableEq, Repr

structure Reads where
  ownedBook : Option Book
  firstProgress : Option Nat
  chapterExists : Bool
  relationships : Option (List Nat)
  lastProgress : Option Nat
  deriving Repr

inductive Read where
  | ownedBook | firstProgress | chapter | relationships | lastProgress
  deriving DecidableEq, Repr

inductive Result where
  | unavailable | empty | graph (relationships : List Nat)
  deriving DecidableEq, Repr

def decideGraph (r : Reads) : List Read × Result :=
  let bookRead := [Read.ownedBook]
  match r.ownedBook with
  | none => (bookRead, .unavailable)
  | some book =>
    if !book.ready then (bookRead, .empty)
    else if book.chapters = 0 then (bookRead, .unavailable)
    else
      let progressRead := bookRead ++ [.firstProgress]
      match r.firstProgress with
      | none => (progressRead, .unavailable)
      | some first =>
        if first = 0 ∨ book.chapters < first then (progressRead, .unavailable)
        else
          let chapterRead := progressRead ++ [.chapter]
          if !r.chapterExists then (chapterRead, .unavailable)
          else if first ≠ book.chapters then (chapterRead, .empty)
          else
            let relationRead := chapterRead ++ [.relationships]
            match r.relationships with
            | none => (relationRead, .unavailable)
            | some graph =>
              let finalRead := relationRead ++ [.lastProgress]
              match r.lastProgress with
              | none => (finalRead, .unavailable)
              | some last =>
                if last = first ∧ last = book.chapters then (finalRead, .graph graph)
                else (finalRead, .unavailable)

theorem graph_exposure_has_evidence (shown : (decideGraph r).2 = .graph graph) :
    ∃ book, r.ownedBook = some book ∧ book.ready = true ∧ 0 < book.chapters ∧
      r.firstProgress = some book.chapters ∧ r.chapterExists = true ∧
      r.relationships = some graph ∧ r.lastProgress = some book.chapters ∧
      (decideGraph r).1 = [.ownedBook, .firstProgress, .chapter, .relationships, .lastProgress] := by
  cases owned : r.ownedBook with
  | none => simp [decideGraph, owned] at shown
  | some book =>
    by_cases ready : book.ready = true
    · by_cases zero : book.chapters = 0
      · simp [decideGraph, owned, ready, zero] at shown
      · cases incoming : r.firstProgress with
        | none => simp [decideGraph, owned, ready, zero, incoming] at shown
        | some first =>
          by_cases invalid : first = 0 ∨ book.chapters < first
          · simp [decideGraph, owned, ready, zero, incoming, invalid] at shown
          · by_cases chapter : r.chapterExists = true
            · by_cases complete : first = book.chapters
              · cases graphRead : r.relationships with
                | none => simp [decideGraph, owned, ready, zero, incoming, chapter,
                    complete, graphRead] at shown
                | some payload =>
                  cases lastRead : r.lastProgress with
                  | none => simp [decideGraph, owned, ready, zero, incoming, chapter,
                      complete, graphRead, lastRead] at shown
                  | some last =>
                    by_cases final : last = book.chapters
                    · have same : payload = graph := by
                        simpa [decideGraph, owned, ready, zero, incoming, chapter,
                          complete, graphRead, lastRead, final] using shown
                      refine ⟨book, rfl, ready, by omega, congrArg some complete,
                        chapter, congrArg some same, congrArg some final, ?_⟩
                      simp [decideGraph, owned, ready, zero, incoming, chapter,
                        complete, graphRead, lastRead, final]
                    · simp [decideGraph, owned, ready, zero, incoming, chapter,
                        complete, graphRead, lastRead, final] at shown
              · simp [decideGraph, owned, ready, zero, incoming, invalid, chapter, complete] at shown
            · simp [decideGraph, owned, ready, zero, incoming, invalid, chapter] at shown
    · simp [decideGraph, owned, ready] at shown

theorem rewind_prevents_exposure (first : r.firstProgress = some before)
    (last : r.lastProgress = some after) (rewound : after < before) :
    (decideGraph r).2 ≠ .graph graph := by
  intro shown
  obtain ⟨book, _, _, _, initial, _, _, final, _⟩ := graph_exposure_has_evidence shown
  simp [first] at initial
  simp [last] at final
  omega

def finished : Reads := ⟨some ⟨true, 4⟩, some 4, true, some [17], some 4⟩

example : decideGraph { finished with lastProgress := some 3 } =
    ([.ownedBook, .firstProgress, .chapter, .relationships, .lastProgress], .unavailable) := by decide

example : decideGraph { finished with ownedBook := some ⟨false, 4⟩ } =
    ([.ownedBook], .empty) := by decide

example : decideGraph { finished with firstProgress := some 3 } =
    ([.ownedBook, .firstProgress, .chapter], .empty) := by decide

def laterRewind : Nat := 3

example : (decideGraph finished).2 = .graph [17] ∧ laterRewind < 4 := by decide

end ReaderGraph
