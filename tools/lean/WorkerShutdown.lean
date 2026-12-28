import Init

namespace WorkerShutdown

inductive Action (Worker : Type) where
  | abort (worker : Worker)
  | reap (worker : Worker)
  deriving DecidableEq

def cancelThenReap (remaining : List Worker) : List (Action Worker) :=
  remaining.map Action.abort ++ remaining.map Action.reap

theorem abort_phase_complete (remaining : List Worker) (worker : Worker) :
    Action.abort worker ∈ (cancelThenReap remaining).take remaining.length ↔
      worker ∈ remaining := by
  simp [cancelThenReap]

theorem abort_phase_never_waits (remaining : List Worker) (worker : Worker) :
    Action.reap worker ∉ (cancelThenReap remaining).take remaining.length := by
  simp [cancelThenReap]

def cancelOneThenWait (remaining : List Worker) : List (Action Worker) :=
  remaining.flatMap fun worker => [Action.abort worker, Action.reap worker]

theorem sequential_wait_precedes_second_abort :
    (cancelOneThenWait ([0, 1] : List Nat)).take 2 = [.abort 0, .reap 0] ∧
      Action.abort 1 ∉ (cancelOneThenWait ([0, 1] : List Nat)).take 2 := by
  decide

end WorkerShutdown
