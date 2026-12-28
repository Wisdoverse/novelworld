import Init

namespace NovelWorld.SourceSpan

structure Literal where
  bytes : Nat
  starts : List Nat

def firstAtLeast (bound : Nat) : List Nat → Option Nat
  | [] => none
  | start :: rest => if bound ≤ start then some start else firstAtLeast bound rest

def Hit (bound : Nat) (starts : List Nat) : Option Nat → Prop
  | none => ∀ start ∈ starts, start < bound
  | some start => start ∈ starts ∧ bound ≤ start ∧
      ∀ other ∈ starts, bound ≤ other → start ≤ other

theorem first_at_least_exact (bound : Nat) (starts : List Nat)
    (sorted : starts.Pairwise (· ≤ ·)) : Hit bound starts (firstAtLeast bound starts) := by
  induction starts with
  | nil => simp [firstAtLeast, Hit]
  | cons start rest ih =>
    obtain ⟨least, sortedRest⟩ := List.pairwise_cons.mp sorted
    by_cases legal : bound ≤ start
    · simp [firstAtLeast, legal, Hit]
      exact fun _ member _ => least _ member
    · have tail := ih sortedRest
      simp only [firstAtLeast, ite_eq_right legal]
      cases found : firstAtLeast bound rest with
      | none =>
        rw [found] at tail
        intro other member
        rcases List.mem_cons.mp member with same | member
        · subst other
          omega
        · exact tail other member
      | some first =>
        rw [found] at tail
        refine ⟨List.mem_cons_of_mem _ tail.1, tail.2.1, ?_⟩
        intro other member lower
        rcases List.mem_cons.mp member with same | member
        · subst other
          omega
        · exact tail.2.2 other member lower

theorem next_match_preserves_overlap (current step : Nat) (starts : List Nat)
    (positive : 0 < step)
    (boundaries : ∀ start ∈ starts, current < start → current + step ≤ start) :
    firstAtLeast (current + step) starts = firstAtLeast (current + 1) starts := by
  induction starts with
  | nil => rfl
  | cons start rest ih =>
    have gap : current + step ≤ start ↔ current + 1 ≤ start := by
      constructor
      · omega
      · intro later
        exact boundaries start List.mem_cons_self (by omega)
    simp only [firstAtLeast, gap]
    rw [ih (fun other member => boundaries other (List.mem_cons_of_mem _ member))]

theorem next_utf8_match_preserves_overlap (before : String) (first : Char)
    (between : List String) :
    let current := before.utf8ByteSize
    let later := between.map (fun gap => (before ++ String.singleton first ++ gap).utf8ByteSize)
    firstAtLeast (current + first.utf8Size) (current :: later) =
      firstAtLeast (current + 1) (current :: later) := by
  dsimp
  apply next_match_preserves_overlap _ _ _ (Char.utf8Size_pos first)
  intro start member greater
  rcases List.mem_cons.mp member with same | member
  · omega
  · obtain ⟨gap, _, rfl⟩ := List.mem_map.mp member
    simp [String.utf8ByteSize_append]

-- In 界界界終 the failed first candidate for 界界終 must skip only one scalar.
theorem full_fragment_skip_misses_utf8_hit :
    firstAtLeast ('界'.utf8Size) ["界".utf8ByteSize] = some "界".utf8ByteSize ∧
      firstAtLeast ("界界終".utf8ByteSize) ["界".utf8ByteSize] = none := by
  decide

def cachedHit (bound : Nat) (old : Option Nat) (starts : List Nat) : Option Nat :=
  match old with
  | some start => if bound ≤ start then old else firstAtLeast bound starts
  | none => firstAtLeast bound starts

theorem cache_exact (previous bound : Nat) (raised : previous ≤ bound) (starts : List Nat)
    (sorted : starts.Pairwise (· ≤ ·)) :
    cachedHit bound (firstAtLeast previous starts) starts = firstAtLeast bound starts := by
  have old := first_at_least_exact previous starts sorted
  have new := first_at_least_exact bound starts sorted
  cases prev : firstAtLeast previous starts with
  | none => rfl
  | some cached =>
    rw [prev] at old
    by_cases eligible : bound ≤ cached
    · simp only [cachedHit, ite_eq_left eligible]
      cases next : firstAtLeast bound starts with
      | none =>
        rw [next] at new
        exact False.elim (Nat.not_lt_of_ge eligible (new cached old.1))
      | some fresh =>
        rw [next] at new
        have left := old.2.2 fresh new.1 (Nat.le_trans raised new.2.1)
        have right := new.2.2 cached old.1 eligible
        exact congrArg some (Nat.le_antisymm left right)
    · simp [cachedHit, eligible]

