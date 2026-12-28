import Init

namespace NovelWorld.CatalogLore

def start (index : Nat) : Nat := 1 + 1050 * index

def pieceLength (sourceLength index : Nat) : Nat :=
  min 1200 (sourceLength - (start index - 1))

theorem index_round_trip (index : Nat) : (start index - 1) / 1050 = index := by
  simp [start]

theorem slice_bounds {sourceLength index : Nat} (admitted : start index ≤ max sourceLength 1) :
    pieceLength sourceLength index ≤ 1200 ∧
    pieceLength sourceLength index ≤ sourceLength ∧
    start index - 1 + pieceLength sourceLength index ≤ sourceLength := by
  unfold pieceLength
  have cap := Nat.min_le_left 1200 (sourceLength - (start index - 1))
  have available := Nat.min_le_right 1200 (sourceLength - (start index - 1))
  have oneBased : 1 ≤ start index := by simp [start]
  simp only [Nat.max_def] at admitted
  split at admitted <;> omega

theorem window_overlap (index : Nat) : start index + 1200 = start (index + 1) + 150 := by
  unfold start
  omega

def pieces (source : List Char) : List (Nat × List Char) :=
  ((List.range ((max source.length 1 - 1) / 1050 + 1)).map fun index =>
    (index, ((source.drop (start index - 1)).take 1200).dropWhile (· == ' ')
      |>.reverse.dropWhile (· == ' ') |>.reverse)).filter fun piece => !piece.2.isEmpty

def backfill (source : List Char) (rows : List (Nat × List Char)) : List (Nat × List Char) :=
  match rows with
  | [] => pieces source
  | _ :: _ => rows

theorem any_row_blocks_repair (source text : List Char) (index : Nat)
    (rest : List (Nat × List Char)) :
    backfill source ((index, text) :: rest) = (index, text) :: rest := rfl

theorem fixed_source_replay (source : List Char) (rows : List (Nat × List Char)) :
    backfill source (backfill source rows) = backfill source rows := by
  cases rows with
  | cons => rfl
  | nil =>
    change backfill source (pieces source) = pieces source
    cases h : pieces source with
    | nil => exact h
    | cons => rfl

example : backfill [] [] = [] ∧ backfill [' ', ' '] [] = [] := by decide

example : backfill ['n', 'e', 'w'] [(1, ['o', 'l', 'd'])] = [(1, ['o', 'l', 'd'])] := by decide

example : backfill ['n', 'e', 'w'] [] = [(0, ['n', 'e', 'w'])] := by decide

end NovelWorld.CatalogLore
