namespace Contextist

structure Snapshot where
  revision : Nat

/-- One atomic transaction on a single work. Absence of a result leaves the head unchanged. -/
def commit (head : Snapshot) (expected : Nat) : Option Snapshot :=
  if expected = head.revision then some ⟨head.revision + 1⟩ else none

namespace Invariant

def StaleCommitRejected : Prop :=
  ∀ (head : Snapshot) (expected : Nat), expected ≠ head.revision → commit head expected = none

theorem no_lost_update : StaleCommitRejected := by
  intro head expected stale
  unfold commit
  exact ite_eq_right stale

end Invariant

example (revision : Nat) :
    commit ⟨revision⟩ revision = some ⟨revision + 1⟩ := by
  simp [commit]

example (revision : Nat) : commit ⟨revision + 1⟩ revision = none :=
  Invariant.no_lost_update _ _ (Nat.ne_of_lt (Nat.lt_succ_self revision))

end Contextist
