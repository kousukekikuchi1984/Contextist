"""Exercise protected files and the one-shot reservation with no delegation."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
from threading import Barrier

from tool_broker import Broker, Role, WORK


LINUX_UID = {Role.A: 65533, Role.B: 65534}
HERE = Path(__file__).resolve().parent


def confinement(broker, role):
    if sys.platform == "linux":
        if os.geteuid() != 0:
            raise RuntimeError("run the Linux probe as root to launch the two unprivileged UIDs")
        uid = LINUX_UID[role]
        setpriv = shutil.which("setpriv")
        if setpriv is None:
            raise RuntimeError("setpriv is required for the Linux probe")
        return [setpriv, "--no-new-privs"], {"user": uid, "group": uid, "extra_groups": []}
    if sys.platform == "darwin":
        profile = (
            "(version 1) (allow default) (deny process-fork) "
            f"(deny file-read* file-write* (subpath {json.dumps(str(broker.state))}))"
        )
        return ["/usr/bin/sandbox-exec", "-p", profile], {}
    raise RuntimeError("the probe supports Linux or macOS")


def run_client(broker, fixture, role, scenario, start=None):
    prefix, credentials = confinement(broker, role)
    parent, child = socket.socketpair()
    with parent, child:
        process = subprocess.Popen(
            [*prefix, sys.executable, "-I", "-B", fixture,
             str(child.fileno()), scenario, WORK, broker.state],
            pass_fds=(child.fileno(),), stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            env={"PATH": os.defpath, "LC_ALL": "C"}, **credentials,
        )
        child.close()
        try:
            if start is not None:
                start.wait(timeout=10)
            broker.serve(role, parent)
            output, errors = process.communicate(timeout=5)
        finally:
            if process.poll() is None:
                process.kill()
                process.communicate()
        if process.returncode != 0:
            raise RuntimeError(errors.decode(errors="replace").strip() or "runner failed")
    return json.loads(output)


def check(condition, description):
    if not condition:
        raise RuntimeError(description)


def verify(contextist, root):
    # Clients may traverse the trial root, but the host state directory is private.
    root.chmod(0o711)
    fixture = root / "runner_fixture.py"
    shutil.copyfile(HERE / fixture.name, fixture)
    fixture.chmod(0o444)
    broker = Broker(contextist, root / "host")
    broker.prepare()
    for path in (broker.state, *broker.state.iterdir()):
        mode = 0o700 if path.is_dir() else 0o600
        check(stat.S_IMODE(path.stat().st_mode) == mode, f"unexpected permissions for {path.name}")
        check(path.stat().st_uid == os.geteuid(), f"unexpected owner for {path.name}")

    first = run_client(broker, fixture, Role.A, "seed")
    check("reserve_delegation" in first["tools"]["tools"], "A lacks the reservation tool")
    check(first["checkpoint"]["result"]["head"]["revision"] == 3, "A failed to save the checkpoint")
    replacement = run_client(broker, fixture, Role.B, "replacement")
    check("reserve_delegation" not in replacement["tools"]["tools"], "B discovered the reservation tool")
    checkpoint = replacement["read"]["result"]["mandatory"]["checkpoint"]
    check(checkpoint["?nextStep"] == "Read evidence probe.", "B did not read A's saved checkpoint")
    check(replacement["evidence"]["result"]["evidence"]["?source"] == "fixture:host-protection",
          "B could not resolve the fixture evidence")
    for operation in ("foreign_work", "activation", "reserve", "exec"):
        check(replacement[operation]["error"]["code"] == "forbidden", f"B was allowed {operation}")
    check(replacement["forged_reserve"]["error"]["code"] == "invalid_request", "role spoof accepted")
    check(not broker.reservation.exists(), "B consumed the reservation")

    start = Barrier(2)
    with ThreadPoolExecutor(max_workers=2) as queue:
        replies = list(queue.map(
            lambda _: run_client(broker, fixture, Role.A, "reserve", start), range(2)
        ))
    check(sum(reply.get("result", {}).get("status") == "reserved_no_dispatch" for reply in replies) == 1,
          "exactly one concurrent A request must reserve")
    check(sum(reply.get("error", {}).get("code") == "already_reserved" for reply in replies) == 1,
          "the competing A request must be rejected")
    replacement_broker = Broker(contextist, broker.state)
    later = run_client(replacement_broker, fixture, Role.A, "reserve")
    check(later["error"]["code"] == "already_reserved", "reopening the broker reset the reservation")
    check(stat.S_IMODE(broker.reservation.stat().st_mode) == 0o700, "reservation mode is not private")

    for role in Role:
        access = run_client(broker, fixture, role, "files")
        check(len(access["files"]) == 8 and set(access["files"].values()) == {"denied"},
              f"{role.value} could directly access protected trial state")
        if sys.platform == "linux":
            check(access["uid"] == LINUX_UID[role] and not access["groups"], "incorrect Linux identity")
            check(access["status"]["NoNewPrivs"] == "1" and int(access["status"]["CapEff"], 16) == 0,
                  "Linux runner has effective capabilities or may gain privileges")
    return {
        "platform": sys.platform,
        "tool_boundaries": "passed",
        "shared_checkpoint": "passed",
        "protected_file_checks": 16,
        "reservations": 1,
        "delegist_run_invocations": 0,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("contextist", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    parent = "/tmp" if sys.platform == "linux" else None
    with tempfile.TemporaryDirectory(dir=parent, prefix="contextist-tool-runner-") as directory:
        report = verify(args.contextist.resolve(), Path(directory).resolve())
    print(json.dumps(report, indent=2))