inductive Chain : Nat → List Literal → Nat → Prop where
  | done : Chain bound [] bound
  | step {word : Literal} {rest : List Literal} {bound start finish : Nat} :
      start ∈ word.starts → bound ≤ start → Chain (start + word.bytes) rest finish →
      Chain bound (word :: rest) finish

theorem lower_bound (order : first ≤ second) (path : Chain second (word :: rest) finish) :
    Chain first (word :: rest) finish := by
  cases path with
  | step member earliest tail => exact .step member (Nat.le_trans order earliest) tail

def greedy (bound : Nat) : List Literal → Option Nat
  | [] => some bound
  | word :: rest =>
    match firstAtLeast bound word.starts with
    | none => none
    | some start => greedy (start + word.bytes) rest

def GreedySpec (bound : Nat) (words : List Literal) : Option Nat → Prop
  | none => ∀ finish, ¬Chain bound words finish
  | some finish => Chain bound words finish ∧
      ∀ other, Chain bound words other → finish ≤ other

theorem greedy_exact (bound : Nat) (words : List Literal)
    (sorted : ∀ word ∈ words, word.starts.Pairwise (· ≤ ·)) :
    GreedySpec bound words (greedy bound words) := by
  induction words generalizing bound with
  | nil =>
    refine ⟨.done, ?_⟩
    intro other path
    cases path
    exact Nat.le_refl _
  | cons word rest ih =>
    have hit := first_at_least_exact bound word.starts (sorted word List.mem_cons_self)
    have sortedRest := fun w h => sorted w (List.mem_cons_of_mem _ h)
    cases first : firstAtLeast bound word.starts with
    | none =>
      rw [first] at hit
      simp only [greedy, first, GreedySpec]
      intro finish path
      cases path with
      | step member eligible _ => exact Nat.not_lt_of_ge eligible (hit _ member)
    | some start =>
      rw [first] at hit
      have suffix := ih (start + word.bytes) sortedRest
      simp only [greedy, first]
      cases last : greedy (start + word.bytes) rest with
      | none =>
        rw [last] at suffix
        intro finish path
        cases path with
        | @step _ _ _ other _ member eligible tail =>
          have move := Nat.add_le_add_right (hit.2.2 other member eligible) word.bytes
          cases rest with
          | nil => simp [greedy] at last
          | cons next more => exact suffix finish (lower_bound move tail)
      | some finish =>
        rw [last] at suffix
        refine ⟨.step hit.1 hit.2.1 suffix.1, ?_⟩
        intro other path
        cases path with
        | @step _ _ _ candidate _ member eligible tail =>
          have move := Nat.add_le_add_right (hit.2.2 candidate member eligible) word.bytes
          cases rest with
          | nil =>
            simp [greedy] at last
            cases tail
            omega
          | cons next more => exact suffix.2 other (lower_bound move tail)

theorem greedy_end_monotone (lower upper first last : Nat) (words : List Literal)
    (ordered : lower ≤ upper) (sorted : ∀ word ∈ words, word.starts.Pairwise (· ≤ ·))
    (old : greedy lower words = some first) (new : greedy upper words = some last) :
    first ≤ last := by
  have previous := greedy_exact lower words sorted
  have current := greedy_exact upper words sorted
  rw [old] at previous
  rw [new] at current
  cases words with
  | nil =>
    simp [greedy] at old new
    omega
  | cons word rest => exact previous.2 _ (lower_bound ordered current.1)

structure Span where
  start : Nat
  finish : Nat
  deriving DecidableEq, Repr

def Span.width (span : Span) : Nat := span.finish - span.start

