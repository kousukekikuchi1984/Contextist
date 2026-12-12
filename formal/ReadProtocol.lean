namespace Contextist.ReadProtocol

abbrev Work := Nat
abbrev Revision := Nat
abbrev EvidenceId := Nat

structure Saved where
  generation : Nat
  checkpoint : Option Nat
  evidence : EvidenceId → Option Nat

structure Store where
  works : List Work
  head : Work → Option Revision
  saved : Work → Revision → Option Saved

structure Access where
  authenticated : Bool
  mayRead : Work → Bool

inductive Query where
  | list
  | context (work : Work) (revision : Option Revision)
  | evidence (work : Work) (revision : Option Revision) (id : EvidenceId)

inductive Reply where
  | unauthorized
  | forbidden
  | notFound
  | listed (works : List Work)
  | context (work : Work) (revision : Revision) (snapshot : Saved)
  | evidence (work : Work) (revision : Revision) (id : EvidenceId) (payload : Nat)

def select (store : Store) (work : Work) : Option Revision → Option Revision
  | some revision => some revision
  | none => store.head work

def lookup (store : Store) (work : Work) (revision : Option Revision) :
    Option (Revision × Saved) := do
  let selected ← select store work revision
  let saved ← store.saved work selected
  pure (selected, saved)

def read (access : Access) (store : Store) (query : Query) : Reply :=
  if !access.authenticated then .unauthorized
  else match query with
  | .list => .listed (store.works.filter access.mayRead)
  | .context work revision =>
    if !access.mayRead work then .forbidden
    else match lookup store work revision with
    | none => .notFound
    | some (selected, saved) => .context work selected saved
  | .evidence work revision id =>
    if !access.mayRead work then .forbidden
    else match lookup store work revision with
    | none => .notFound
    | some (selected, saved) =>
      match saved.evidence id with
      | none => .notFound
      | some payload => .evidence work selected id payload

theorem rejects_unauthenticated (access : Access) (store : Store) (query : Query)
    (denied : access.authenticated = false) :
    read access store query = .unauthorized := by
  simp [read, denied]

theorem list_is_scoped (access : Access) (store : Store) (works : List Work)
    (reply : read access store .list = .listed works) (work : Work)
    (listed : work ∈ works) : access.mayRead work = true := by
  unfold read at reply
  split at reply
  · contradiction
  · cases reply
    exact (List.mem_filter.mp listed).2

theorem denies_outside_scope (access : Access) (store : Store) (work : Work)
    (revision : Option Revision) (id : EvidenceId)
    (authenticated : access.authenticated = true) (denied : access.mayRead work = false) :
    read access store (.context work revision) = .forbidden ∧
    read access store (.evidence work revision id) = .forbidden := by
  simp [read, authenticated, denied]

theorem explicit_revision_is_exact (access : Access) (store : Store) (work : Work)
    (revision : Revision) (saved : Saved)
    (authenticated : access.authenticated = true) (allowed : access.mayRead work = true)
    (exists_at_revision : store.saved work revision = some saved) :
    read access store (.context work (some revision)) = .context work revision saved := by
  simp [read, authenticated, allowed, lookup, select, exists_at_revision]

theorem missing_explicit_revision_never_falls_back (access : Access) (store : Store) (work : Work)
    (revision : Revision) (id : EvidenceId)
    (authenticated : access.authenticated = true) (allowed : access.mayRead work = true)
    (missing : store.saved work revision = none) :
    read access store (.context work (some revision)) = .notFound ∧
    read access store (.evidence work (some revision) id) = .notFound := by
  simp [read, authenticated, allowed, lookup, select, missing]

theorem evidence_is_revision_scoped (access : Access) (store : Store) (work : Work)
    (revision : Revision) (id : EvidenceId) (saved : Saved)
    (authenticated : access.authenticated = true) (allowed : access.mayRead work = true)
    (exists_at_revision : store.saved work revision = some saved) (missing : saved.evidence id = none) :
    read access store (.evidence work (some revision) id) = .notFound := by
  simp [read, authenticated, allowed, lookup, select, exists_at_revision, missing]

end Contextist.ReadProtocol
