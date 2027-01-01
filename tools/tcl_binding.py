# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Find the Tcl SDKs and build the native binding for each stub ABI."""

from pathlib import Path
import os
import platform
import re
import shlex
import shutil
import subprocess
import sys
import tempfile


def shells():
    override = os.environ.get("BIGIP_TCLSH")
    candidates = [override] if override else ["tclsh9.0", "tclsh9.1", "tclsh8.6", "tclsh"]
    seen = set()
    for candidate in candidates:
        shell = shutil.which(candidate)
        if not shell or shell in seen:
            continue
        seen.add(shell)
        result = subprocess.run(
            [shell], input="puts [info patchlevel]", capture_output=True, text=True, check=False,
        )
        version = result.stdout.strip()
        if result.returncode == 0 and re.fullmatch(r"(8\.6|9\.[01])\.\d+(?:(?:a|b)\d+)?", version):
            yield shell, "86" if version.startswith("8.") else "90"


def has_tcllib(shell):
    return subprocess.run(
        [shell], input="exit [catch {package require json; package require json::write; package require ip}]",
        text=True, check=False,
    ).returncode == 0


def test_shells(abi):
    """The interpreters that can run the tests, and the installed ones without Tcllib whose ABI no other can test."""
    found = [(shell, family) for shell, family in shells() if family in abi]
    ready = [(shell, family) for shell, family in found if has_tcllib(shell)]
    tested = {family for _, family in ready}
    return ready, [shell for shell, family in found if family not in tested]


def _config_file(path):
    if not path.is_file():
        return None
    script = '''
        . "$1" || exit
        printf '%s\\0' "$TCL_VERSION" "$TCL_INCLUDE_SPEC" "$TCL_SRC_DIR" \
            "$TCL_STUB_LIB_PATH" "$TCL_BUILD_STUB_LIB_PATH" "$TCL_SHLIB_SUFFIX"
    '''
    values = subprocess.run(
        ["bash", "-c", script, "tcl-config", str(path.resolve())],
        capture_output=True, text=True, check=True,
    ).stdout.split("\0")[:-1]
    version, include, src, installed_lib, build_lib, suffix = values
    candidates = (Path(installed_lib), Path(build_lib), path.parent / Path(build_lib).name)
    library = next((p for p in candidates if p.is_file()), None)
    if library is None or version not in ("8.6", "9.0"):
        return None
    # TCL_INCLUDE_SPEC names the install folder, which is wrong for a Tcl build that is not installed or was moved.
    headers = next((p for p in (Path(src) / "generic", path.parent.parent / "generic")
                    if (p / "tcl.h").is_file()), None)
    flags = [f"-I{headers}"] if headers else shlex.split(include)
    if not flags:
        return None
    return ("86" if version == "8.6" else "90", flags, library, suffix)



def sdks():
    paths = []
    configs = {}
    for family in ("90", "86"):
        if path := os.environ.get(f"BIGIP_TCL{family}_CONFIG"):
            config = _config_file(Path(path))
            if not config or config[0] != family:
                raise RuntimeError(f"Invalid Tcl {family[0]}.{family[1]} SDK: {path}")
            configs[family] = config[1:]
    prefixes = [Path("/usr"), Path("/usr/local"), Path("/opt/homebrew")]
    prefixes.extend(Path(shell).resolve().parent.parent for shell, _ in shells())
    for prefix in dict.fromkeys(prefixes):
        lib = prefix / "lib"
        paths.extend(lib.glob("tcl*/tclConfig.sh"))
        paths.extend(lib.glob("*/tclConfig.sh"))
        paths.append(lib / "tclConfig.sh")
    for path in dict.fromkeys(paths):
        if config := _config_file(path):
            abi, *args = config
            configs.setdefault(abi, args)
    return configs