def candidates (firstBytes : Nat) (rest : List Literal) : List Nat → List Span
  | [] => []
  | start :: later =>
    match greedy (start + firstBytes) rest with
    | none => []
    | some finish => ⟨start, finish⟩ :: candidates firstBytes rest later

def Legal (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat) (span : Span) : Prop :=
  span.start ∈ firstStarts ∧ Chain (span.start + firstBytes) rest span.finish

theorem candidates_sound (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat)
    (sorted : ∀ word ∈ rest, word.starts.Pairwise (· ≤ ·)) :
    ∀ span ∈ candidates firstBytes rest firstStarts, Legal firstBytes rest firstStarts span := by
  induction firstStarts with
  | nil => simp [candidates]
  | cons start later ih =>
    have spec := greedy_exact (start + firstBytes) rest sorted
    cases selected : greedy (start + firstBytes) rest with
    | none => simp [candidates, selected]
    | some finish =>
      rw [selected] at spec
      simp only [candidates, selected, List.mem_cons]
      intro span found
      rcases found with same | member
      · subst span
        exact ⟨List.mem_cons_self, spec.1⟩
      · have legal := ih span member
        exact ⟨List.mem_cons_of_mem _ legal.1, legal.2⟩

theorem missing_rules_out_later (first second : Nat) (rest : List Literal)
    (ordered : first ≤ second)
    (sorted : ∀ word ∈ rest, word.starts.Pairwise (· ≤ ·))
    (missing : greedy first rest = none) : ∀ finish, ¬Chain second rest finish := by
  have spec := greedy_exact first rest sorted
  rw [missing] at spec
  intro finish path
  cases rest with
  | nil => simp [greedy] at missing
  | cons head more => exact spec finish (lower_bound ordered path)

theorem candidates_complete (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat)
    (sorted : ∀ word ∈ rest, word.starts.Pairwise (· ≤ ·))
    (startsOrdered : firstStarts.Pairwise (· ≤ ·)) :
    ∀ span, Legal firstBytes rest firstStarts span →
      ∃ choice ∈ candidates firstBytes rest firstStarts,
        choice.start = span.start ∧ choice.finish ≤ span.finish := by
  induction firstStarts with
  | nil => simp [Legal]
  | cons start later ih =>
    obtain ⟨ordered, sortedLater⟩ := List.pairwise_cons.mp startsOrdered
    intro span legal
    have starts := List.mem_cons.mp legal.1
    have spec := greedy_exact (start + firstBytes) rest sorted
    cases selected : greedy (start + firstBytes) rest with
    | none =>
      have before : start ≤ span.start := starts.elim (fun h => by omega) (ordered _)
      exact False.elim (missing_rules_out_later _ _ rest (Nat.add_le_add_right before _)
        sorted selected span.finish legal.2)
    | some finish =>
      rw [selected] at spec
      simp only [candidates, selected, List.mem_cons]
      rcases starts with here | after
      · refine ⟨⟨start, finish⟩, Or.inl rfl, here.symm, ?_⟩
        exact spec.2 _ (here ▸ legal.2)
      · obtain ⟨choice, member, same, endBound⟩ := ih sortedLater span ⟨after, legal.2⟩
        exact ⟨choice, Or.inr member, same, endBound⟩

theorem candidate_order (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat)
    (sorted : ∀ word ∈ rest, word.starts.Pairwise (· ≤ ·))
    (startsOrdered : firstStarts.Pairwise (· ≤ ·)) :
    (candidates firstBytes rest firstStarts).Pairwise (fun a b => a.start ≤ b.start) := by
  induction firstStarts with
  | nil => simp [candidates]
  | cons start later ih =>
    obtain ⟨before, sortedLater⟩ := List.pairwise_cons.mp startsOrdered
    cases selected : greedy (start + firstBytes) rest with
    | none => simp [candidates, selected]
    | some finish =>
      simp only [candidates, selected, List.pairwise_cons]
      exact ⟨fun span member => before _ (candidates_sound _ _ _ sorted _ member).1,
        ih sortedLater⟩

def literalBytes (words : List Literal) : Nat := (words.map Literal.bytes).sum

theorem chain_lower_bound (path : Chain bound words finish) :
    bound + literalBytes words ≤ finish := by
  induction path with
  | done => simp [literalBytes]
  | step _ eligible _ ih =>
    simp [literalBytes] at ih ⊢
    omega

