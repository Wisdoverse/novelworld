import Init

namespace WorldEvolutionRead

inductive Projection where
  | choice | continuation
  deriving DecidableEq

inductive ChapterRead where
  | stored (projection : Projection)
  | canonical
  | legacy
  deriving DecidableEq

def chooseRead (extended : Bool) : Option Projection → ChapterRead
  | some projection => .stored projection
  | none => if extended then .canonical else .legacy

theorem stored_projection_precedes_admission (extended : Bool) (projection : Projection) :
    chooseRead extended (some projection) = .stored projection := rfl

theorem absent_projection_after_admission : chooseRead true none = .canonical := rfl

theorem admitted_reads_never_delegate (projections : List (Option Projection)) :
    ChapterRead.legacy ∉ projections.map (chooseRead true) := by
  intro found
  obtain ⟨projection, _, result⟩ := List.mem_map.mp found
  cases projection <;> cases result

example : [none, some .continuation, some .choice, none].map (chooseRead true) =
    [.canonical, .stored .continuation, .stored .choice, .canonical] := by decide

example : chooseRead false none = .legacy := rfl

end WorldEvolutionRead
