#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
  echo "Usage: sh formal/verify-read-protocol.sh <built Veil checkout>" >&2
  exit 2
fi

model_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd -- "$1"
if [ "$(git rev-parse HEAD)" != b1128cc5e0df337443b268e3c78dd2aaabf2706e ]; then
  echo "Expected the pinned Veil checkout" >&2
  exit 1
fi
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

lake env lean --root="$model_dir" -DwarningAsError=true "$model_dir/ReadProtocol.lean"
if ! lake env lean --root="$model_dir" "$model_dir/ReadProtocolVeil.lean" > "$scratch/model.log" 2>&1; then
  cat "$scratch/model.log" >&2
  exit 1
fi
grep -F 'No violation (explored ' "$scratch/model.log"

check_mutation() {
  original="$1"
  replacement="$2"
  invariant="$3"
  [ "$(grep -Fxc "$original" "$model_dir/ReadProtocolVeil.lean")" = 1 ]
  awk -v original="$original" -v replacement="$replacement" '
    $0 == original { if (replacement != "") print replacement; next }
    { print }
  ' "$model_dir/ReadProtocolVeil.lean" > "$scratch/ReadProtocolVeil.lean"
  if lake env lean --root="$scratch" "$scratch/ReadProtocolVeil.lean" > "$scratch/mutant.log" 2>&1; then
    cat "$scratch/mutant.log" >&2
    echo "Expected the mutation to violate $invariant" >&2
    exit 1
  fi
  if ! grep -F 'Violation: safety_failure' "$scratch/mutant.log" | grep -F "$invariant"; then
    cat "$scratch/mutant.log" >&2
    exit 1
  fi
}

check_mutation '  require credential' '' read_required_credential
check_mutation '  require permitted w' '' read_required_current_permission
check_mutation '  let selected := if explicit then requested else head w' '  let selected := head w' explicit_revision_is_exact