theorem legal_width_floor (legal : Legal firstBytes rest firstStarts span) :
    firstBytes + literalBytes rest ≤ span.width := by
  have lower := chain_lower_bound legal.2
  simp only [Span.width]
  omega

def scanMinimum (floor : Nat) (best : Span) : List Span → Span
  | [] => best
  | next :: later =>
    if best.width = floor then best
    else if next.width < best.width then scanMinimum floor next later
    else scanMinimum floor best later

def firstMinimum (floor : Nat) : List Span → Option Span
  | [] => none
  | first :: later => some (scanMinimum floor first later)

def NoWorse (a b : Span) : Prop := a.width ≤ b.width ∧ (a.width = b.width → a.start ≤ b.start)

def MinimumSpec (choices : List Span) : Option Span → Prop
  | none => choices = []
  | some chosen => chosen ∈ choices ∧ ∀ other ∈ choices, NoWorse chosen other

theorem scan_minimum_exact (floor : Nat) (best : Span) (later : List Span)
    (minimum : ∀ a ∈ best :: later, floor ≤ a.width)
    (ordered : (best :: later).Pairwise (fun a b => a.start ≤ b.start)) :
    MinimumSpec (best :: later) (some (scanMinimum floor best later)) := by
  induction later generalizing best with
  | nil => simp [scanMinimum, MinimumSpec, NoWorse]
  | cons next rest ih =>
    obtain ⟨bestBefore, nextOrdered⟩ := List.pairwise_cons.mp ordered
    obtain ⟨_, restOrdered⟩ := List.pairwise_cons.mp nextOrdered
    by_cases optimal : best.width = floor
    · simp only [scanMinimum, ite_eq_left optimal, MinimumSpec]
      refine ⟨List.mem_cons_self, ?_⟩
      intro other member
      exact ⟨optimal.symm ▸ minimum other member, fun _ =>
        (List.mem_cons.mp member).elim (fun h => h ▸ Nat.le_refl _) (bestBefore other)⟩
    · simp only [scanMinimum, ite_eq_right optimal, MinimumSpec]
      by_cases strictlyShorter : next.width < best.width
      · simp only [ite_eq_left strictlyShorter]
        have result := ih next (fun a member => minimum a (List.mem_cons_of_mem _ member))
          nextOrdered
        refine ⟨List.mem_cons_of_mem _ result.1, ?_⟩
        intro other member
        rcases List.mem_cons.mp member with here | later
        · subst other
          have selected := (result.2 next List.mem_cons_self).1
          exact ⟨by omega, fun _ => by omega⟩
        · exact result.2 other later
      · simp only [ite_eq_right strictlyShorter]
        have keep : ∀ a ∈ best :: rest, a ∈ best :: next :: rest := by
          intro a member
          rcases List.mem_cons.mp member with here | later
          · subst a
            exact List.mem_cons_self
          · exact List.mem_cons_of_mem _ (List.mem_cons_of_mem _ later)
        have result := ih best (fun a member => minimum a (keep a member))
          (List.pairwise_cons.mpr ⟨fun a member => bestBefore a (List.mem_cons_of_mem _ member),
            restOrdered⟩)
        refine ⟨keep _ result.1, ?_⟩
        intro other member
        rcases List.mem_cons.mp member with here | later
        · subst other
          exact result.2 best List.mem_cons_self
        · rcases List.mem_cons.mp later with here | tail
          · subst other
            have noWorse := result.2 best List.mem_cons_self
            exact ⟨by have := noWorse.1; omega, fun tie =>
              Nat.le_trans (noWorse.2 (by have := noWorse.1; omega))
                (bestBefore next List.mem_cons_self)⟩
          · exact result.2 other (List.mem_cons_of_mem _ tail)

theorem first_minimum_exact (floor : Nat) (choices : List Span)
    (minimum : ∀ a ∈ choices, floor ≤ a.width)
    (ordered : choices.Pairwise (fun a b => a.start ≤ b.start)) :
    MinimumSpec choices (firstMinimum floor choices) := by
  cases choices with
  | nil => rfl
  | cons first later => exact scan_minimum_exact floor first later minimum ordered