def build(root, out, env, *, release=False, change=lambda library: library):
    """Build the package in OUT. CHANGE gives the native archive to link in place of the one that Rust made."""
    configs = sdks()
    if not configs:
        raise RuntimeError("No Tcl SDK found. Set BIGIP_TCL86_CONFIG or BIGIP_TCL90_CONFIG.")
    flags = ["--release"] if release else []
    # The interpreter loads the extension into its process. Thus the extension must use the
    # libc of the host, also if the bridge in the same bundle targets musl.
    native_env = dict(env)
    configured_target = native_env.pop("CARGO_BUILD_TARGET", None)
    host = re.search(
        r"^host: (\S+)$",
        subprocess.check_output(["rustc", "-vV"], text=True, cwd=root, env=native_env),
        re.MULTILINE,
    ).group(1)
    if configured_target and configured_target != host:
        flags.extend(("--target", host))
    target = Path(native_env["CARGO_TARGET_DIR"])
    command = ["cargo", "rustc", "--color", "never", "--locked", "-p", "bigip-control-tcl", *flags,
               "--", "--print=native-static-libs"]
    output = subprocess.run(command, cwd=root, env=native_env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if output.returncode:
        raise RuntimeError(output.stdout)
    native = re.search(r"native-static-libs:\s*([^\n]*)", output.stdout)
    if not native:
        raise RuntimeError(f"Rust did not report its native link flags\n{output.stdout}")
    profile = "release" if release else "debug"
    library = target / host / profile / "libbigip_control_tcl.a" if "--target" in flags else target / profile / "libbigip_control_tcl.a"
    if not library.is_file():
        raise RuntimeError(f"Native Rust archive missing: {library}")
    library = change(library)
    if platform.system() == "Darwin":
        shared = ["-dynamiclib", "-Wl,-dead_strip", "-Wl,-exported_symbol,_Bigipnative_Init"]
    else:
        shared = ["-shared", "-Wl,--gc-sections,--strip-all,--exclude-libs,ALL,-z,defs"]
    source = root / "bindings/tcl"
    out.mkdir(parents=True, exist_ok=True)
    for name in ("pkgIndex.tcl", "bigip.tcl", "bigip.man"):
        shutil.copy2(source / name, out)
    # bigip.tcl sources one folder for each layer.
    for layer in ("transport", "driver", "model", "adaptor", "document", "application", "estate", "secret", "profile"):
        (out / layer).mkdir(exist_ok=True)
        for path in sorted((source / layer).glob("*.tcl")):
            shutil.copy2(path, out / layer)
    for abi, (includes, stubs, suffix) in sorted(configs.items()):
        destination = out / f"libbigipnative{abi}{suffix}"
        subprocess.run(
            ["cc", "-std=c11", "-O2", "-fPIC", "-Wall", "-Wextra", "-Werror",
             *shared, *includes, *sorted(str(path) for path in (source / "native").glob("*.c")), str(library),
             str(stubs), *shlex.split(native.group(1)), "-o", str(destination)],
            cwd=root, env=native_env, check=True,
        )
    return configs.keys()


def test(root, package, env, abi):
    ready, lacking = test_shells(abi)
    if lacking:
        raise RuntimeError(f"Tcllib is missing for {', '.join(lacking)}")
    if not ready:
        raise RuntimeError("No Tcl interpreter available for an installed ABI")
    for shell, _ in ready:
        test_env = dict(env, BIGIP_TCL_PACKAGE_DIR=str(package))
        subprocess.run(
            [shell, root / "bindings/tcl/tests/test-tcl-binding.tcl"], cwd=root, env=test_env, check=True,
        )
        # The tests of the typed layer: lifecycle, secrets, cancellation, errors and durable outcomes.
        path = os.pathsep if os.name == "nt" else " "
        library = path.join(filter(None, (str(package), env.get("TCLLIBPATH"))))
        subprocess.run(
            [shell, root / "bindings/tcl/tests/adaptor/test-adaptor.tcl"], cwd=root,
            env=dict(test_env, TCLLIBPATH=library), check=True,
        )
        subprocess.run(
            [shell, root / "bindings/tcl/tests/adaptor/test-logs.tcl"], cwd=root,
            env=dict(test_env, TCLLIBPATH=library), check=True,
        )
        subprocess.run(
            [shell, root / "bindings/tcl/tests/document/test-documents.tcl"], cwd=root,
            env=dict(test_env, TCLLIBPATH=library), check=True,
        )
        shown = subprocess.run(
            [shell, root / "bindings/tcl/examples/document/as3_service.tcl", root / "fixtures/documents/as3.json"],
            cwd=root, env=dict(test_env, TCLLIBPATH=library), check=True, capture_output=True, text=True,
        ).stdout
        if "  certificate /shop/web/certificate, with its key" not in shown.splitlines():
            raise RuntimeError(f"the AS3 example gave other lines:\n{shown}")
        for test in ("test-rrd-archive.tcl", "test-workload-associations.tcl"):
            subprocess.run(
                [shell, root / "bindings/tcl/tests/adaptor" / test], cwd=root,
                env=dict(test_env, PATH=""), check=True,
            )
        subprocess.run(
            [shell, root / "bindings/tcl/tests/adaptor/test-encrypted-ucs.tcl"], cwd=root,
            env=dict(test_env, PATH=""), check=True,
        )
        folder = next(package.rglob("pkgIndex.tcl")).parent
        for check in (["test_abi_version.py", folder, "pkgIndex.tcl", "--", shell,
                       root / "bindings/tcl/tests/errors/load.tcl"],
                      ["test_errors.py", "tcl", "--", shell, root / "bindings/tcl/tests/errors/test-errors.tcl"],
                      ["test_error_matrix.py", "tcl", "--", shell,
                       root / "bindings/tcl/tests/driver/test-error-matrix.tcl"],
                      ["test_private_ca.py", "--", shell, root / "bindings/tcl/examples/driver/inspect_rest.tcl"],
                      ["test_tls_handshake.py", Path(shell).absolute(),
                       root / "bindings/tcl/tests/transport/test-tls-handshake.tcl"],
                      ["test_http_probe.py", Path(shell).absolute(),
                       root / "bindings/tcl/tests/transport/test-http-probe.tcl"],
                      ["test_tls_inspection.py", Path(shell).absolute(),
                       root / "bindings/tcl/tests/transport/test-tls-inspection.tcl"],
                      ["test_tls_handshake.py", "--serving", Path(shell).absolute(),
                       root / "bindings/tcl/tests/transport/test-tls-serving.tcl"],
                      ["test_tcp_sample.py", Path(shell).absolute(),
                       root / "bindings/tcl/tests/driver/test-tcp-evidence.tcl"],
                      ["test_tls_findings.py", Path(shell).absolute(),
                       root / "bindings/tcl/tests/adaptor/test-tls-findings.tcl"],
                      ["test_tls_listener_attribution.py", Path(shell).absolute(),
                       root / "bindings/tcl/tests/driver/test-tls-listener.tcl"]):
            subprocess.run([sys.executable, root / "bindings/tests" / check[0], *check[1:]], cwd=root, env=test_env,
                           check=True)


def test_refused_registration(root, env):
    """A refused callback stays with no holder. The library that refuses it needs GNU objcopy."""
    with tempfile.TemporaryDirectory() as scratch:
        def refusing(library):
            subprocess.run([sys.executable, root / "bindings/tests/refusing_library.py", library, scratch], check=True)
            return Path(scratch) / library.name

        package = Path(scratch) / "bigip-binding"
        ready, _ = test_shells(build(root, package, env, change=refusing))
        for shell, _ in ready:
            subprocess.run([sys.executable, root / "bindings/tests/test_refused_registration.py", "--", shell,
                            root / "bindings/tcl/tests/adaptor/refused.tcl"], cwd=root,
                           env=dict(env, BIGIP_TCL_PACKAGE_DIR=str(package)), check=True)
