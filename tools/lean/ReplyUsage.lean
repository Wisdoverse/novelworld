import Init

namespace ReplyUsage

structure Tokens where
  input : Nat
  output : Nat
  deriving DecidableEq

structure Reply where
  model : String
  usage : Option Tokens

def known (usage : Option Tokens) : Tokens :=
  usage.getD ⟨0, 0⟩

def add (a b : Tokens) : Tokens :=
  ⟨a.input + b.input, a.output + b.output⟩

-- A decoded empty JSON reply adds known counts but no logical report.
-- The successful plain reply emits exactly one logical report.
def observe (first last : Reply) : Reply × List String × Tokens × List Bool :=
  let firstMissing := first.usage.isNone
  let totals := add (known first.usage) (known last.usage)
  (last, [first.model, last.model], totals, [!firstMissing && last.usage.isSome])

theorem absence_on_either_attempt_is_incomplete (first last : Reply) :
    (observe first last).2.2.2 = [false] ↔ first.usage = none ∨ last.usage = none := by
  cases h₁ : first.usage <;> cases h₂ : last.usage <;> simp [observe, h₁, h₂]

theorem retains_both_known_counts (first last : Reply) (a b : Tokens)
    (firstUsage : first.usage = some a) (lastUsage : last.usage = some b) :
    (observe first last).2.2 = (add a b, [true]) := by
  simp [observe, firstUsage, lastUsage, known]

theorem one_known_attempt_is_counted (first last : Reply) (tokens : Tokens)
    (present : first.usage = some tokens) (missing : last.usage = none) :
    (observe first last).2.2 = (tokens, [false]) := by
  cases tokens
  simp [observe, present, missing, known, add]

theorem missing_first_retains_final_counts (first last : Reply) (tokens : Tokens)
    (missing : first.usage = none) (present : last.usage = some tokens) :
    (observe first last).2.2 = (tokens, [false]) := by
  cases tokens
  simp [observe, missing, present, known, add]

example : (observe ⟨"earlier", none⟩ ⟨"final", some ⟨3, 2⟩⟩).2 =
    (["earlier", "final"], ⟨3, 2⟩, [false]) := by decide

example : (observe ⟨"earlier", some ⟨7, 5⟩⟩ ⟨"final", some ⟨3, 2⟩⟩).2 =
    (["earlier", "final"], ⟨10, 7⟩, [true]) := by decide

end ReplyUsage
