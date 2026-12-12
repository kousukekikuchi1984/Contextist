module

public import Veil

set_option veil.violationIsError true

veil module ContextistReadProtocol

type work

-- Revision 0 is the imported anchor, and 1 abstracts a later saved revision.
function head : work → Fin 2
relation saved : work → Fin 2 → Bool
relation permitted : work → Bool

relation answered : work → Bool
relation usedCredential : work → Bool
relation hadPermission : work → Bool
relation usedExplicitRevision : work → Bool
function requestedRevision : work → Fin 2
function returnedRevision : work → Fin 2
relation usedRdfBackend : work → Bool

#gen_state

after_init {
  head WORKIDX := 0
  saved WORKIDX REVIDX := decide (REVIDX = 0)
  permitted WORKIDX := false
  answered WORKIDX := false
  usedCredential WORKIDX := false
  hadPermission WORKIDX := false
  usedExplicitRevision WORKIDX := false
  requestedRevision WORKIDX := 0
  returnedRevision WORKIDX := 0
  usedRdfBackend WORKIDX := false
}

-- These environment transitions represent the trusted operator and writer.
action grant (w : work) {
  permitted w := true
}

action revoke (w : work) {
  permitted w := false
}

action save_new_head (w : work) {
  require head w = 0
  saved w 1 := true
  head w := 1
}

-- Both backends answer the same query. A rejection has no successful read transition.
action read_saved (w : work) (credential explicit useRdf : Bool) (requested : Fin 2) {
  require credential
  require permitted w
  let selected := if explicit then requested else head w
  require saved w selected
  answered w := true
  usedCredential w := credential
  hadPermission w := permitted w
  usedExplicitRevision w := explicit
  requestedRevision w := requested
  returnedRevision w := selected
  usedRdfBackend w := useRdf
}

safety [read_required_credential] ∀ (w : work), answered w → usedCredential w
safety [read_required_current_permission] ∀ (w : work), answered w → hadPermission w
safety [read_selected_saved_revision] ∀ (w : work), answered w → saved w (returnedRevision w)
safety [explicit_revision_is_exact] ∀ (w : work),
  answered w ∧ usedExplicitRevision w → returnedRevision w = requestedRevision w
safety [original_revision_remains_readable] ∀ (w : work), saved w 0

#gen_spec

#model_check interpreted { work := Fin 2 } {} (maxDepth := 4) (sequential := true)

end ContextistReadProtocol
