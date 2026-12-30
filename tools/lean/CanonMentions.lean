import Init

namespace CanonMentions

def starts (test : List α → Bool) : List α → Nat → List Nat
  | [], _ => []
  | scalar :: rest, index =>
    let later := starts test rest (index + 1)
    if test (scalar :: rest) then index :: later else later

theorem one_scalar_step_visits_every_matching_start (test : List α → Bool)
    (source : List α) (start index : Nat) :
    index ∈ starts test source start ↔
      ∃ offset, offset < source.length ∧ index = start + offset ∧
        test (source.drop offset) = true := by
  induction source generalizing start with
  | nil => simp [starts]
  | cons scalar rest ih =>
    constructor
    · intro member
      cases h : test (scalar :: rest)
      · have tail : index ∈ starts test rest (start + 1) := by simpa [starts, h] using member
        obtain ⟨offset, bound, position, matched⟩ := (ih (start + 1)).mp tail
        exact ⟨offset + 1, by simp; omega, by omega, by simpa using matched⟩
      · simp [starts, h] at member
        obtain rfl | tail := member
        · exact ⟨0, by simp, by simp, by simpa using h⟩
        · obtain ⟨offset, bound, position, matched⟩ := (ih (start + 1)).mp tail
          exact ⟨offset + 1, by simp; omega, by omega, by simpa using matched⟩
    · rintro ⟨offset, bound, position, matched⟩
      cases offset with
      | zero =>
        simp at position matched
        simp [starts, matched, position]
      | succ offset =>
        have innerBound : offset < rest.length := by simp at bound; omega
        have tail := (ih (start + 1)).mpr
          ⟨offset, innerBound, by omega, by simpa using matched⟩
        cases h : test (scalar :: rest) <;> simp [starts, h, tail]

def charBytes (ch : Char) : Nat :=
  if ch.toNat < 0x80 then 1 else if ch.toNat < 0x800 then 2 else
    if ch.toNat < 0x10000 then 3 else 4

def textBytes (text : List Char) : Nat := (text.map charBytes).sum

def byteAt (text : List Char) (index : Nat) : Nat := textBytes (text.take index)

def windowLow (mentionEnd otherBytes : Nat) : Nat := mentionEnd - otherBytes

def windowHigh (textBytes mentionStart otherBytes : Nat) : Nat :=
  min (mentionStart + otherBytes) textBytes

theorem limited_window_is_exactly_the_covering_window (length start finish longer offset : Nat)
    (inText : offset + longer ≤ length) :
    (windowLow finish longer ≤ offset ∧ offset + longer ≤ windowHigh length start longer) ↔
      (offset ≤ start ∧ finish ≤ offset + longer) := by
  simp only [windowLow, windowHigh, Nat.le_min]
  omega

def allAscii (text : List Char) : Bool := text.all (fun ch => decide (ch.toNat < 128))

def asciiLower (ch : Char) : Char :=
  if 'A'.toNat ≤ ch.toNat ∧ ch.toNat ≤ 'Z'.toNat then Char.ofNat (ch.toNat + 32) else ch

def foldCase (ascii : Bool) (text : List Char) : List Char :=
  if ascii then text.map asciiLower else text

def asciiWord (ch : Char) : Bool :=
  decide (('a'.toNat ≤ (asciiLower ch).toNat ∧ (asciiLower ch).toNat ≤ 'z'.toNat) ∨
    ('0'.toNat ≤ ch.toNat ∧ ch.toNat ≤ '9'.toNat) ∨ ch = '_')

def wordEdges (source : List Char) (start width : Nat) : Bool :=
  !(source.take start).getLast?.any asciiWord && !(source[start + width]?).any asciiWord

theorem ascii_edge_guard_checks_both_neighbors (source : List Char) (start width : Nat) :
    wordEdges source start width = true ↔
      (source.take start).getLast?.any asciiWord = false ∧
        (source[start + width]?).any asciiWord = false := by
  simp [wordEdges]

def matchesPrefix (needle source : List Char) : Bool := decide (source.take needle.length = needle)

def hiddenByLonger (name text : List Char) (ascii : Bool) (known : List (List Char))
    (candidate : Nat) : Bool :=
  let begin := byteAt text candidate
  let finish := begin + textBytes name
  let length := textBytes text
  known.any fun spelling =>
    let other := foldCase ascii spelling
    let width := textBytes other
    decide (textBytes name < width ∧ width ≤ length) &&
      !(starts (matchesPrefix name) other 0).isEmpty &&
      (starts (matchesPrefix other) text 0).any fun index =>
        let offset := byteAt text index
        decide (windowLow finish width ≤ offset ∧ offset + width ≤ windowHigh length begin width)

