#!/usr/bin/env python3
"""Offline-only WB-134 runner proposal. No real transport or package backend."""
from __future__ import annotations

import argparse
from dataclasses import dataclass, replace
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

CONTROL = "44f6a6f5269e87c1449d9a148e50c4f3c2d088e70337acb782027ba24fbadb60"
WHEEL_HASH = "4a08e548e22b1e28c316df4d2d24c333bb1d8eeb047fc54141dab8c5dc78c9b7"
BRIDGE_HASH = "5f39702e818f346e2aa1cab5ca1ee7a5709d74fc07302b350dccc988481406e8"
SEED_HASH = "e23cce356c99d5a4ec8d6acb00d407b762e050c9a7f8d8747ca9b49220d7bebc"
SEED_TREE_HASH = "bd5c5f6453a0ebcf13623070991e3779fa320e655207632845bcc65e7af4f7dd"
RPM = "f5-appsvcs-3.56.0-10.noarch.rpm"
RPM_HASH = "69a9779a724edb9705ec22eb466f39a34d8facbc2f92336ce4ec088296d3530d"
PACKAGE = "f5-appsvcs-3.56.0-10"
TASK_PATH = "/mgmt/shared/appsvcs/task"


def require(ok: bool, why: str) -> None:
    if not ok:
        raise ValueError(why)


