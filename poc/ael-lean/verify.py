#!/usr/bin/env python3
"""Run the AEL, Lean and Rust checks in an isolated checkout."""
import argparse
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
INVARIANT = "invariant.no_lost_update"
LEAN_COMMIT = "eb6cafb7290e8bd5f2937522d8d804f58f02bafc"


def run(*command, cwd=REPO, env=None):
    return subprocess.run(command, cwd=cwd, env=env, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def accepted(result):
    if result.returncode:
        raise RuntimeError(result.stdout)
    return result.stdout


def rejected(result, diagnostic):
    if not result.returncode or diagnostic not in result.stdout:
        raise RuntimeError(f"Expected a failure containing {diagnostic!r}\n{result.stdout}")


@contextmanager
def altered(path, old, new):
    original = path.read_text()
    if original.count(old) != 1:
        raise RuntimeError(f"Mutation target changed in {path.name}: {old}")
    path.write_text(original.replace(old, new))
    try:
        yield
    finally:
        path.write_text(original)


def stage_checkout(root):
    revision = accepted(run("git", "rev-parse", "HEAD")).strip()
    accepted(run("git", "clone", "--quiet", "--no-checkout", "--no-hardlinks",
                 str(REPO), str(root)))
    accepted(run("git", "-c", "core.hooksPath=/dev/null", "switch", "--quiet",
                 "--detach", revision, cwd=root))
    # Verify the working slice, including changes that have not been committed.
    for path in ("src", "tests", "Cargo.toml", "Cargo.lock",
                 "poc/open-ontology/fixtures"):
        source = REPO / path
        if source.is_dir():
            shutil.rmtree(root / path, ignore_errors=True)
            shutil.copytree(source, root / path)
        else:
            shutil.copy2(source, root / path)
    shutil.copytree(HERE / ".ael", root / ".ael", ignore=shutil.ignore_patterns(".gen", "ael.lock"))
    proof_dir = root / "poc/ael-lean"
    proof_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(HERE / "NoLostUpdate.lean", proof_dir)
    return revision


def ael_report(ael, root):
    report = json.loads(accepted(run(ael, "check", "--no-daemon", "--json", cwd=root)))
    unexpected = [d for d in report["diagnostics"]
                  if (d["rule"], d["severity"]) != ("drift/needs-lock", "warning")]
    if report["status"] != "evaluated" or unexpected:
        raise RuntimeError(json.dumps(report, indent=2))
    return report


def bindings(ael, root):
    graph = json.loads(accepted(run(ael, "inspect", "--no-daemon", "--json", INVARIANT, cwd=root)))
    invariant, = graph["roots"]
    operations = [e["key"]["id"] for e in graph["entities"]
                  if invariant in e["body"].get("Operation", {}).get("preserves", [])]
    operation, = operations
    implementation, = graph["impl_bindings"]["operation." + operation]["code"]
    verifiers = graph["impl_bindings"][INVARIANT]["verified_by"]
    proof, = [v["path"] for v in verifiers if v["kind"] == "file"]
    test, = [v for v in verifiers if v["kind"] == "symbol"]
    resolved = {a["anchor"] for a in graph["resolved_anchors"]}
    if (f'{implementation["file"]}#{implementation["name"]}' not in resolved
            or f'{test["file"]}#{test["name"]}' not in resolved):
        raise RuntimeError("The Rust implementation or test symbol did not resolve")
    return invariant["id"], proof, implementation, test, graph["estimated_tokens"]


def proof_result(lean, root, relative, invariant_id):
    proof = (root / relative).resolve()
    if (not proof.is_relative_to(root) or proof.suffix != ".lean"
            or not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*", proof.stem)
            or not re.fullmatch(r"[a-z][a-z0-9_]*", invariant_id)):
        raise RuntimeError("Invalid Lean file or AEL invariant identifier")
    with TemporaryDirectory(prefix="contextist-proof-") as temp:
        build = Path(temp)
        compiled = run(lean, "-DwarningAsError=true", "-o", str(build / (proof.stem + ".olean")),
                       proof.name, cwd=proof.parent)
        if compiled.returncode:
            return compiled
        theorem = "Contextist.Invariant." + invariant_id
        (build / "Audit.lean").write_text(
            f"import {proof.stem}\n"
            f"#check ({theorem} : Contextist.Invariant.StaleCommitRejected)\n"
            f"#print axioms {theorem}\n"
        )
        env = os.environ.copy()
        env["LEAN_PATH"] = os.pathsep.join(p for p in (temp, env.get("LEAN_PATH")) if p)
        return run(lean, "-DwarningAsError=true", "Audit.lean", cwd=build, env=env)


def rust_test(root, test):
    path = Path(test["file"])
    if len(path.parts) != 2 or path.parent != Path("tests") or path.suffix != ".rs":
        raise RuntimeError("Expected a Cargo integration test binding")
    # The tests embed CARGO_MANIFEST_DIR. Cached binaries from another checkout
    # can point to fixtures in a directory that has already been removed.
    return run("cargo", "test", "--locked", "--target-dir", str(root / "target"),
               "--test", path.stem, test["name"], "--", "--exact", cwd=root)


def input_digests(root, proof, test):
    paths = [".ael/kcl.mod", ".ael/system.k", proof, test["file"], "Cargo.toml", "Cargo.lock"]
    for folder in ("src", "poc/open-ontology/fixtures"):
        paths.extend(str(p.relative_to(root)) for p in (root / folder).rglob("*") if p.is_file())
    return {name: sha256((root / name).read_bytes()).hexdigest() for name in sorted(set(paths))}


def negative_cases(ael, lean, root, proof, invariant_id, implementation, test):
    def check():
        return run(ael, "check", "--no-daemon", "--root", str(root), cwd=root)

    source = root / implementation["file"]
    proof_file = root / proof
    header = "use std::{path::Path, time::Duration};"
    with altered(source, header, header + "\nuse crate::query::handoff;"):
        rejected(check(), "arch/forbidden-dep")

    moved = proof_file.with_suffix(".missing")
    proof_file.rename(moved)
    try:
        rejected(check(), "bind/missing-verifier")
    finally:
        moved.rename(proof_file)

    theorem = "Contextist.Invariant." + invariant_id
    with (
        altered(proof_file, f"theorem {invariant_id}", "theorem renamed_no_lost_update"),
        altered(proof_file, f"Invariant.{invariant_id}", "Invariant.renamed_no_lost_update"),
    ):
        ael_report(ael, root)
        rejected(proof_result(lean, root, proof, invariant_id), theorem)

    with altered(proof_file, "  exact ite_eq_right stale", "  rfl"):
        rejected(proof_result(lean, root, proof, invariant_id), "rfl")

    with altered(proof_file, "  exact ite_eq_right stale", "  sorry"):
        rejected(proof_result(lean, root, proof, invariant_id), "sorry")

    with altered(source, "if current != request.expected {",
                 "if current.generation != request.expected.generation {"):
        ael_report(ael, root)
        accepted(proof_result(lean, root, proof, invariant_id))
        rejected(rust_test(root, test), "if *current == winner")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ael", default="ael", help="AEL 0.1.0 executable")
    parser.add_argument("--lean", default="lean", help="Lean 4.35.0 executable")
    parser.add_argument("--evidence", type=Path, help="Write new JSON evidence to this path")
    args = parser.parse_args()
    ael = shutil.which(args.ael)
    lean = shutil.which(args.lean)
    if not ael or not lean:
        raise RuntimeError("AEL and Lean are required. See the experiment README.")
    ael, lean = os.path.abspath(ael), os.path.abspath(lean)
    versions = {
        "ael": accepted(run(ael, "--version")).strip(),
        "lean": accepted(run(lean, "--version")).strip(),
        "rustc": accepted(run("rustc", "--version")).strip(),
        "cargo": accepted(run("cargo", "--version")).strip(),
        "git": accepted(run("git", "--version")).strip(),
        "python": sys.version.split()[0],
    }
    if versions["ael"] != "ael 0.1.0" or LEAN_COMMIT not in versions["lean"]:
        raise RuntimeError(f"Expected the pinned AEL and Lean versions, got {versions}")

    start = perf_counter()
    with TemporaryDirectory(prefix="contextist-ael-") as scratch:
        root = Path(scratch).resolve()
        revision = stage_checkout(root)
        ael_start = perf_counter()
        report = ael_report(ael, root)
        invariant_id, proof, implementation, test, estimated_tokens = bindings(ael, root)
        lean_start = perf_counter()
        proof_log = accepted(proof_result(lean, root, proof, invariant_id))
        if "does not depend on any axioms" not in proof_log:
            raise RuntimeError(f"Expected an axiom-free theorem\n{proof_log}")
        rust_start = perf_counter()
        rust_log = accepted(rust_test(root, test))
        if f'test {test["name"]} ... ok' not in rust_log:
            raise RuntimeError(f"Cargo did not execute the bound test\n{rust_log}")
        positive_end = perf_counter()
        clean_seconds = round(positive_end - start, 3)

        negative_cases(ael, lean, root, proof, invariant_id, implementation, test)
        evidence = {
            "versions": versions,
            "base_commit": revision,
            "invariant": INVARIANT,
            "theorem": "Contextist.Invariant." + invariant_id,
            "proof_module": proof,
            "implementation": implementation,
            "test": test,
            "resolved_verifiers": report["resolved_verifiers"],
            "inspect_estimated_tokens": estimated_tokens,
            "input_sha256": input_digests(root, proof, test),
            "runner_sha256": sha256(Path(__file__).read_bytes()).hexdigest(),
            "positive_seconds": clean_seconds,
            "positive_phase_seconds": {
                "checkout": round(ael_start - start, 3),
                "ael": round(lean_start - ael_start, 3),
                "lean": round(rust_start - lean_start, 3),
                "rust": round(positive_end - rust_start, 3),
            },
            "total_seconds": round(perf_counter() - start, 3),
            "expected_failures": {
                "forbidden_import": "AEL arch/forbidden-dep",
                "missing_proof_file": "AEL bind/missing-verifier",
                "renamed_theorem": "Lean audit import",
                "broken_proof": "Lean kernel check",
                "sorry": "Lean warnings as errors",
                "stale_rust_write": "Cargo integration test",
            },
        }
    if args.evidence:
        with args.evidence.open("x") as target:
            json.dump(evidence, target, indent=2)
            target.write("\n")
    print(proof_log.strip())
    print(f'{INVARIANT}: AEL resolved {evidence["resolved_verifiers"]} verifiers; '
          f'Rust test {test["name"]} passed.')
    print(f'All {len(evidence["expected_failures"])} negative cases detected. '
          f'Positive checks {clean_seconds}s, total {evidence["total_seconds"]}s.')


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, ValueError) as error:
        sys.exit(str(error))
