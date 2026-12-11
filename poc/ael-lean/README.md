# AEL and Lean verification experiment

Run this experiment from the repository root with Git, Python 3.10 or later, Rust 1.90 or later, AEL 0.1.0, and Lean 4.35.0. With npm and Elan available, the following installs the two experiment tools for local use and runs the checks.

```sh
tools_dir=$(mktemp -d)
npm install --prefix "$tools_dir" --ignore-scripts --no-audit --no-fund @0xff-ai/ael@0.1.0
elan toolchain install leanprover/lean4:v4.35.0
ELAN_TOOLCHAIN=leanprover/lean4:v4.35.0 python3 poc/ael-lean/verify.py \
  --ael "$tools_dir/node_modules/.bin/ael" \
  --evidence "$tools_dir/no-lost-update.json"
```

If Lean is installed separately, pass `--lean /path/to/lean`. The runner checks the AEL version and Lean build commit. It reads the current working files and makes all negative-case edits in a disposable Git checkout. It uses the existing Cargo lockfile and builds into that checkout so the test binaries resolve fixtures there. The evidence option writes a new JSON file with the tool versions, source digests, traceability bindings, mutation outcomes, and elapsed times.

The isolated AEL model has no lock. The runner accepts AEL's `drift/needs-lock` warning alone and fails on other diagnostics. The experiment operates without repository hooks or a root AEL model. See the [investigation and traceability report](../../docs/research/ael-lean.md) for the measured results and limits.