def sha(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def tree_sha(root: Path) -> str:
    digest = hashlib.sha256()
    for path in sorted(p for p in root.rglob("*") if p.is_file()):
        digest.update(path.relative_to(root).as_posix().encode() + b"\0")
        digest.update(bytes.fromhex(sha(path)))
    return digest.hexdigest()


def load_exact_fixture(root: Path, work: Path):
    # Use the exact retained synthetic artifacts, never a globally installed SDK.
    wheels = list((root / "wheels").glob("*.whl"))
    require(len(wheels) == 1 and sha(wheels[0]) == WHEEL_HASH, "wheel digest")
    bridge = root / "fixture-bridge.py"
    require(sha(bridge) == BRIDGE_HASH, "synthetic bridge digest")
    require(sha(root / "seed-native-fixture") == SEED_HASH, "seed executable digest")
    historical = root / "synthetic-journals-initial"
    require(tree_sha(historical) == SEED_TREE_HASH, "retained historical synthetic journal tree digest")
    # The retained initial tree includes an earlier in-doubt attempt. Keep it
    # intact. Generate fresh synthetic forward receipts using the exact seed
    # executable; do not remove or rewrite a held receipt to manufacture proof.
    seeds = work / "fresh-seeds"
    seeds.mkdir()
    subprocess.run([str(root / "seed-native-fixture"), "--exact", "seed_installed_inverse_fixture"],
                   cwd=work, env={"WB134_SYNTHETIC_JOURNALS": str(seeds),
                                  "HOME": str(work)}, check=True, timeout=30)
    for case in ("versioned-envelope", "legacy-unchanged", "legacy-envelope", "versioned-target"):
        runs = list((seeds / case).glob("run-*.json"))
        require(len(runs) == 1, "fresh synthetic seed has a prior inverse")
        require(json.loads(runs[0].read_text())["state"] == "committed", "fresh seed not committed")
    site = work / "site"
    with zipfile.ZipFile(wheels[0]) as wheel:
        wheel.extractall(site)
    sys.path.insert(0, str(site))
    spec = importlib.util.spec_from_file_location("wb134_exact_bridge", bridge)
    require(spec is not None and spec.loader is not None, "bridge loader")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    import bigip_control
    require(Path(bigip_control.__file__).is_relative_to(site), "wheel import origin")
    print(f"PROVENANCE: exact fixture wheel, native seed, bridge and initial journals verified; control {CONTROL}")
    return module, seeds, historical


@dataclass(frozen=True)
class CaseEvidence:
    name: str
    state: str
    sends: int
    neighbor_equal: bool
    code: str | None = None
    run: str | None = None


def run_inverse(bridge, seeds: Path, work: Path, case: str, mode: str) -> CaseEvidence:
    from bigip_control import Adaptor, Connection, Providers, RestDriver
    from bigip_control.errors import BigipError, InDoubtError

    class Canned(bridge.Appliance):
        # The only backend is the retained in-memory bridge. There is no host,
        # socket, package operation, real credential or fallback transport.
        def __init__(self, state):
            super().__init__(state)
            self.hide_task = False
            self.dropped = False
            self.requests = []

        def send(self, request):
            self.requests.append((request.method, request.target))
            if self.hide_task and request.method == "GET" and request.target.startswith(TASK_PATH):
                raise ConnectionResetError("synthetic task read unavailable")
            reply = super().send(request)
            if mode == "lose" and request.method == "POST" and request.target.endswith("?async=true"):
                require(not self.dropped, "inverse resent after lost reply")
                self.dropped = True
                self.hide_task = True
                raise ConnectionResetError("synthetic accepted inverse reply lost")
            return reply

    initial = json.loads((seeds / f"{case}.json").read_text())
    exchange = Canned(initial)
    journal = work / f"{case}-{mode}"
    shutil.copytree(seeds / case, journal)

    def open_journal():
        return Adaptor.open({"edge": RestDriver(Connection.exchange(exchange))},
                            providers=Providers.journal(journal))

    adaptor = open_journal()
    outcome = adaptor.run(initial["run"]).outcome(timeout=3)
    require(outcome.committed, "forward receipt not attributable")
    code = None
    run_id = None
    try:
        inverse = outcome.revert(timeout=0.5 if mode == "lose" else 3)
        require(mode == "success" and inverse.committed, "unexpected inverse commit")
        state = "committed"
    except InDoubtError as error:
        require(mode == "lose" and exchange.dropped, "unexpected in-doubt result")
        run_id = error.run.id
        code = error.code
        state = "held"
        # Reopen the original journal; status only. Do not retry revert,
        # submit a new request or drive a different run to hide uncertainty.
        reopened = open_journal().run(run_id).status()
        require(reopened.state == "in-doubt" and reopened.attempts == 1,
                "uncertain attempt not preserved by durable reopen")
    except BigipError as error:
        require(mode == "refuse" and error.code == "bigip.preview.changed", "unexpected refusal")
        state, code = "refused", error.code

    require(exchange.state["other"] == initial["other"], "neighbor changed")
    sends = len(exchange.writes)
    require(sends == (0 if mode == "refuse" else 1), "wrong effectful submission count")
    # The retained bridge asserts the sole tenant Shop, selective deploy,
    # persist=false, exact optimistic lock and an empty application set.
    if state == "committed" or state == "held":
        require(exchange.state["tenant"] is None, "named tenant did not go")
        require(exchange.writes[0]["declaration"]["Shop"]["class"] == "Tenant", "wrong target")
    else:
        require(exchange.state["tenant"] == initial["tenant"], "refusal changed target")
    evidence = CaseEvidence(f"{case}/{mode}", state, sends, True, code, run_id)
    print(f"INVERSE {evidence.name}: {state}; sends={sends}; neighbor=equal; code={code or '-'}")
    return evidence


@dataclass(frozen=True)
class Baseline:
    vm: int
    build: str
    role: str
    running: str
    saved: str
    packages: tuple[str, ...]
    services: str
    provisioning: str
    isolation: str
    identity: str
    pending: tuple[str, ...] = ()


# Invented, labelled evidence. These strings are NOT lab fingerprints.
BASE = Baseline(213, "21.1.0.4/0.0.3", "Active/Standalone", "mock-running",
                "mock-saved", (), "mock-services", "mock-provisioning",
                "mock-isolated-phone-home-off", "mock-vm213")


class PackageGate:
    """Consume canned observations only; never perform a package operation.

    All steps must be attributable to the reserved VM and durable operation.
    An unknown outcome freezes the sequence rather than repeating an operation.
    The journal/receipt owner, not a new process or a snapshot, resolves a hold.
    """
    def __init__(self):
        self.phase = "new"
        self.trace = []
        self.baseline = None
        self.task = None

    def step(self, expected: str, next_: str, predicate: bool, action: str) -> None:
        require(self.phase == expected, f"{action}: prerequisite phase {expected}, was {self.phase}")
        require(predicate, f"{action}: evidence mismatch")
        self.phase = next_
        self.trace.append(action)

    def preflight(self, fresh: Baseline, rollback: Baseline, point: str, rpm_sha: str):
        self.step("new", "preflight", fresh == rollback == BASE and bool(point)
                  and rpm_sha == RPM_HASH, "match-rollback-baseline-and-rpm")
        self.baseline = fresh

    def upload(self, verified_name: str, verified_sha: str):
        self.step("preflight", "staged", verified_name == RPM and verified_sha == RPM_HASH,
                  "observe-one-staged-offline-rpm")

    def submit(self, op: str, task: str):
        expected = "staged" if op == "install" else "clean"
        require(op in ("install", "uninstall"), "unknown package operation")
        self.step(expected, op + "-pending", bool(task), f"observe-one-{op}-submission")
        self.task = task

    def settle(self, op: str, task: str, terminal: str):
        require(self.phase == op + "-pending", "no matching pending package task")
        if terminal != "success" or task != self.task:
            self.hold(f"{op}-unattributed-or-not-successful")
            return
        self.step(op + "-pending", op + "-settled", True, f"observe-same-{op}-task-success")

    def installed(self, package: str, version: str, release: str, non_as3_equal: bool):
        self.step("install-settled", "installed", package == PACKAGE and version == "3.56.0"
                  and release == "10" and non_as3_equal, "verify-exact-installed-package-and-baseline")

    def inverse(self, evidence: CaseEvidence):
        require(self.phase == "installed", "inverse before install verification")
        if evidence.state == "held":
            self.hold("inverse-held-original-run")
        else:
            self.step("installed", "inverse-settled", evidence.neighbor_equal
                      and ((evidence.state == "committed" and evidence.sends == 1)
                           or (evidence.state == "refused" and evidence.sends == 0)),
                      "verify-named-inverse-or-refusal")

    def clean(self, a_absent: bool, b_absent: bool, unrelated_equal: bool, pending: tuple[str, ...]):
        self.step("inverse-settled", "clean", a_absent and b_absent and unrelated_equal and not pending,
                  "verify-both-scratch-footprints-and-terminal-journals")

    def restore(self, observed: Baseline):
        self.step("uninstall-settled", "restored", observed == self.baseline,
                  "verify-original-running-saved-package-service-role-isolation-baseline")

    def release(self):
        self.step("restored", "released", True, "ready-for-steward-restoration-review")

    def hold(self, reason: str):
        self.phase = "held"
        self.trace.append("hold:" + reason)


def reject(action, label: str):
    try:
        action()
    except ValueError:
        print(f"GATE {label}: refused")
    else:
        raise ValueError(f"unsafe transition accepted: {label}")


def setup() -> PackageGate:
    gate = PackageGate()
    gate.preflight(BASE, BASE, "mock-VM213-checkpoint", RPM_HASH)
    gate.upload(RPM, RPM_HASH)
    gate.submit("install", "mock-install-task")
    gate.settle("install", "mock-install-task", "success")
    gate.installed(PACKAGE, "3.56.0", "10", True)
    return gate


def lifecycle(success: CaseEvidence, refused: CaseEvidence, held: CaseEvidence):
    for evidence in (success, refused):
        gate = setup()
        gate.inverse(evidence)
        reject(lambda: gate.clean(True, False, True, ()), "remaining neighbor prevents package removal")
        # Canned fresh reviewed cleanup evidence, NOT an additional SDK call.
        gate.clean(True, True, True, ())
        gate.submit("uninstall", "mock-uninstall-task")
        gate.settle("uninstall", "mock-uninstall-task", "success")
        reject(lambda: gate.restore(replace(BASE, saved="different")), "saved baseline mismatch")
        gate.restore(BASE)
        gate.release()
        print(f"RESTORE {evidence.state}: " + " -> ".join(gate.trace))
    gate = setup()
    gate.inverse(held)
    for action, label in ((lambda: gate.submit("uninstall", "new"), "uninstall while inverse held"),
                          (lambda: gate.submit("install", "new"), "retry install while held"),
                          (gate.release, "release or pair rebuild while held")):
        reject(action, label)
    gate = PackageGate()
    reject(lambda: gate.preflight(BASE, replace(BASE, vm=214), "mock-wrong-VM", RPM_HASH), "wrong VM rollback")
    reject(lambda: gate.preflight(BASE, BASE, "mock-VM213", "wrong"), "wrong RPM digest")
    gate.preflight(BASE, BASE, "mock-VM213", RPM_HASH)
    gate.upload(RPM, RPM_HASH)
    gate.submit("install", "mock-install-task")
    gate.settle("install", "different-task", "unknown")
    reject(lambda: gate.submit("install", "new"), "unattributed package task no retry")
    require(gate.phase == "held", "package uncertainty lost")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-evidence", required=True, type=Path,
                        help="retained local synthetic WB-134 installed artifact directory")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="wb134-canned-") as temporary:
        work = Path(temporary)
        bridge, seeds, historical = load_exact_fixture(args.fixture_evidence, work)
        seed_digest = tree_sha(seeds)
        good = run_inverse(bridge, seeds, work, "versioned-envelope", "success")
        run_inverse(bridge, seeds, work, "legacy-unchanged", "success")
        run_inverse(bridge, seeds, work, "legacy-envelope", "refuse")
        refused = run_inverse(bridge, seeds, work, "versioned-target", "refuse")
        held = run_inverse(bridge, seeds, work, "versioned-envelope", "lose")
        lifecycle(good, refused, held)
        require(tree_sha(seeds) == seed_digest, "fresh synthetic seed evidence changed")
        require(tree_sha(historical) == SEED_TREE_HASH, "retained historical evidence changed")
    print("PASS: offline candidate inverse and package/restore policy; no live qualification")


if __name__ == "__main__":
    main()
