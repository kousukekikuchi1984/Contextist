#!/bin/sh
set -eu

poc=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
revision=c8a95ffd4ba4e337d191396b53c2010a5a61c268
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "Usage: sh run.sh <Open Ontology checkout> [test|demo|releases|ir-v1|ir-v2|provenance]" >&2
  exit 2
fi
cd -- "$1"
if [ "$(git rev-parse HEAD)" != "$revision" ] || [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "Expected an unmodified Open Ontology checkout at $revision" >&2
  exit 1
fi

# Node resolves the lockfile-backed packages from the upstream checkout.
stage=$(mktemp -d .contextist-poc.XXXXXX)
trap 'rm -rf -- "$stage"' EXIT
cp -R "$poc"/ontology "$poc"/fixtures "$poc"/tests "$poc"/*.mjs "$stage"/
case "${2:-test}" in
  test) node --import tsx --test "$stage/tests/context.test.mjs" ;;
  demo) node --import tsx "$stage/demo.mjs" ;;
  releases) node --import tsx "$stage/demo.mjs" --releases ;;
  ir-v1|ir-v2) node --import tsx "$stage/demo.mjs" "--$2" ;;
  provenance)
    cp "$poc/../ontology-reuse/provenance.lisp" "$poc/../ontology-reuse/forma.mjs" "$stage"/
    node --import tsx "$stage/forma.mjs"
    ;;
  *) echo "Expected test, demo, releases, ir-v1, ir-v2, or provenance" >&2; exit 2 ;;
esac
