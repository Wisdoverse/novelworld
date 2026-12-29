import Init

namespace ImportShelf

def partition (confirmed uncertain : Nat) (files : List File) :
    List File × List File × List File :=
  (files.take confirmed, (files.drop confirmed).take uncertain,
    (files.drop confirmed).drop uncertain)

theorem partition_preserves_order (confirmed uncertain : Nat) (files : List File) :
    let (accepted, unknown, remainder) := partition confirmed uncertain files
    accepted ++ unknown ++ remainder = files := by
  simp only [partition]
  rw [List.append_assoc, List.take_append_drop, List.take_append_drop]

theorem partition_recovers_exact_regions (accepted unknown remainder : List File) :
    partition accepted.length unknown.length (accepted ++ unknown ++ remainder) =
      (accepted, unknown, remainder) := by
  simp [partition, List.append_assoc]

theorem uncertain_request_excludes_only_its_files :
    partition 2 2 ["a", "b", "c", "d", "e"] = (["a", "b"], ["c", "d"], ["e"]) := by
  decide

end ImportShelf
