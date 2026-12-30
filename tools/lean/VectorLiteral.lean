import Init

namespace VectorLiteral

inductive Piece where
  | openBracket | comma | closeBracket
  | rendered (text : String)
  deriving DecidableEq

def tailPieces : List String → List Piece
  | [] => []
  | value :: rest => .comma :: .rendered value :: tailPieces rest

def joined : List String → List Piece
  | [] => [.openBracket, .closeBracket]
  | value :: rest => [.openBracket, .rendered value] ++ tailPieces rest ++ [.closeBracket]

def pushTail (buffer : List Piece) (text : String) : List Piece :=
  buffer ++ [.comma, .rendered text]

def direct : List String → List Piece
  | [] => [.openBracket, .closeBracket]
  | value :: rest =>
    rest.foldl pushTail [.openBracket, .rendered value] ++ [.closeBracket]

theorem tail_keeps_order (values : List String) (buffer : List Piece) :
    values.foldl pushTail buffer = buffer ++ tailPieces values := by
  induction values generalizing buffer with
  | nil => simp [tailPieces]
  | cons value rest ih =>
    simp [List.foldl, ih, pushTail, tailPieces, List.append_assoc]

theorem direct_matches_joined (values : List String) : direct values = joined values := by
  cases values <;> simp [direct, joined, tail_keeps_order]

example : direct ["-0", "1.25"] =
    [.openBracket, .rendered "-0", .comma, .rendered "1.25", .closeBracket] := by decide

-- ASCII punctuation takes one UTF-8 byte; rendered text uses its UTF-8 byte count.
def Piece.bytes : Piece → Nat
  | .rendered text => text.utf8ByteSize
  | _ => 1

def bytes (pieces : List Piece) : Nat := (pieces.map Piece.bytes).sum

theorem tail_byte_bound (values : List String)
    (positive : ∀ value ∈ values, 0 < String.utf8ByteSize value) :
    2 * values.length ≤ bytes (tailPieces values) := by
  induction values with
  | nil => simp [tailPieces, bytes]
  | cons value rest ih =>
    have head := positive value (by simp)
    have tail := ih (fun text member => positive text (by simp [member]))
    simp [tailPieces, bytes, Piece.bytes] at tail ⊢
    omega

theorem direct_lower_bound (values : List String)
    (positive : ∀ value ∈ values, 0 < String.utf8ByteSize value) :
    max 2 (2 * values.length + 1) ≤ bytes (direct values) := by
  rw [direct_matches_joined]
  cases values with
  | nil => decide
  | cons value rest =>
    have head := positive value (by simp)
    have tail := tail_byte_bound rest (fun text member => positive text (by simp [member]))
    simp [joined, bytes, Piece.bytes] at tail ⊢
    omega

end VectorLiteral
