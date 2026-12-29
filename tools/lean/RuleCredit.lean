import Init

namespace RuleCredit

variable {Token Quote : Type}

def Accepted (aligned : Token → Prop) (literal : Token → Quote → Prop)
    (needsSupport : Bool) (pairs : List (Token × Quote)) : Prop :=
  (pairs ≠ [] ↔ needsSupport = true) ∧ pairs.Nodup ∧
    ∀ pair ∈ pairs, aligned pair.1 ∧ literal pair.1 pair.2

theorem accepted_owner
    {aligned : Token → Prop} {literal : Token → Quote → Prop}
    {needsSupport : Bool} {pairs : List (Token × Quote)}
    (accepted : Accepted aligned literal needsSupport pairs)
    (member : (token, quote) ∈ pairs) :
    aligned token ∧ literal token quote :=
  accepted.2.2 _ member

theorem alignment_agreement_on_support
    (left right : Token → Prop) (literal : Token → Quote → Prop)
    (needsSupport : Bool) (pairs : List (Token × Quote))
    (same : ∀ pair ∈ pairs, left pair.1 ↔ right pair.1) :
    Accepted left literal needsSupport pairs ↔ Accepted right literal needsSupport pairs := by
  constructor
  · intro accepted
    refine ⟨accepted.1, accepted.2.1, fun pair member => ?_⟩
    obtain ⟨aligned, verbatim⟩ := accepted.2.2 pair member
    exact ⟨(same pair member).mp aligned, verbatim⟩
  · intro accepted
    refine ⟨accepted.1, accepted.2.1, fun pair member => ?_⟩
    obtain ⟨aligned, verbatim⟩ := accepted.2.2 pair member
    exact ⟨(same pair member).mpr aligned, verbatim⟩

theorem distinct_quotes_share_owner
    {aligned : Token → Prop} {literal : Token → Quote → Prop}
    (owner : aligned token) (first : literal token q₁) (second : literal token q₂)
    (distinct : q₁ ≠ q₂) :
    Accepted aligned literal true [(token, q₁), (token, q₂)] := by
  simp [Accepted, distinct, owner, first, second]

theorem irrelevant_quote_can_bind :
    ∃ (aligned : Nat → Prop) (literal relevant : Nat → Nat → Prop),
      Accepted aligned literal true [(0, 0)] ∧ ¬ relevant 0 0 := by
  refine ⟨(· = 0), fun owner quote => owner = 0 ∧ quote = 0, fun _ _ => False, ?_⟩
  simp [Accepted]

def credit (canonValid : Bool) (canonFacts independentlyProven : Nat) : Nat :=
  (if canonValid then canonFacts else 0) + independentlyProven

theorem invalid_canon_keeps_independent_credit (canonFacts independentlyProven : Nat) :
    credit false canonFacts independentlyProven = independentlyProven := by
  simp [credit]

end RuleCredit
