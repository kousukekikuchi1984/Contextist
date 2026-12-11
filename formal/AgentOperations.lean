namespace Contextist.AgentOperations

structure Work where
  head : Nat
  generation : Nat
  mandatory : List Nat
  checkpoint : Option Nat

/-- A fresh initialization. Exact receipt replay is a separate, state-preserving operation. -/
def initializeWork (allowed : Bool) (saved : Option Work) : Option Work :=
  match allowed, saved with
  | true, none => some ⟨1, 1, [], none⟩
  | _, _ => none

theorem initialize_existing (allowed : Bool) (work : Work) :
    initializeWork allowed (some work) = none := by
  cases allowed <;> rfl

theorem initialize_denied (saved : Option Work) : initializeWork false saved = none := by
  cases saved <;> rfl

/-- An authorized checkpoint may advance one revision while preserving mandatory facts. -/
def saveCheckpoint (allowed : Bool) (current : Work)
    (expected generation nextStep : Nat) : Option Work :=
  if allowed = true ∧ expected = current.head ∧ generation = current.generation then
    some { current with head := current.head + 1, checkpoint := some nextStep }
  else
    none

theorem checkpoint_denied (current : Work) (expected generation nextStep : Nat) :
    saveCheckpoint false current expected generation nextStep = none := by
  simp [saveCheckpoint]

theorem checkpoint_stale (current : Work) (expected generation nextStep : Nat)
    (stale : expected ≠ current.head ∨ generation ≠ current.generation) :
    saveCheckpoint true current expected generation nextStep = none := by
  cases stale with
  | inl revision => simp [saveCheckpoint, revision]
  | inr generation => simp [saveCheckpoint, generation]

theorem checkpoint_preserves_mandatory (allowed : Bool) (current next : Work)
    (expected generation nextStep : Nat)
    (saved : saveCheckpoint allowed current expected generation nextStep = some next) :
    next.mandatory = current.mandatory ∧ next.generation = current.generation := by
  unfold saveCheckpoint at saved
  split at saved
  · injection saved with equal
    subst next
    exact ⟨rfl, rfl⟩
  · contradiction

end Contextist.AgentOperations
