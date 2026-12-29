import Init

namespace QuoteRepair

variable {Byte Scalar Query Result : Type}

def projected (keep : Scalar → Bool) (source : List Scalar) : List Scalar :=
  source.filter keep

theorem reuse_projection
    (keep : Scalar → Bool) (source : List Scalar)
    (matchQuote : List Scalar → Query → Result) (before after : List Query) :
    let cached := projected keep source
    (before ++ after).map (fun query => matchQuote cached query) =
      before.map (fun query => matchQuote (projected keep source) query) ++
      after.map (fun query => matchQuote (projected keep source) query) := by
  simp [List.map_append]

theorem first_error_after_repair {Error : Type}
    (repair : Query → Query) (check : Query → Option Error) (fields : List Query) :
    (fields.map repair).findSome? check = fields.findSome? (fun field => check (repair field)) := by
  induction fields with
  | nil => rfl
  | cons field rest ih =>
    simp [List.findSome?, ih]

theorem original_span (before span after : List (List Byte)) :
    let source := (before ++ span ++ after).flatten
    let start := before.flatten.length
    let width := span.flatten.length
    start + width ≤ source.length ∧
      (source.drop start).take width = span.flatten := by
  simp [List.flatten_append, List.length_append]

theorem normalized_prefix_index
    (encode : Scalar → List Byte) (before after : List Scalar) (hit : Scalar) :
    let byte := (before.map encode).flatten.length
    let normalized := ((before ++ hit :: after).map encode).flatten
    normalized.take byte = (before.map encode).flatten ∧
      (before ++ hit :: after)[before.length]? = some hit := by
  simp [List.flatten_append]

def encodeExample (scalar : Char) : List Nat :=
    if scalar == '界' then [231, 149, 140] else [65]

theorem multibyte_prefix_witness :
    (['界'].map encodeExample).flatten.length = 3 ∧
      (['界', 'A'] : List Char)[1]? = some 'A' := by
  decide

theorem normalization_loses_original_bytes :
    projected (· != 44) ([65, 44, 66] : List Nat) ≠
      (([[65], [44], [66]] : List (List Nat)).flatten.drop 0).take 3 := by
  decide

end QuoteRepair