def orderedSpan (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat) : Option Span :=
  firstMinimum (firstBytes + literalBytes rest) (candidates firstBytes rest firstStarts)

def SpanSpec (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat) : Option Span → Prop
  | none => ∀ span, ¬Legal firstBytes rest firstStarts span
  | some selected => Legal firstBytes rest firstStarts selected ∧
      ∀ span, Legal firstBytes rest firstStarts span → NoWorse selected span

theorem ordered_span_exact (firstBytes : Nat) (rest : List Literal) (firstStarts : List Nat)
    (sorted : ∀ word ∈ rest, word.starts.Pairwise (· ≤ ·))
    (startsOrdered : firstStarts.Pairwise (· ≤ ·)) :
    SpanSpec firstBytes rest firstStarts (orderedSpan firstBytes rest firstStarts) := by
  have sound := candidates_sound firstBytes rest firstStarts sorted
  have complete := candidates_complete firstBytes rest firstStarts sorted startsOrdered
  have exact := first_minimum_exact (firstBytes + literalBytes rest) _
    (fun a h => legal_width_floor (sound a h))
    (candidate_order _ _ _ sorted startsOrdered)
  cases selected : orderedSpan firstBytes rest firstStarts with
  | none =>
    change firstMinimum _ _ = none at selected
    rw [selected] at exact
    intro span legal
    obtain ⟨choice, member, _, _⟩ := complete span legal
    rw [exact] at member
    cases member
  | some best =>
    change firstMinimum _ _ = some best at selected
    rw [selected] at exact
    refine ⟨sound best exact.1, ?_⟩
    intro span legal
    obtain ⟨choice, member, same, earlier⟩ := complete span legal
    have chosen := exact.2 choice member
    have width : choice.width ≤ span.width := by
      simp only [Span.width]
      omega
    refine ⟨Nat.le_trans chosen.1 width, ?_⟩
    intro tie
    rw [← same]
    have chooseLe := chosen.1
    exact chosen.2 (by omega)

def applyScalarLimit (scalarCount : Span → Nat) (limit : Nat) (selected : Option Span) :
    Option Span :=
  selected.filter fun span => decide (scalarCount span ≤ limit)

theorem scalar_limit_only_filters_selected (scalarCount : Span → Nat) (limit : Nat)
    (selected : Option Span) (span : Span) :
    applyScalarLimit scalarCount limit selected = some span ↔
      selected = some span ∧ scalarCount span ≤ limit := by
  cases selected <;> simp [applyScalarLimit]

-- In "aaaX", "aa" starts at both 0 and 1 and "X" starts at 3.
example : orderedSpan 2 [⟨1, [3]⟩] [0, 1] = some ⟨1, 4⟩ := by decide
example : (orderedSpan 2 [⟨1, [3]⟩] [0]).map Span.width = some 4 := by decide
example : orderedSpan 2 [⟨2, [0, 1]⟩] [0, 1] = none := by decide
example : orderedSpan 2 [⟨1, [3]⟩, ⟨2, [0, 1, 5]⟩] [0, 1, 5] = some ⟨1, 7⟩ := by decide
example : orderedSpan 1 [⟨1, [4, 10]⟩] [0, 7] = some ⟨7, 11⟩ := by decide
example : orderedSpan 1 [⟨1, [2, 6]⟩] [0, 4] = some ⟨0, 3⟩ := by decide
-- The byte minimum for AaaaB|A界界B is the first span, even though it has five scalars.
example : orderedSpan 1 [⟨1, [4, 13]⟩] [0, 6] = some ⟨0, 5⟩ := by decide
example : applyScalarLimit (fun span => if span.start = 0 then 2002 else 1002) 2000
    (orderedSpan 1 [⟨1, [2001, 5004]⟩] [0, 2003]) = none := by decide
example : firstAtLeast (0 + 1) [0, 1] = some 1 := by decide
example : firstAtLeast (0 + 2) [0, 1] = none := by decide
example : cachedHit 2 (some 3) [1, 3, 5] = some 3 := by decide
example : cachedHit 4 (some 3) [1, 3, 5] = some 5 := by decide

end NovelWorld.SourceSpan
