"""Host side of a no-dispatch handoff trial over inherited local connections."""

from dataclasses import dataclass
from enum import Enum
import json
from pathlib import Path
import subprocess


WORK = "delegist-live-handoff"
MAX_REQUEST = 64 * 1024


class Role(Enum):
    A = "trial-a"
    B = "trial-b"


def failure(code):
    return {"ok": False, "error": {"code": code}}


@dataclass(frozen=True)
class Broker:
    contextist: Path
    state: Path

    @property
    def reservation(self):
        return self.state / "dispatch-reserved"

    def prepare(self):
        self.state.mkdir(mode=0o700)
        for role in Role:
            capabilities = ["read", "update"]
            if role is Role.A:
                capabilities += ["initialize", "plan"]
            with (self.state / f"{role.value}.json").open("x", encoding="utf-8") as policy:
                json.dump({"principal": role.value, "work": {WORK: capabilities}}, policy)
        # Initialize the schema without creating a work.
        result = self.route(Role.A, {
            "tool": "contextist", "request": {"protocol": 1, "operation": {"op": "list_work"}},
        })
        if result != {"protocol": 1, "ok": True, "result": {"works": []}}:
            raise RuntimeError("expected an empty Contextist database")

    def route(self, role, message):
        if not isinstance(message, dict):
            return failure("invalid_request")
        tool = message.get("tool")
        if tool == "contextist":
            if message.keys() != {"tool", "request"} or not isinstance(message["request"], dict):
                return failure("invalid_request")
            result = subprocess.run(
                [self.contextist, "agent", self.state / "context.db", self.state / f"{role.value}.json"],
                input=json.dumps(message["request"]), capture_output=True, text=True,
                timeout=10, umask=0o077,
            )
            return json.loads(result.stdout)
        if message.keys() != {"tool"}:
            return failure("invalid_request")
        if tool == "list_tools":
            tools = ["contextist", "list_tools"]
            if role is Role.A:
                tools.append("reserve_delegation")
            return {"ok": True, "tools": tools}
        if tool != "reserve_delegation" or role is not Role.A:
            return failure("forbidden")
        try:
            self.reservation.mkdir(mode=0o700)
        except FileExistsError:
            return failure("already_reserved")
        return {"ok": True, "result": {"status": "reserved_no_dispatch"}}

    def serve(self, role, channel):
        """The host selects role before handing the other end of the channel to the runner."""
        with channel, channel.makefile("rb") as requests:
            channel.settimeout(20)
            while line := requests.readline(MAX_REQUEST + 1):
                if len(line) > MAX_REQUEST:
                    channel.sendall(b'{"ok":false,"error":{"code":"invalid_request"}}\n')
                    return
                try:
                    message = json.loads(line)
                except (ValueError, RecursionError):
                    reply = failure("invalid_request")
                else:
                    reply = self.route(role, message)
                channel.sendall(json.dumps(reply, separators=(",", ":")).encode() + b"\n")