def sourceNameOffset (source name : List Char) (known : List (List Char)) : Option Nat :=
  let ascii := allAscii name
  if name.isEmpty || (!ascii && decide (name.length = 1)) then none
  else
    let text := foldCase ascii source
    let name := foldCase ascii name
    ((starts (matchesPrefix name) text 0).find? fun start =>
      (!ascii || wordEdges text start name.length) && !hiddenByLonger name text ascii known start).map
      (byteAt text)

theorem single_non_ascii_scalar_cannot_prove_a_mention (source : List Char) (ch : Char)
    (known : List (List Char)) (nonAscii : 128 ≤ ch.toNat) :
    sourceNameOffset source [ch] known = none := by
  simp [sourceNameOffset, allAscii, Nat.not_lt_of_ge nonAscii]

def firstAppearance (canonical : Option Int) (aliases : List (Nat × Option Int)) : Option Int :=
  match canonical with
  | some chapter => some chapter
  | none => (aliases.filterMap fun (length, found) => if 2 ≤ length then found else none).min?

theorem canonical_mention_has_priority (chapter : Int) (aliases : List (Nat × Option Int)) :
    firstAppearance (some chapter) aliases = some chapter := rfl

def readerNameVisible (validRecord ready summary canonicalEvidence : Bool)
    (current total : Nat) (first : Option Nat) : Bool :=
  validRecord && first.any (fun chapter => decide (1 ≤ chapter ∧ chapter ≤ current)) &&
    if ready && decide (0 < total ∧ current = total) then summary else canonicalEvidence

theorem partial_view_needs_canonical_evidence (valid ready summary canonicalEvidence : Bool)
    (current total : Nat) (first : Option Nat) (notFull : current < total)
    (visible : readerNameVisible valid ready summary canonicalEvidence current total first = true) :
    canonicalEvidence = true := by
  have different : current ≠ total := by omega
  simp [readerNameVisible, different] at visible
  exact visible.2

-- The selected source is absent when the shared map is empty.
def chapterSourceMatch (source : Option (List Char)) (name : List Char)
    (known : List (List Char)) : Option Nat :=
  source.bind fun text => sourceNameOffset text name known

def namesForChapters (mapEmpty : Bool) (known : List (List Char)) : List (List Char) :=
  if mapEmpty then [] else known

theorem shared_chapter_map_preserves_match (source : Option (List Char)) (name : List Char)
    (known : List (List Char)) (mapEmpty : Bool) (shared : mapEmpty = true → source = none) :
    chapterSourceMatch source name (namesForChapters mapEmpty known) =
      chapterSourceMatch source name known := by
  by_cases h : mapEmpty = true
  · simp [namesForChapters, chapterSourceMatch, shared h]
  · have nonempty : mapEmpty = false := by cases mapEmpty <;> simp_all
    simp [namesForChapters, nonempty]

theorem shared_chapter_map_preserves_visibility (source : Option (List Char))
    (name : List Char) (known : List (List Char)) (mapEmpty : Bool)
    (shared : mapEmpty = true → source = none) (valid ready summary : Bool)
    (current total : Nat) (first : Option Nat) :
    readerNameVisible valid ready summary
        (chapterSourceMatch source name (namesForChapters mapEmpty known)).isSome
        current total first =
      readerNameVisible valid ready summary (chapterSourceMatch source name known).isSome
        current total first := by
  rw [shared_chapter_map_preserves_match source name known mapEmpty shared]

example : sourceNameOffset "Lady Alice. Alice arrived.".toList "Alice".toList
    ["Lady Alice".toList] = some 12 := by decide
example : sourceNameOffset "Lady Alice. Alice arrived.".toList "Alice".toList [] =
    some 5 := by decide

-- The first 张张 is inside 甲张张. Its overlap at the second 张 is independent.
theorem repeated_scalar_overlap_is_visible : sourceNameOffset "甲张张张。张张".toList "张张".toList ["甲张张".toList] =
    some 6 := by decide

example : sourceNameOffset "Malice Alice_ éaLICeé".toList "Alice".toList [] = some 16 ∧
    sourceNameOffset "平安".toList "安".toList [] = none := by decide

example : firstAppearance (some 6) [(2, some 1)] = some 6 ∧
    firstAppearance none [(1, some 1), (2, some 4), (3, some 3)] = some 3 ∧
    readerNameVisible true true true false 3 4 (some 1) = false ∧
    readerNameVisible true true true false 4 4 (some 1) = true := by decide

end CanonMentions
