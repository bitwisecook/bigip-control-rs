#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Build installable BIG-IP binding packages."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import traceback
import zipfile

import java_binding
import node_binding
import ruby_binding
import tcl_binding

ROOT = Path(__file__).resolve().parents[1]
BINDING = ROOT / "bindings"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
NAME = f"bigip-control-{VERSION}"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
C_LIBRARY = TARGET / "release/libbigip_control_c.a"
GO_MODULE = (BINDING / "go/go.mod").read_text().split()[1]

REQUIREMENTS = {
    "cargo": ("git", "cargo"),
    "c-cpp": ("cargo", "cc", "ar", "c++"),
    "go": ("cargo", "cc", "go"),
    "java": ("cargo", "cc", "javac", "jar", "java"),
    "javascript": ("cargo", "cc", "node", "npm"),
    "kotlin": ("cargo", "cc", "javac", "jar", "java", "kotlinc"),
    "python": ("cargo", "maturin"),
    "ruby": ("cargo", "cc", "make", "gem", *ruby_binding.rubies()),
    "swift": ("cargo", "cc", "swift"),
    "tcl": ("cargo", "cc"),
    "wasm": ("cargo", "rustup", "wasm-bindgen", "node", "npm"),
}

REQUEST = json.dumps({"version": 1, "operation": "monitor_policy", "input": "/Common/tcp"})


def run(*args, cwd=ROOT, env=None, capture=False, input=None):
    command = [str(arg) for arg in args]
    return subprocess.run(
        command, cwd=cwd, env=env, input=input, text=True, check=True,
        stdout=subprocess.PIPE if capture else None,
    ).stdout


def kotlinc(*args):
    """Run the Kotlin compiler. The generated model needs more than its 512 MB."""
    run("kotlinc", *args, env={"JAVA_OPTS": "-Xmx2g", **os.environ})


def tcl_shell():
    return next((shell for shell, _ in tcl_binding.shells()), None)


def requirements():
    result = {
        name: [tool for tool in tools if not shutil.which(tool)]
        for name, tools in REQUIREMENTS.items()
    }
    ready, lacking = tcl_binding.test_shells(tcl_binding.sdks())
    if lacking:
        result["tcl"].append(f"Tcllib for {', '.join(lacking)}")
    elif not ready:
        result["tcl"].append("a Tcl 8.6 or 9.0 SDK and runtime with Tcllib")
    if not result["go"]:
        version = subprocess.run(["go", "version"], capture_output=True, text=True, check=False)
        release = re.match(r"go version go(\d+)\.(\d+)", version.stdout)
        if not release or tuple(map(int, release.groups())) < (1, 22):
            result["go"].append("Go 1.26+ toolchain")
    if platform.system() not in ("Linux", "Darwin"):
        for name in result.keys() - {"cargo", "python", "wasm"}:
            result[name].append("Linux or macOS native SDK host")
    if not result["wasm"]:
        targets = run("rustup", "target", "list", "--installed", capture=True)
        if "wasm32-unknown-unknown" not in targets.splitlines():
            result["wasm"].append("wasm32-unknown-unknown Rust target")
        lock = tomllib.loads((BINDING / "wasm/Cargo.lock").read_text())
        version = next(p["version"] for p in lock["package"] if p["name"] == "wasm-bindgen")
        if run("wasm-bindgen", "--version", capture=True).strip() != f"wasm-bindgen {version}":
            result["wasm"].append(f"wasm-bindgen {version}")
        if not (os.environ.get("CC_wasm32_unknown_unknown") or shutil.which("clang")):
            result["wasm"].append("wasm-capable clang (CC_wasm32_unknown_unknown)")
    return result


def pack_tar(output, files):
    with tarfile.open(output, "w:gz") as archive:
        for path, target in files:
            archive.add(path, arcname=target)


def cargo_sources(package, scratch, env):
    # Cargo resolves the locked path dependencies only if the folders keep their relative positions.
    source = scratch / "cargo-source"
    source.mkdir()
    for path in run("git", "ls-files", "-z", capture=True).split("\0"):
        tracked = ROOT / path
        if not path or not tracked.is_file():
            continue
        dest = source / "bigip-control-rs" / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(tracked, dest, follow_symlinks=False)
    for pin in sorted(ROOT.glob("*.rev")):
        archive = scratch / f"{pin.stem}.tar"
        run("git", "archive", f"--prefix={pin.stem}/", "-o", archive, pin.read_text().strip(),
            cwd=ROOT.parent / pin.stem)
        with tarfile.open(archive) as snapshot:
            snapshot.extractall(source, filter="data")
        archive.unlink()
    packed = package / f"{NAME}-cargo.tar.gz"
    pack_tar(packed, [(source, NAME)])
    shutil.rmtree(source)
    check_cargo_sources(packed, scratch / "cargo-installed", env)


def check_cargo_sources(packed, installed, env):
    """The archive builds in an empty folder, with the command of the install guide."""
    with tarfile.open(packed) as archive:
        archive.extractall(installed, filter="data")
    root = installed / NAME
    # A target folder of its own: a shared one can hold paths of the repository.
    env = dict(env, CARGO_TARGET_DIR=str(installed / "target"), CARGO_PROFILE_DEV_DEBUG="0")
    run("cargo", "build", "--locked", "--workspace", "--lib",
        "--manifest-path", "bigip-control-rs/Cargo.toml", cwd=root, env=env)
    # These bindings are workspaces of their own.
    for name in ("python", "wasm"):
        run("cargo", "metadata", "--locked", "--format-version", "1",
            "--manifest-path", f"bigip-control-rs/bindings/{name}/Cargo.toml", cwd=root, env=env, capture=True)
    shutil.rmtree(installed)


def check_error_table(language, *command, env):
    """Each error of the shared table has its type and its fields through the installed package."""
    run(sys.executable, ROOT / "bindings/tests/test_errors.py", language, "--", *command, env=env)


def check_fault_table(language, *command, env):
    """An exchange of the program that fails gives the result of the fault table through the installed package."""
    run(sys.executable, ROOT / "bindings/tests/test_error_matrix.py", language, "--", *command, env=env)


def check_old_library(root, file, *command, env):
    """The package refuses a native library that is older than itself."""
    run(sys.executable, ROOT / "bindings/tests/test_abi_version.py", root, file, "--", *command, env=env)


def check_c_abi(include, library):
    """The library has each function that a header declares."""
    declared = set()
    for header in sorted((include / "c").rglob("*.h")):
        text = re.sub(r"/\*.*?\*/|//[^\n]*", "", header.read_text(), flags=re.DOTALL)
        text = re.sub(r"static inline.*?\n}\n", "", text, flags=re.DOTALL)
        declared |= set(re.findall(r"^(?!\s*typedef\b)[^\n(]*?\b(bigip_\w+)\(", text, re.MULTILINE))
    # The bitcode in the objects of Rust can be newer than the reader of Xcode.
    options = ["--no-llvm-bc"] if sys.platform == "darwin" else []
    symbols = run("nm", "-g", *options, library, capture=True)
    # macOS puts an underscore before each symbol.
    defined = set(re.findall(r" T _?(bigip_\w+)$", symbols, re.MULTILINE))
    if not declared or declared - defined:
        raise RuntimeError(f"The C library has {len(defined)} functions, and not these: {sorted(declared - defined)}")


def c_package(package, scratch, env):
    native = scratch / "c-sdk"
    (native / "include/c").mkdir(parents=True)
    (native / "include/cpp").mkdir()
    (native / "lib").mkdir()
    shutil.copy(BINDING / "c/bigip.h", native / "include/c")
    shutil.copytree(BINDING / "c/bigip", native / "include/c/bigip")
    shutil.copy(BINDING / "cpp/bigip.hpp", native / "include/cpp")
    shutil.copytree(BINDING / "cpp/bigip", native / "include/cpp/bigip")
    shutil.copy(ROOT / "LICENSE", native)
    for language in ("c", "cpp"):
        shutil.copytree(BINDING / language / "examples", native / language / "examples",
                        ignore=shutil.ignore_patterns("*.svg"))
    obj = scratch / "bigip.o"
    library = native / "lib/libbigip-control.a"
    run("cc", "-std=c11", "-O2", "-fPIC", "-c", BINDING / "c/bigip.c", "-o", obj)
    shutil.copyfile(C_LIBRARY, library)
    run("ar", "rcs", library, obj)
    native_links = ["-lpthread", "-ldl", "-lm"]
    if sys.platform == "darwin":
        native_links += ["-framework", "Security", "-framework", "CoreFoundation",
                         "-framework", "SystemConfiguration"]
    binary = scratch / "c-sdk-smoke"
    offline_env = dict(env, PATH="")
    for compiler, source in (("cc", "layers.c"), ("c++", "layers.cpp")):
        example = native / ("c" if compiler == "cc" else "cpp") / "examples" / source
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", example, library, *native_links, "-o", binary)
        assert_response(run(binary, request_file(scratch), capture=True, env=offline_env))
    run("cc", "-std=c11", "-I", native / "include", BINDING / "c/tests/protocol_test.c",
        library, *native_links, "-o", binary)
    run(binary, env=offline_env)
    for compiler, source, expected in (
        ("cc", "model/endpoint.c", "2001:db8::1 domain=0 port=0 folder=/Common/apps"),
        ("c++", "model/endpoint.cpp", "IPv6, 16 bytes domain=0 port=0 folder=/Common/apps"),
    ):
        example = native / ("c" if compiler == "cc" else "cpp") / "examples" / source
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", example, library, *native_links, "-o", binary)
        assert run(binary, capture=True, env=env).strip() == expected
    run("cc", "-std=c11", "-I", native / "include",
        BINDING / "c/tests/model/pool_member_endpoint_test.c", library, *native_links,
        "-o", binary)
    run(binary, env=env)
    archive_fixtures = ROOT.parent / "bigip-archive-rs" / "fixtures"
    run("cc", "-std=c11", "-I", native / "include",
        BINDING / "c/tests/model/archive_options_test.c", library, *native_links,
        "-o", binary)
    run(binary, archive_fixtures / "sample.ucs", archive_fixtures / "sample-encrypted.ucs",
        archive_fixtures / "sample.passphrase", env=env)
    for compiler, source in (("cc", "adaptor/archive.c"), ("c++", "adaptor/archive.cpp")):
        example = native / ("c" if compiler == "cc" else "cpp") / "examples" / source
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", example, library, *native_links, "-o", binary)
        run(sys.executable, ROOT / "bindings/tests/test_archive_fixture.py", "--", binary, env=env)
    for compiler, source in (("cc", "adaptor/tmsh.c"), ("c++", "adaptor/tmsh.cpp"),
                             ("cc", "driver/rest.c"), ("c++", "driver/rest.cpp")):
        example = native / ("c" if compiler == "cc" else "cpp") / "examples" / source
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", example, library, *native_links, "-o", binary)
    for compiler, source, check, *options in (
        ("cc", "estate/estate.c", "test_native_estate.py"),
        ("cc", "estate/estate_readers.c", "test_estate_readers.py"),
        ("c++", "estate/estate.cpp", "test_native_estate.py"),
        ("c++", "estate/estate_readers.cpp", "test_estate_readers.py"),
        ("cc", "orchestrator/rollout.c", "test_native_rollout.py"),
        ("c++", "orchestrator/rollout.cpp", "test_native_rollout.py"),
        ("cc", "driver/rest_target.c", "test_rest_target.py"),
        ("c++", "driver/rest_target.cpp", "test_rest_target.py"),
        ("cc", "profile/rule_timing.c", "test_rule_timing.py"),
        ("cc", "profile/sample_timing.c", "test_timing_sample.py", "--taxonomy-codes"),
        ("c++", "profile/rule_timing.cpp", "test_rule_timing.py"),
        ("c++", "profile/sample_timing.cpp", "test_timing_sample.py", "--taxonomy-codes"),
        ("cc", "profile/sample_connections.c", "test_connection_sample.py", "--taxonomy-codes"),
        ("c++", "profile/sample_connections.cpp", "test_connection_sample.py", "--taxonomy-codes"),
        ("cc", "driver/declared.c", "test_declared.py", "--taxonomy-codes"),
        ("c++", "driver/declared.cpp", "test_declared.py", "--taxonomy-codes"),
        ("cc", "secret/secrets.c", "test_secrets.py"),
        ("cc", "driver/tmsh_change.c", "test_tmsh_change.py", "--example"),
        ("c++", "secret/secrets.cpp", "test_secrets.py"),
        ("c++", "driver/tmsh_change.cpp", "test_tmsh_change.py", "--example"),
    ):
        example = native / ("c" if compiler == "cc" else "cpp") / "examples" / source
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", example, library, *native_links, "-o", binary)
        run(sys.executable, ROOT / "bindings/tests" / check, *options, "--", binary, env=env)
    for compiler, source, check in (
        ("cc", "secret/write_secret.c", "test_write_secret.py"),
        ("c++", "secret/write_secret.cpp", "test_write_secret.py"),
        ("cc", "transport/driver.c", "test_driver.py"),
        ("c++", "transport/driver.cpp", "test_driver.py"),
    ):
        example = native / ("c" if compiler == "cc" else "cpp") / "examples" / source
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", example, library, "-lcurl", *native_links, "-o", binary)
        run(sys.executable, ROOT / "bindings/tests" / check, "--", binary, env=env)
    for compiler, language, standard, suffix in (("cc", "c", "c11", "c"), ("c++", "cpp", "c++17", "cpp")):
        rollout_test = BINDING / language / "tests/adaptor" / f"tls_rollout_test.{suffix}"
        run(compiler, f"-std={standard}", "-I", native / "include", rollout_test,
            library, *native_links, "-o", binary)
        run(binary, env=offline_env)
    check_c_abi(native / "include", library)
    client = BINDING / "cpp/tests/adaptor/abi_test.cpp"
    check_old_library(native / "include", "c/bigip/call.h", "sh", "-c", 'c++ -std=c++17 -I. "$@" -o client && ./client',
                      "sh", client, library, *native_links, env=env)
    # The tests of the typed layer: lifecycle, secrets, cancellation, errors and durable outcomes.
    for compiler, folder, extension in (("cc", "c", "c"), ("c++", "cpp", "cpp")):
        def build(source, folder=folder, compiler=compiler):
            run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17", "-I", native / "include",
                BINDING / folder / source, library, *native_links, "-o", binary)

        for test in ("adaptor/adaptor_test", "adaptor/cache_test", "model/kinds_test", "secret/secrets_test",
                     "transport/driver_test"):
            build(f"tests/{test}.{extension}")
            run(binary, env=offline_env if test == "transport/driver_test" else env)
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-Wall", "-Wextra", "-Werror", "-I", native / "include",
            BINDING / folder / f"tests/adaptor/workload_association_test.{extension}",
            library, *native_links, "-o", binary)
        run(binary, env=offline_env)
        build(f"tests/errors/errors_test.{extension}")
        check_error_table(folder, binary, env=env)
        build(f"tests/driver/error_matrix.{extension}")
        check_fault_table(folder, binary, env=env)
        build(f"tests/adaptor/tcp_sample_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py", binary, env=env)
        build(f"tests/adaptor/tls_findings_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_tls_findings.py", binary, env=offline_env)
        build(f"tests/adaptor/tls_listener_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py", binary, env=env)
        build(f"tests/transport/http_probe_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_http_probe.py", binary, env=env)
        build(f"tests/transport/tls_handshake_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", binary, env=env)
        build(f"tests/transport/tls_inspection_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py", binary, env=env)
        build(f"tests/transport/tls_serving_test.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--serving", binary, env=env)
        build(f"examples/driver/inspect_rest.{extension}")
        run(sys.executable, ROOT / "bindings/tests/test_private_ca.py", *(["--typed"] if folder == "cpp" else []),
            "--", binary, env=env)
    binary.unlink()
    pack_tar(package / f"{NAME}-c-cpp.tar.gz", [(native, "bigip-control")])


def request_file(scratch):
    path = scratch / "request.json"
    path.write_text(REQUEST)
    return path


def assert_response(output):
    response = json.loads(output)
    if response.get("version") != 1 or "result" not in response:
        raise RuntimeError(f"Package smoke request failed: {response}")


def go_package(package, scratch, env):
    version = f"v{VERSION}"
    proxy = scratch / "go-proxy"
    versions = proxy / GO_MODULE / "@v"
    versions.mkdir(parents=True)
    shutil.copy(BINDING / "go/go.mod", versions / f"{version}.mod")
    timestamp = run("git", "show", "-s", "--format=%cI", "HEAD", capture=True).strip()
    (versions / f"{version}.info").write_text(json.dumps({"Version": version, "Time": timestamp}))
    (versions / "list").write_text(f"{version}\n")
    with zipfile.ZipFile(versions / f"{version}.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        prefix = f"{GO_MODULE}@{version}"
        # The module has a folder for each package. The examples and the test programs stay out.
        folders = sorted({path.parent.relative_to(BINDING / "go").as_posix()
                          for path in (BINDING / "go").rglob("*.go")} - {"."})
        for folder in ("", *(f"{folder}/" for folder in folders
                             if not folder.startswith(("examples", "internal/test")))):
            for path in sorted((BINDING / "go" / folder).glob("*")):
                if path.is_file() and path.suffix != ".a":
                    archive.write(path, f"{prefix}/{folder}{path.name}")
        archive.write(BINDING / "c/bigip.h", f"{prefix}/adaptor/native/bigip.h")
        for header in sorted((BINDING / "c/bigip").glob("*.h")):
            archive.write(header, f"{prefix}/adaptor/native/bigip/{header.name}")
        archive.write(C_LIBRARY, f"{prefix}/adaptor/native/libbigip-control.a")
        archive.write(ROOT / "LICENSE", f"{prefix}/LICENSE")
    consumer = scratch / "go-consumer"
    consumer.mkdir()
    shutil.copy(BINDING / "go/examples/main.go", consumer)
    shutil.copytree(BINDING / "go/examples/transport/driver", consumer / "driver")
    (consumer / "go.mod").write_text(f"module smoke\ngo 1.26\nrequire {GO_MODULE} {version}\n")
    go_env = dict(env, GOPROXY=proxy.as_uri(), GOSUMDB="off", GOWORK="off",
                  GOMODCACHE=str(scratch / "go-cache"), GOCACHE=str(scratch / "go-build-cache"),
                  BIGIP_ARCHIVE_FIXTURES=str(ROOT.parent / "bigip-archive-rs" / "fixtures"))
    # The headers and the library come from the module, and from no other place.
    installed_env = dict(go_env, GOENV="off", GOFLAGS="", CGO_CPPFLAGS="", CGO_CFLAGS="",
                         CGO_LDFLAGS="", CPATH="", C_INCLUDE_PATH="",
                         BIGIP_FIXTURES=str(ROOT / "fixtures"))
    # Let Go validate the distributable archive before the extracted-module tests.
    run("go", "mod", "download", GO_MODULE, cwd=consumer, env=installed_env)
    # All the tests of the module, with the fixtures at the places that they expect.
    layout = scratch / "go-module"
    (layout / "bindings").mkdir(parents=True)
    with zipfile.ZipFile(versions / f"{version}.zip") as archive:
        archive.extractall(layout / "extracted")
    module = (layout / "extracted" / f"{GO_MODULE}@{version}").rename(layout / "bindings/go")
    (layout / "fixtures").symlink_to(ROOT / "fixtures")
    (layout / "bindings/tests").symlink_to(BINDING / "tests")
    run("go", "test", "./...", cwd=module, env=installed_env)
    # The module does not ship its test programs.
    shutil.copytree(BINDING / "go/internal/test/errormatrix", module / "internal/test/errormatrix")
    faults = scratch / "error-matrix"
    run("go", "build", "-o", faults, "./internal/test/errormatrix", cwd=module, env=installed_env)
    check_fault_table("go", faults, env=installed_env)
    # Go does not see a change of a header in a subfolder, so each run has its own flag and cache entry.
    check_old_library(module, "adaptor/native/bigip/call.h", "sh", "-c",
                      'CGO_CFLAGS="-DRUN=$$" exec go test -run HeadersOfAnotherVersion ./adaptor/native',
                      env=installed_env)
    run("go", "test", f"{GO_MODULE}/adaptor/native", cwd=consumer, env=installed_env)
    listener = scratch / "go-tls-listener"
    shutil.copytree(BINDING / "go/internal/test/tlslistener", consumer / "tlslistener")
    run("go", "build", "-o", listener, "./tlslistener", cwd=consumer, env=installed_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py", listener, env=env)
    client = scratch / "go-sdk-smoke"
    run("go", "build", "-o", client, ".", cwd=consumer, env=go_env)
    assert_response(run(client, request_file(scratch), cwd=consumer, env=dict(go_env, PATH=""), capture=True))
    run("go", "build", "-o", scratch / "go-driver", "./driver", cwd=consumer, env=go_env)
    run(sys.executable, ROOT / "bindings/tests/test_driver.py", "--", scratch / "go-driver", env=env)
    pack_tar(package / f"{NAME}-go-proxy.tar.gz", [(proxy, "go-proxy")])


def java_package(package, scratch, env):
    classes = scratch / "classes"
    jar = package / f"{NAME}.jar"
    library = java_binding.build(classes, scratch / "jni", C_LIBRARY)
    shutil.copy(library, package)
    shutil.copy(ROOT / "LICENSE", classes)
    run("jar", "--create", "--file", jar, "-C", classes, ".")
    shutil.copytree(BINDING / "java/examples", package.parent / "java/examples")
    example = scratch / "java-example"
    example.mkdir()
    run("javac", "--release", "21", "-encoding", "UTF-8", "-cp", jar, "-d", example,
        BINDING / "java/examples/BigipLayers.java", BINDING / "java/test/client/ClientTest.java")
    java_executable = shutil.which("java", path=env["PATH"])
    if java_executable is None:
        raise RuntimeError("The Java SDK requires a Java runtime")
    client = (Path(java_executable).resolve(), "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea",
              f"-Djava.library.path={package}", "-cp", f"{jar}{os.pathsep}{example}")
    offline_env = dict(env, PATH="")
    assert_response(run(*client, "BigipLayers", request_file(scratch), env=offline_env, capture=True))
    run(*client, "ClientTest", env=offline_env)
    output = run("java", "--enable-native-access=ALL-UNNAMED", f"-Djava.library.path={package}", "-cp", jar,
                 BINDING / "java/examples/model/BigipEndpoint.java", env=env, capture=True)
    assert "IP address, 16 bytes" in output and "Port 0 (any)" in output
    run("javac", "--release", "21", "-encoding", "UTF-8", "-cp", jar, "-d", example,
        BINDING / "java/examples/BigipConnect.java",
        BINDING / "java/examples/adaptor/BigipArchive.java", BINDING / "java/test/adaptor/ArchiveTest.java",
        BINDING / "java/examples/orchestrator/BigipRollout.java", BINDING / "java/test/orchestrator/RolloutTest.java",
        BINDING / "java/examples/estate/BigipEstate.java", BINDING / "java/test/estate/EstateTest.java",
        BINDING / "java/examples/estate/BigipEstateReaders.java",
        BINDING / "java/examples/driver/BigipTmsh.java", BINDING / "java/examples/driver/BigipRest.java",
        BINDING / "java/examples/driver/BigipRestTarget.java", BINDING / "java/examples/profile/BigipRuleTiming.java",
        BINDING / "java/examples/profile/BigipSampleTiming.java",
        BINDING / "java/examples/profile/BigipSampleConnections.java",
        BINDING / "java/examples/driver/BigipDeclared.java", BINDING / "java/test/driver/DeclaredTest.java",
        BINDING / "java/examples/secret/BigipSecrets.java", BINDING / "java/examples/secret/BigipWriteSecret.java",
        BINDING / "java/test/secret/SecretsTest.java", BINDING / "java/examples/transport/BigipDriver.java",
        BINDING / "java/test/transport/DriverTest.java", BINDING / "java/examples/driver/BigipTmshChange.java",
        BINDING / "java/test/driver/TmshChangeTest.java", BINDING / "java/examples/driver/BigipInspectRest.java")
    # The tests of the typed layer: lifecycle, secrets, cancellation, errors and durable outcomes.
    run("javac", "--release", "21", "-encoding", "UTF-8", "-cp", f"{jar}{os.pathsep}{example}", "-d", example,
        BINDING / "java/test/adaptor/AdaptorTest.java", BINDING / "java/test/adaptor/CertificateExpiryTest.java",
        BINDING / "java/test/adaptor/TlsFindingsTest.java",
        BINDING / "java/test/adaptor/TlsRolloutTest.java",
        BINDING / "java/test/transport/TlsHandshakeTest.java", BINDING / "java/test/transport/TlsInspectionTest.java",
        BINDING / "java/test/transport/TlsServingTest.java", BINDING / "java/test/transport/HttpProbeTest.java",
        BINDING / "java/test/driver/TcpEvidenceTest.java",
        BINDING / "java/test/driver/TlsListenerTest.java",
        BINDING / "java/test/model/KindsTest.java",
        BINDING / "java/test/adaptor/RrdArchiveTest.java",
        BINDING / "java/test/adaptor/WorkloadAssociationsTest.java",
        BINDING / "java/test/adaptor/EncryptedUcsTest.java",
        BINDING / "java/test/adaptor/CacheTest.java",
        BINDING / "java/test/adaptor/OnboardingTest.java",
        BINDING / "java/test/adaptor/EstateStageTest.java",
        BINDING / "java/test/model/LinksTest.java", BINDING / "java/test/model/VariablesTest.java",
        BINDING / "java/test/errors/ErrorsTest.java", BINDING / "java/test/driver/ErrorMatrix.java")
    java = ("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
            "-cp", f"{jar}{os.pathsep}{example}")
    loader = "io/github/bitwisecook/bigip/NativeLibrary.java"
    check_old_library(BINDING / "java/src", loader, "sh", "-c",
                      'javac --release 21 -d classes "$0" && java --enable-native-access=ALL-UNNAMED '
                      '-Djava.library.path="$1" -cp "classes:$2" "$3"',
                      loader, package, jar, BINDING / "java/examples/model/BigipEndpoint.java", env=env)
    run(*java, "AdaptorTest", env=env)
    run(*java, "CacheTest", env=env)
    run(java_executable, *java[1:], "RrdArchiveTest", env=offline_env)
    run(str(Path(java_executable).resolve()), *java[1:], "CertificateExpiryTest", env=offline_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_findings.py", *client, "TlsFindingsTest", env=offline_env)
    run(*client, "TlsRolloutTest", ROOT / "fixtures", env=offline_env)
    run(sys.executable, ROOT / "bindings/tests/test_http_probe.py", *client, "HttpProbeTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", *client, "TlsHandshakeTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py", *client, "TlsInspectionTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--serving", *client, "TlsServingTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py", *client, "TcpEvidenceTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py", *client, "TlsListenerTest", env=env)
    run(java_executable, *java[1:], "WorkloadAssociationsTest", env=offline_env)
    run(Path(java_executable).resolve(), *java[1:], "EncryptedUcsTest", env=dict(env, PATH=""))
    run(*java, "OnboardingTest", env=env)
    run(*java, "EstateStageTest", env=env)
    run(*java, "KindsTest", env=env)
    run(*java, "LinksTest", ROOT / "fixtures/tls-path/backup.ucs", env=env)
    run(*java, "VariablesTest", ROOT / "fixtures/variables/backup.ucs", env=env)
    check_error_table("java", *java, "ErrorsTest", env=env)
    check_fault_table("java", *java, "ErrorMatrix", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_private_ca.py", "--typed", "--", *java, "BigipInspectRest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_archive_fixture.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "ArchiveTest", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "RolloutTest",
        ROOT / "fixtures/estate/checkout-two-site-release.json", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_native_rollout.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipRollout", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "EstateTest",
        ROOT / "fixtures/estate/checkout-rehearsal.json", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_native_estate.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipEstate", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_estate_readers.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipEstateReaders", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_rest_target.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipRestTarget", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_rule_timing.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipRuleTiming", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_timing_sample.py", "--taxonomy-codes", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipSampleTiming", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_connection_sample.py", "--taxonomy-codes", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipSampleConnections", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "DeclaredTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_declared.py", "--taxonomy-codes", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipDeclared", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "SecretsTest",
        ROOT / "fixtures/estate/checkout-rehearsal.json", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_secrets.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipSecrets", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_write_secret.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipWriteSecret", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tmsh_change.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "TmshChangeTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tmsh_change.py", "--example", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipTmshChange", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "DriverTest", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_driver.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipDriver", env=env)



def kotlin_package(package, scratch, env):
    """The classes of the Kotlin module, over the JAR and the JNI library of the Java package."""
    home = Path(shutil.which("kotlinc")).resolve().parents[1]
    # Homebrew puts the distribution in `libexec`.
    libraries = next(folder for folder in (home / "libexec/lib", home / "lib") if folder.is_dir())
    coroutines = libraries / "kotlinx-coroutines-core-jvm.jar"
    java_jar = package / f"{NAME}.jar"
    jar = package / f"{NAME}-kotlin.jar"
    kotlinc("-jvm-target", "21", "-cp", os.pathsep.join(map(str, (java_jar, coroutines))), "-d", jar,
        BINDING / "kotlin/src")
    run("jar", "--update", "--file", jar, "-C", ROOT, "LICENSE")
    tests = scratch / "kotlin-tests"
    classpath = os.pathsep.join(map(str, (java_jar, jar, coroutines)))
    run("javac", "--release", "21", "-cp", java_jar, "-d", tests,
        BINDING / "java/test/adaptor/EncryptedUcsTest.java")
    # The tests are separate programs that use some names two times.
    for test in sorted((BINDING / "kotlin/test").rglob("*.kt")):
        kotlinc("-jvm-target", "21", "-cp", os.pathsep.join((classpath, str(tests))), "-d", tests, test)
    runtime = os.pathsep.join((classpath, str(tests), str(libraries / "kotlin-stdlib.jar")))
    options = ("--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}")
    java = ("java", *options, "-cp", runtime)
    loader = "io/github/bitwisecook/bigip/NativeLibrary.java"
    check_old_library(BINDING / "java/src", loader, "sh", "-c",
                      'javac --release 21 -d classes "$0" && cp="classes:$1" && shift && exec java -cp "$cp" "$@"',
                      loader, runtime, *options, "KindsTestKt", env=env)
    run(*java, "AdaptorTestKt", env=env)
    run(*java, "CacheTestKt", env=env)
    java_executable = shutil.which("java", path=env["PATH"])
    run(sys.executable, ROOT / "bindings/tests/test_rest_catalogue_https.py", "--jobs", "3", "--empty-path",
        "--", Path(java_executable).resolve(), *java[1:], "RestCatalogueHttpsKt", env=env)
    run(java_executable, *java[1:], "RrdArchiveTestKt", env=dict(env, PATH=""))
    run(java_executable, *java[1:], "CertificateExpiryTestKt", env=dict(env, PATH=""))
    run(sys.executable, ROOT / "bindings/tests/test_tls_findings.py",
        Path(java_executable).resolve(), *java[1:], "TlsFindingsTestKt", env=dict(env, PATH=""))
    run(java_executable, *java[1:], "TlsRolloutTestKt", ROOT / "fixtures", env=dict(env, PATH=""))
    run(sys.executable, ROOT / "bindings/tests/test_http_probe.py",
        Path(java_executable).resolve(), *java[1:], "HttpProbeTestKt", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py",
        Path(java_executable).resolve(), *java[1:], "TlsHandshakeTestKt", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py",
        Path(java_executable).resolve(), *java[1:], "TlsInspectionTestKt", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--serving",
        Path(java_executable).resolve(), *java[1:], "TlsServingTestKt", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py",
        Path(java_executable).resolve(), *java[1:], "TcpEvidenceTestKt", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py",
        Path(java_executable).resolve(), *java[1:], "TlsListenerTestKt", env=env)
    run(java_executable, *java[1:], "WorkloadAssociationsTestKt", env=dict(env, PATH=""))
    run(Path(java_executable).resolve(), *java[1:], "EncryptedUcsKotlinTestKt", env=dict(env, PATH=""))
    run(*java, "OnboardingTestKt", env=env)
    run(*java, "EstateStageTestKt", env=env)
    run(*java, "KindsTestKt", env=env)
    run(*java, "LinksTestKt", ROOT / "fixtures/tls-path/backup.ucs", env=env)
    run(*java, "VariablesTestKt", ROOT / "fixtures/variables/backup.ucs", env=env)
    check_error_table("kotlin", *java, "ErrorsTestKt", env=env)
    check_fault_table("kotlin", *java, "ErrorMatrixKt", env=env)

    examples = scratch / "kotlin-estate-examples"
    kotlinc("-jvm-target", "21", "-cp", classpath, "-d", examples,
        BINDING / "kotlin/examples/application/BigipRollout.kt",
        BINDING / "kotlin/examples/estate/BigipEstateReaders.kt")
    estate_java = ("java", *options, "-cp", os.pathsep.join((runtime, str(examples))))
    run(sys.executable, ROOT / "bindings/tests/test_native_rollout.py", "--", *estate_java, "BigipRolloutKt", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_estate_readers.py", "--", *estate_java, "BigipEstateReadersKt", env=env)


def swift_package(package, scratch, env):
    """The Swift sources with the C headers and the static library, for a dependency by path."""
    sdk = scratch / "swift-sdk"
    (sdk / "c").mkdir(parents=True)
    (sdk / "lib").mkdir()
    shutil.copy(BINDING / "c/bigip.h", sdk / "c")
    shutil.copytree(BINDING / "c/bigip", sdk / "c/bigip")
    shutil.copy(C_LIBRARY, sdk / "lib")
    shutil.copy(ROOT / "LICENSE", sdk)
    for path in run("git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "bindings/swift",
                    capture=True).split("\0"):
        if path and (ROOT / path).is_file():
            target = sdk / Path(path).relative_to("bindings")
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / path, target)
    archive = scratch / f"{NAME}-swift.tar.gz"
    pack_tar(archive, [(sdk, "bigip-control-swift")])

    # The tests run in the extracted package, with the fixtures at the places that they expect.
    installed, old = scratch / "swift-installed", scratch / "swift-old"
    with tarfile.open(archive) as source:
        source.extractall(installed, filter="data")
        source.extractall(old, filter="data")
    root = installed / "bigip-control-swift"
    (root / "tests").symlink_to(BINDING / "tests")
    (installed / "fixtures").symlink_to(ROOT / "fixtures")
    # The library comes from the package, and from no other place.
    swift_env = {key: value for key, value in env.items() if key not in ("BIGIP_CONTROL_LIB_DIR", "CARGO_TARGET_DIR")}
    swift_env["BIGIP_ARCHIVE_FIXTURES"] = str(ROOT.parent / "bigip-archive-rs/fixtures")
    run("swift", "test", cwd=root / "swift", env=swift_env)
    consumer = root / "swift/Examples/Consumer"
    output = run("swift", "run", "-q", "Consumer", cwd=consumer, env=swift_env, capture=True)
    assert {
        "preview: ratio 2 -> 5",
        "commit: ratio 5, run committed",
        "revert: ratio 2, neighbour ratio 1",
    }.issubset(output.splitlines()), output

    def swift_executable(folder, name):
        location = run("swift", "build", "--show-bin-path", cwd=folder, env=swift_env, capture=True)
        return Path(location.strip()) / name

    run("swift", "build", "--product", "RESTCatalogueFixture", cwd=consumer, env=swift_env)
    report = ("--out", env["BIGIP_SWIFT_REST_HTTPS_REPORT"]) if env.get("BIGIP_SWIFT_REST_HTTPS_REPORT") else ()
    run(sys.executable, ROOT / "bindings/tests/test_rest_catalogue_https.py", "--jobs", "3", "--empty-path",
        *report, "--", swift_executable(consumer, "RESTCatalogueFixture"), env=swift_env)
    run("swift", "build", "--product", "HTTPProbeFixture", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_http_probe.py",
        swift_executable(consumer, "HTTPProbeFixture"), env=swift_env)
    run("swift", "build", "--product", "TLSProbe", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py",
        swift_executable(consumer, "TLSProbe"), env=swift_env)
    run("swift", "build", "--product", "TLSInspectionProbe", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py",
        swift_executable(consumer, "TLSInspectionProbe"), env=swift_env)
    run("swift", "build", "--product", "TLSServingProbe", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--serving",
        swift_executable(consumer, "TLSServingProbe"), env=swift_env)
    run("swift", "build", "--product", "TCPEvidenceProbe", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py",
        swift_executable(consumer, "TCPEvidenceProbe"), env=swift_env)
    run("swift", "build", "--product", "TLSFindings", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_findings.py",
        swift_executable(consumer, "TLSFindings"), env=dict(swift_env, PATH=""))
    run("swift", "build", "--product", "TLSListenerProbe", cwd=consumer, env=swift_env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py",
        swift_executable(consumer, "TLSListenerProbe"), env=swift_env)
    fixtures = ROOT / "fixtures/estate"
    estate = run("swift", "run", "-q", "EstatePlanning",
                 fixtures / "checkout-two-site-release.json",
                 fixtures / "checkout-rehearsal.json", fixtures / "checkout.scf",
                 cwd=consumer, env=swift_env, capture=True)
    assert "Application checkout" in estate and "Stage 2 promotion" in estate, estate
    assert "no driver for this authority" in estate, estate
    run("swift", "build", "--product", "WorkloadLookup", cwd=consumer, env=swift_env)
    bin_path = run("swift", "build", "--show-bin-path", cwd=consumer, env=swift_env, capture=True).strip()
    observed = run(Path(bin_path) / "WorkloadLookup", cwd=consumer, env=dict(swift_env, PATH=""), capture=True)
    assert observed.strip() == "registry r7 /Tenant/checkout", observed
    client = root / "swift/Tests/ErrorMatrix"
    run("swift", "build", cwd=client, env=swift_env)
    check_fault_table("swift", swift_executable(client, "ErrorMatrix"), env=swift_env)
    # SwiftPM does not see a change of a system header, so each run is a new build.
    check_old_library(old / root.name, "c/bigip/call.h", "sh", "-c",
                      'rm -rf "$0/.build" && swift run -q --package-path "$0" Consumer', "swift/Examples/Consumer", env=swift_env)
    archive.replace(package / archive.name)


def module_files(root, *entries):
    """The entries and each file that they import, from ROOT."""
    found, waiting = set(), [root / entry for entry in entries]
    while waiting:
        path = waiting.pop()
        if path in found:
            continue
        found.add(path)
        for name in re.findall(r"""(?:\bfrom|\bimport)[ (]*"(\.[^"]+)\.mjs\"""", path.read_text(encoding="utf-8")):
            suffix = ".d.mts" if path.name.endswith(".d.mts") else ".mjs"
            waiting.append((path.parent / f"{name}{suffix}").resolve())
    return sorted(path.relative_to(root) for path in found)


def js_targets(exports):
    """Each path of the `exports` of a package, for `Path.glob`."""
    return sorted({target.removeprefix("./") for conditions in exports.values() if conditions
                   for target in conditions.values()})


def npm_package(package, scratch, env, wasm=False):
    stage = scratch / ("npm-wasm" if wasm else "npm-js")
    stage.mkdir()
    shutil.copy(ROOT / "LICENSE", stage)
    if wasm:
        wasm_env = dict(env)
        wasm_env.setdefault("CC_wasm32_unknown_unknown", "clang")
        run("cargo", "build", "--release", "--locked", "--target", "wasm32-unknown-unknown",
            "--manifest-path", BINDING / "wasm/Cargo.toml", env=wasm_env)
        module = TARGET / "wasm32-unknown-unknown/release/bigip_control_wasm.wasm"
        run("wasm-bindgen", module, "--target", "web", "--out-name", "index", "--out-dir", stage)
        manifest = {"name": "bigip-control-wasm", "version": VERSION, "type": "module",
                    "exports": {
                        ".": {"types": "./index.d.ts", "default": "./index.js"},
                        "./browser": {"types": "./browser.d.mts", "default": "./browser.mjs"},
                    }, "license": "MIT"}
        (stage / "package.json").write_text(json.dumps(manifest))
        node_binding.compile_source()
        for path in module_files(BINDING / "js/dist", "browser.mjs", "browser.d.mts"):
            (stage / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(BINDING / "js/dist" / path, stage / path)
        shutil.copy(BINDING / "wasm/README.md", stage)
    else:
        for name in ("package.json", "README.md"):
            shutil.copy(BINDING / "js" / name, stage)
        node_binding.compile_source()
        shutil.copytree(BINDING / "js/dist", stage / "dist")
        node_binding.build(C_LIBRARY, stage / "native")
    info = json.loads(run("npm", "pack", "--json", "--pack-destination", package, cwd=stage, capture=True))
    installed = scratch / ("unpacked-wasm" if wasm else "unpacked-js")
    installed.mkdir()
    with tarfile.open(package / info[0]["filename"]) as archive:
        archive.extractall(installed, filter="data")
    if wasm:
        entry = (installed / "package/index.js").as_uri()
        module = json.dumps(str(installed / "package/index_bg.wasm"))
        browser = (installed / "package/browser.mjs").as_uri()
        smoke = f"""import {{ readFileSync }} from "node:fs";
import {{ initSync, invoke }} from {json.dumps(entry)};
import {{ Endpoint, MonitorPolicy, useModule }} from {json.dumps(browser)};
initSync({{ module: readFileSync({module}) }});
useModule(invoke);
const policy = MonitorPolicy.parse("min 1 of {{ /Common/Checkout/tcp /Common/https }}");
if (policy.mode !== "at_least" || policy.minimum !== 1 || policy.monitors[0].folder.path !== "/Common/Checkout") {{
  throw new Error("The packaged browser shim lost monitor policy fields");
}}
const endpoint = Endpoint.parse("/Common/App/[2001:db8::1%0]:any");
if (endpoint.routeDomain !== 0 || endpoint.port !== 0 || endpoint.folder.path !== "/Common/App") {{
  throw new Error("The packaged browser shim lost endpoint fields");
}}
console.log(invoke({json.dumps(REQUEST)}));"""
        assert_response(run("node", "--input-type=module", "-", input=smoke, env=env, capture=True))
        archive_example = installed / "package/archive-example.mjs"
        shutil.copy(BINDING / "wasm/examples/adaptor/archive.mjs", archive_example)
        run(sys.executable, ROOT / "bindings/tests/test_archive_fixture.py", "--", "node",
            BINDING / "wasm/test/adaptor/archive.mjs", entry, browser, archive_example.as_uri(), env=env)
        run("node", BINDING / "wasm/test/adaptor/projected-inventory.mjs", entry, browser, env=env)
        run("node", BINDING / "wasm/test/driver/inventory-refresh.mjs", entry, browser, env=env)
        run("node", BINDING / "wasm/test/adaptor/statistics.mjs", entry, browser, env=env)
        run("node", BINDING / "wasm/test/adaptor/logs.mjs", entry, browser, env=env)
        run("node", BINDING / "wasm/test/adaptor/rrd-history.mjs", entry, browser, env=env)
        node_executable = shutil.which("node", path=env["PATH"])
        if node_executable is None:
            raise RuntimeError("The Wasm SDK requires Node.js for installed package tests")
        run(Path(node_executable).resolve(), BINDING / "wasm/test/adaptor/rrd-archive.mjs", entry, browser,
            env=dict(env, PATH=""))
        run("node", BINDING / "wasm/test/adaptor/certificate-expiry.mjs", entry, browser, env=env)
        run(sys.executable, BINDING / "tests/test_tls_findings.py", Path(node_executable).resolve(),
            BINDING / "wasm/test/adaptor/tls-findings.mjs", entry, browser,
            BINDING / "tests/tls_findings.mjs", env=dict(env, PATH=""))
        finding_types = installed / "package/tls-findings-types.mts"
        shutil.copy(BINDING / "wasm/test/adaptor/tls-findings-types.mts", finding_types)
        run("node", BINDING / "js/node_modules/typescript/bin/tsc",
            "--module", "NodeNext", "--strict", "--noEmit", finding_types, env=env)
        run("node", BINDING / "wasm/test/adaptor/tls-rollout.mjs", entry, browser, ROOT / "fixtures", env=env)
        run(Path(node_executable).resolve(), BINDING / "wasm/test/adaptor/http-probe.mjs", entry, browser,
            env=dict(env, PATH=""))
        run(Path(node_executable).resolve(), BINDING / "wasm/test/adaptor/tcp-evidence.mjs", entry, browser,
            env=dict(env, PATH=""))
        run(Path(node_executable).resolve(), BINDING / "wasm/test/adaptor/tls-handshake.mjs", entry, browser,
            ROOT / "fixtures/tls/www.crt", env=dict(env, PATH=""))
        run(Path(node_executable).resolve(), BINDING / "wasm/test/adaptor/tls-listener.mjs", entry, browser,
            ROOT / "fixtures/tls/www.crt", env=dict(env, PATH=""))
        run(Path(node_executable).resolve(), BINDING / "wasm/test/estate/workload-associations.mjs", entry, browser,
            env=dict(env, PATH=""))
        run(Path(node_executable).resolve(), BINDING / "wasm/test/adaptor/encrypted-ucs.mjs", browser,
            env=dict(env, PATH=""))
        ucs_types = installed / "package/encrypted-ucs-types.mts"
        shutil.copy(BINDING / "wasm/test/adaptor/encrypted-ucs-types.mts", ucs_types)
        run("node", BINDING / "js/node_modules/typescript/bin/tsc", "--module", "NodeNext", "--strict",
            "--noEmit", ucs_types, env=env)
        run("node", BINDING / "wasm/test/adaptor/commit.mjs", entry, env=env)
        run("node", BINDING / "wasm/test/adaptor/as3-workload.mjs", entry, env=env)
        native_sdk = scratch / "unpacked-js/consumer/node_modules/bigip-control/dist/sync/index.mjs"
        if native_sdk.is_file() and (package / f"{NAME}.tgz").is_file():
            run("node", BINDING / "wasm/test/adaptor/as3-handoff.mjs", entry, native_sdk.as_uri(), env=env)
        estate_example = installed / "package/estate-example.mjs"
        shutil.copy(BINDING / "wasm/examples/estate/estate.mjs", estate_example)
        estate_test = (BINDING / "wasm/test/estate/estate.mjs", entry, browser, estate_example.as_uri(),
                       ROOT / "fixtures/estate/checkout-rehearsal.json",
                       ROOT / "fixtures/estate/checkout-two-site-release.json")
        run("node", *estate_test, env=env)
        if minimum := env.get("BIGIP_WASM_MIN_NODE"):
            run(minimum, *estate_test, env=env)
        run("node", BINDING / "wasm/test/driver/rest-target.mjs", entry, browser,
            ROOT / "catalogue/v21-routes.json", env=env)
        run("node", BINDING / "wasm/test/driver/connection-lookup.mjs", entry, browser, env=env)
        if os.name == "posix":
            run("node", BINDING / "wasm/test/driver/persistence-count.mjs", entry, browser, env=env)
        run("node", BINDING / "wasm/test/driver/declared.mjs", entry, browser, env=env)
        run("node", BINDING / "wasm/test/driver/inventory.mjs", entry, browser, env=env)
        secrets_example = installed / "package/secrets-example.mjs"
        shutil.copy(BINDING / "wasm/examples/secret/secrets.mjs", secrets_example)
        run("node", BINDING / "wasm/test/secret/secrets.mjs", entry, browser, secrets_example.as_uri(),
            ROOT / "fixtures/estate/checkout-rehearsal.json", env=env)
        run(sys.executable, ROOT / "bindings/tests/test_rule_timing.py", "--", "node",
            BINDING / "wasm/test/profile/timing.mjs", entry, browser, env=env)
    else:
        consumer = installed / "consumer"
        package_dir = consumer / "node_modules" / "bigip-control"
        package_dir.parent.mkdir(parents=True)
        (installed / "package").rename(package_dir)
        example = consumer / "example.mjs"
        shutil.copy(BINDING / "js/examples/layers.mjs", example)
        assert_response(run("node", example, request_file(scratch), env=env, capture=True))
        for target in js_targets(json.loads((package_dir / "package.json").read_text())["exports"]):
            if not any(package_dir.glob(target)):
                raise RuntimeError(f"The npm package is missing {target}")
        native = consumer / "native.mjs"
        shutil.copy(BINDING / "js/test/installed/native.mjs", native)
        run("node", native, cwd=consumer, env=env)
        probe = consumer / "http-probe.mjs"
        shutil.copy(BINDING / "js/test/installed/http-probe.mjs", probe)
        for mode in ("async", "sync"):
            run(sys.executable, ROOT / "bindings/tests/test_http_probe.py",
                shutil.which("node"), probe, mode, cwd=consumer, env=env)
        type_probe = consumer / "http-probe-types.mts"
        shutil.copy(BINDING / "js/test/installed/http-probe-types.mts", type_probe)
        run("node", BINDING / "js/node_modules/typescript/bin/tsc",
            "--module", "NodeNext", "--strict", "--noEmit",
            "--typeRoots", BINDING / "js/node_modules/@types", "--types", "node",
            type_probe, cwd=consumer, env=env)
        findings = consumer / "tls-findings.mjs"
        shutil.copy(BINDING / "js/test/installed/tls-findings.mjs", findings)
        run(sys.executable, BINDING / "tests/test_tls_findings.py", Path(shutil.which("node")).resolve(),
            findings, BINDING / "tests/tls_findings.mjs", cwd=consumer, env=dict(env, PATH=""))
        finding_types = consumer / "tls-findings-types.mts"
        shutil.copy(BINDING / "js/test/installed/tls-findings-types.mts", finding_types)
        run("node", BINDING / "js/node_modules/typescript/bin/tsc",
            "--module", "NodeNext", "--strict", "--noEmit",
            "--typeRoots", BINDING / "js/node_modules/@types", "--types", "node",
            finding_types, cwd=consumer, env=env)
        handshake = consumer / "tls-handshake.mjs"
        shutil.copy(BINDING / "js/test/installed/tls-handshake.mjs", handshake)
        for mode in ("async", "sync"):
            run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py",
                shutil.which("node"), handshake, mode, cwd=consumer, env=env)
        handshake_receipt = consumer / "tls-handshake-receipt.mjs"
        shutil.copy(BINDING / "js/test/installed/tls-handshake-receipt.mjs", handshake_receipt)
        for mode in ("async", "sync"):
            run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--portable",
                shutil.which("node"), handshake_receipt, mode, cwd=consumer, env=env)
        listener_receipt = consumer / "tls-listener-receipt.mjs"
        shutil.copy(BINDING / "js/test/installed/tls-listener-receipt.mjs", listener_receipt)
        for mode in ("async", "sync"):
            run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py",
                shutil.which("node"), listener_receipt, mode, cwd=consumer, env=env)
        inspection = consumer / "tls-inspection.mjs"
        shutil.copy(BINDING / "js/test/installed/tls-inspection.mjs", inspection)
        for mode in ("async", "sync"):
            run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py",
                shutil.which("node"), "--no-warnings", inspection, mode, cwd=consumer, env=env)
        serving = consumer / "tls-serving.mjs"
        shutil.copy(BINDING / "js/test/installed/tls-serving.mjs", serving)
        for mode in ("async", "sync"):
            run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--serving",
                shutil.which("node"), serving, mode, cwd=consumer, env=env)
        for name in ("tcp-evidence.mjs", "tcp-receipt.mjs"):
            tcp = consumer / name
            shutil.copy(BINDING / "js/test/installed" / name, tcp)
            for mode in ("async", "sync"):
                run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py",
                    shutil.which("node"), "--no-warnings", tcp, mode, cwd=consumer, env=env)
        check_old_library(package_dir, "dist/adaptor/native.mjs", "node", "--input-type=module", "--eval",
                          'import { FixtureDevice } from "./dist/adaptor/index.mjs";'
                          'try { FixtureDevice.withPool("/Common/web", []); }'
                          "catch (error) { throw `${error.code}: ${error}`; }", env=env)
        ucs = consumer / "encrypted-ucs.mjs"
        shutil.copy(BINDING / "js/test/installed/encrypted-ucs.mjs", ucs)
        run(Path(shutil.which("node")).resolve(), "--test", ucs, cwd=consumer, env=dict(env, PATH=""))
        ucs_types = consumer / "encrypted-ucs-types.mts"
        shutil.copy(BINDING / "js/test/installed/encrypted-ucs-types.mts", ucs_types)
        run("node", BINDING / "js/node_modules/typescript/bin/tsc", "--module", "NodeNext", "--strict",
            "--noEmit", "--typeRoots", BINDING / "js/node_modules/@types", "--types", "node", ucs_types,
            cwd=consumer, env=env)
        # The tests of the typed layer, beside the installed files that they import: lifecycle, secrets,
        # cancellation, errors and durable outcomes.
        shutil.copytree(BINDING / "js/test/adaptor", package_dir / "test/adaptor")
        (package_dir.parent / "tests").mkdir()
        shutil.copy(BINDING / "tests/errors.json", package_dir.parent / "tests")
        shutil.copytree(ROOT / "fixtures/as3-deployment", consumer / "fixtures/as3-deployment")
        tests = package_dir / "test/adaptor"
        run("node", "--test", *sorted(tests.glob("*.test.mjs")), cwd=consumer,
            env=dict(env, BIGIP_NATIVE_REQUIRED="1", BIGIP_FIXTURES=str(ROOT / "fixtures"),
                     BIGIP_ARCHIVE_FIXTURES=str(ROOT.parent / "bigip-archive-rs/fixtures")))
        check_error_table("js", "node", tests / "errors.fixture.mjs", env=env)
        for entry in ("async", "sync"):
            check_fault_table(f"js {entry}", "node", tests / "error-matrix.fixture.mjs", entry, env=env)
        entry = (package_dir / "dist/index.mjs").as_uri()
        smoke = f"""import {{ Endpoint }} from {json.dumps(entry)};
const endpoint = Endpoint.parse("/Common/App/[2001:db8::1%0]:any");
if (endpoint.folder.path !== "/Common/App" || endpoint.port !== 0 || endpoint.routeDomain !== 0) {{
  throw new Error("The npm package lost endpoint fields");
}}
"""
        run("node", "--input-type=module", "-", input=smoke, env=env, capture=True)
        for name, fixture, *options in (
            ("profile/timing", "test_rule_timing.py"),
            ("profile/sample_timing", "test_timing_sample.py", "--taxonomy-codes"),
            ("profile/sample_connections", "test_connection_sample.py", "--taxonomy-codes"),
            ("driver/declared", "test_declared.py", "--taxonomy-codes"),
            ("secret/secrets", "test_secrets.py", "--taxonomy-codes"),
            ("secret/write_secret", "test_write_secret.py"),
            ("driver/tmsh_change", "test_tmsh_change.py", "--example"),
            ("transport/driver", "test_driver.py"),
            ("driver/inspect_rest", "test_private_ca.py"),
        ):
            sample = consumer / f"{Path(name).name}.mjs"
            shutil.copy(BINDING / f"js/examples/{name}.mjs", sample)
            run(sys.executable, ROOT / "bindings/tests" / fixture, *options, "--", "node", sample, env=env)


def python_package(package, scratch, env):
    compatibility = ("--compatibility", "linux") if sys.platform == "linux" else ()
    run("maturin", "build", "--release", "--locked", *compatibility,
        "--manifest-path", BINDING / "python/Cargo.toml", "--out", package,
        "--interpreter", sys.executable, env=env)
    venv = scratch / "wheel-test"
    run(sys.executable, "-m", "venv", venv)
    python = venv / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    run(python, "-m", "pip", "--disable-pip-version-check", "install", "--no-deps",
        *package.glob("*.whl"), env=env)
    assert_response(run(python, BINDING / "python/examples/layers.py", request_file(scratch),
                        env=env, capture=True))
    run(python, BINDING / "python/examples/layers.py", "--typed", env=env)
    wheel = next(package.glob("*.whl"))
    if "-cp311-abi3-" not in wheel.name:
        raise RuntimeError(f"The wheel is not for the stable ABI of CPython 3.11: {wheel.name}")
    where = run(python, "-c", "import bigip_control; print(bigip_control.__file__)", env=env, capture=True).strip()
    if not Path(where).resolve().is_relative_to(venv.resolve()):
        raise RuntimeError(f"The tests would use {where} and not the installed wheel")
    check_old_library(Path(where).parents[1], "bigip_control/_abi.py", python, "-c", "import bigip_control", env=env)
    # Lifecycle, secrets, cancellation, errors and durable outcomes. The source package is not on this path.
    run(python, "-m", "unittest", "discover", "-s", BINDING / "python/tests", "-t", BINDING / "python", env=env)
    check_fault_table("python", python, BINDING / "python/tests/driver/error_matrix.py", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py", python,
        BINDING / "python/tests/adaptor/test_tcp_evidence.py", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py", python,
        BINDING / "python/tests/transport/tls_inspection_fixture.py", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py", python,
        BINDING / "python/tests/adaptor/test_tls_listener_fixture.py", env=env)
    run(sys.executable, ROOT / "bindings/tests/test_http_probe.py", python,
        BINDING / "python/tests/transport/http_probe_fixture.py", env=env)

    for program, check, *options in (
        ("examples/driver/declared", "test_declared.py", "--taxonomy-codes"),
        ("tests/secret/write_secret", "test_write_secret.py"),
        ("examples/driver/tmsh_change", "test_tmsh_change.py", "--example"),
        ("examples/driver/inspect_rest", "test_private_ca.py"),
    ):
        run(sys.executable, ROOT / "bindings/tests" / check, *options, "--", python,
            BINDING / f"python/{program}.py", env=env)


def ruby_package(package, scratch, env):
    source = scratch / "gem-source"
    shutil.copytree(BINDING / "ruby", source, ignore=shutil.ignore_patterns("native"))
    ruby_binding.build(C_LIBRARY, source / "lib/bigip/native")
    shutil.copy(ROOT / "LICENSE", source)
    for path in (source / "LICENSE", source / "README.rdoc", *source.rglob("*.rb")):
        path.chmod(0o644)
    run("gem", "build", "--strict", "bigip-control.gemspec", cwd=source, env=dict(env, BIGIP_CONTROL_VERSION=VERSION))
    gem = Path(shutil.move(next(source.glob("*.gem")), package))
    home = scratch / "gem-home"
    run("gem", "install", "--local", "--ignore-dependencies", "--no-document", "--install-dir", home, gem, env=env)
    code = ('require "bigip"; request = JSON.parse(STDIN.read); '
            'puts JSON.generate({version: 1, result: BigIP.invoke(request["operation"], request["input"])})')
    installed = dict(env, GEM_HOME=str(home), GEM_PATH=str(home))
    assert_response(run("ruby", "-e", code, capture=True, input=REQUEST, env=installed))
    run("ruby", BINDING / "ruby/test/model/types_test.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_rule_timing.py", "--", "ruby",
        BINDING / "ruby/examples/profile/timing.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_timing_sample.py", "--taxonomy-codes", "--", "ruby",
        BINDING / "ruby/examples/profile/sample_timing.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_connection_sample.py", "--taxonomy-codes", "--", "ruby",
        source / "examples/profile/sample_connections.rb", env=installed)
    run("ruby", BINDING / "ruby/test/driver/declared_test.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_declared.py", "--taxonomy-codes", "--", "ruby",
        source / "examples/driver/declared.rb", env=installed)
    run("ruby", BINDING / "ruby/test/secret/secrets_test.rb",
        ROOT / "fixtures/estate/checkout-rehearsal.json", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_secrets.py", "--", "ruby",
        source / "examples/secret/secrets.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_write_secret.py", "--", "ruby",
        source / "examples/secret/write_secret.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_tmsh_change.py", "--example", "--", "ruby",
        source / "examples/driver/tmsh_change.rb", env=installed)
    # The tests of the typed layer: lifecycle, secrets, cancellation, errors and durable outcomes.
    check_old_library(home / f"gems/{gem.stem}", "lib/bigip/adaptor/native.rb", "ruby", "-Ilib", "-e",
                      'require "bigip"; BigIP::FixtureDevice.with_pool("/Common/web", [])', env=installed)
    # minitest is a gem of Ruby itself.
    default = run("ruby", "-e", "print Gem.default_dir", env=env, capture=True)
    testing = dict(installed, GEM_PATH=f"{home}{os.pathsep}{default}", BIGIP_FIXTURES=str(ROOT / "fixtures"))
    for test in ("view", "drivers", "transaction", "secret", "wait", "run", "claim", "logs", "certificate_expiry", "tls_rollout"):
        run("ruby", "-w", BINDING / f"ruby/test/adaptor/{test}_test.rb", env=testing)
    run("ruby", "-w", BINDING / "ruby/test/model/kinds_test.rb", env=testing)
    check_error_table("ruby", "ruby", "-w", BINDING / "ruby/test/adaptor/errors_fixture.rb", env=installed)
    check_fault_table("ruby", "ruby", "-w", BINDING / "ruby/test/driver/error_matrix.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_private_ca.py", "--", "ruby",
        source / "examples/driver/inspect_rest.rb", env=installed)
    for ruby in ruby_binding.rubies():
        executable = shutil.which(ruby, path=env["PATH"])
        if executable is None:
            raise RuntimeError(f"Ruby interpreter unavailable: {ruby}")
        # macOS system Ruby needs uname to initialize RubyGems. Clear PATH before loading the SDK fixture.
        system_ruby = sys.platform == "darwin" and executable == "/usr/bin/ruby"
        keep_path = ["--keep-path"] if system_ruby else []
        rrd = BINDING / "ruby/test/adaptor/rrd_archive_test.rb"
        if system_ruby:
            run(executable, "-w", "-e", 'ENV["PATH"] = ""; load ARGV.shift', rrd, env=installed)
        else:
            run(Path(executable).resolve(), "-w", rrd, env=dict(installed, PATH=""))
        run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", "--keep-path", executable, "-w",
            BINDING / "ruby/test/transport/tls_handshake_test.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_http_probe.py", *keep_path, executable, "-w",
            BINDING / "ruby/test/transport/http_probe_test.rb", env=installed)
        interpreter = executable
        run(sys.executable, ROOT / "bindings/tests/test_tcp_sample.py", *keep_path, interpreter, "-w",
            BINDING / "ruby/test/adaptor/tcp_evidence_fixture.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_tls_findings.py", interpreter, "-w",
            BINDING / "ruby/test/adaptor/tls_findings_fixture.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_tls_listener_attribution.py", *keep_path, interpreter, "-w",
            BINDING / "ruby/test/adaptor/tls_listener_fixture.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_tls_inspection.py", *keep_path, interpreter, "-w",
            BINDING / "ruby/test/transport/tls_inspection_fixture.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_tls_handshake.py", *keep_path, "--serving",
            executable, "-w", BINDING / "ruby/test/transport/tls_serving_fixture.rb", env=installed)
        association = BINDING / "ruby/test/adaptor/workload_association_test.rb"
        if system_ruby:
            run(executable, "-w", "-e", 'ENV["PATH"] = ""; load ARGV.shift', association, env=installed)
        else:
            run(Path(executable).resolve(), "-w", association, env=dict(installed, PATH=""))
        run(executable, "-w", "-e", 'ENV["PATH"] = ""; load ARGV.shift',
            BINDING / "ruby/test/adaptor/encrypted_ucs_test.rb", env=installed)
        run(ruby, "-w", BINDING / "ruby/test/transport/driver_test.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_tmsh_change.py", "--", ruby, "-w",
            BINDING / "ruby/test/driver/tmsh_change_test.rb", env=installed)
        run(sys.executable, ROOT / "bindings/tests/test_driver.py", "--", ruby,
            source / "examples/transport/driver.rb", env=installed)
    run(sys.executable, ROOT / "bindings/tests/test_archive_fixture.py", "--", "ruby",
        BINDING / "ruby/test/adaptor/archive_fixture_test.rb", env=installed)
    run("ruby", BINDING / "ruby/test/estate/estate_test.rb",
        ROOT / "fixtures/estate/checkout-rehearsal.json", env=installed)
    run("ruby", BINDING / "ruby/test/estate/connected_preview_test.rb",
        ROOT / "fixtures/estate/checkout-rehearsal.json", ROOT / "fixtures/estate/checkout.scf", env=installed)
    run("ruby", BINDING / "ruby/test/application/application_test.rb",
        ROOT / "fixtures/estate/checkout-two-site-release.json", env=installed)


def tcl_package(package, scratch, env):
    archive = package / f"{NAME}-tcl.tar.gz"
    staged = scratch / "tcl-stage/bigip-binding"
    abi = tcl_binding.build(ROOT, staged, env, release=True)
    shutil.copy(ROOT / "LICENSE", staged)
    pack_tar(archive, [(staged, "bigip-binding")])
    installed = scratch / "tcl-packages"
    installed.mkdir()
    with tarfile.open(archive) as packed:
        packed.extractall(installed, filter="data")
    tcl_binding.test(ROOT, installed, env, abi)


def build_each(names, builders, package):
    """Build each package, also after one fails. A package that fails leaves no file."""
    failed = {}
    for name in names:
        print(f"Packaging {name}", flush=True)
        before = set(package.iterdir())
        try:
            builders[name]()
        except Exception as error:  # noqa: BLE001
            traceback.print_exc()
            failed[name] = str(error)
            for path in set(package.iterdir()) - before:
                shutil.rmtree(path) if path.is_dir() else path.unlink()
    return failed


def bundle(out, strict):
    missing = requirements()
    for name, tools in missing.items():
        if tools:
            print(f"{name}: missing {', '.join(tools)}", file=sys.stderr)
    if strict and (any(missing.values()) or tcl_binding.sdks().keys() != {"86", "90"}):
        raise RuntimeError("The complete bundle requires both Tcl stub SDKs and all package tools")
    available = [name for name, tools in missing.items() if not tools]
    if not available:
        raise RuntimeError("No packages can be built with the available tools")
    # The other crates take their version from the workspace.
    for name in ("python", "wasm"):
        manifest = BINDING / name / "Cargo.toml"
        if tomllib.loads(manifest.read_text())["package"]["version"] != VERSION:
            raise RuntimeError(f"{manifest.relative_to(ROOT)} does not match the SDK version {VERSION}")
    if tomllib.loads((BINDING / "python/pyproject.toml").read_text())["project"]["version"] != VERSION:
        raise RuntimeError("The Python project version does not match the SDK version")
    if json.loads((BINDING / "js/package.json").read_text())["version"] != VERSION:
        raise RuntimeError("The npm package version does not match the SDK version")
    run("bash", ROOT / "tools/sync-bigip-conf-tree-rs.sh")
    env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET))
    triplet = f"{sys.platform}-{platform.machine()}"
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        scratch = Path(work)
        stage = scratch / f"{NAME}-{triplet}"
        package = stage / "packages"
        package.mkdir(parents=True)
        shutil.copy(ROOT / "LICENSE", stage)
        if any(name in available for name in ("c-cpp", "go", "java", "javascript", "kotlin", "ruby", "swift")):
            run("cargo", "build", "--locked", "--release", "-p", "bigip-control-c", env=env)
        builders = {
            "cargo": lambda: cargo_sources(package, scratch, env),
            "c-cpp": lambda: c_package(package, scratch, env),
            "go": lambda: go_package(package, scratch, env),
            "java": lambda: java_package(package, scratch, env),
            "kotlin": lambda: kotlin_package(package, scratch, env),
            "javascript": lambda: npm_package(package, scratch, env),
            "python": lambda: python_package(package, scratch, env),
            "ruby": lambda: ruby_package(package, scratch, env),
            "swift": lambda: swift_package(package, scratch, env),
            "tcl": lambda: tcl_package(package, scratch, env),
            "wasm": lambda: npm_package(package, scratch, env, wasm=True),
        }
        failed = build_each(available, builders, package)
        problem = f"These packages failed: {', '.join(failed)}"
        if failed and (strict or len(failed) == len(available)):
            raise RuntimeError(problem)
        shutil.copy(ROOT / "docs/build-bindings.md", stage / "examples.md")
        (stage / "manifest.json").write_text(json.dumps(
            {"version": VERSION, "platform": triplet,
             "packages": [name for name in available if name not in failed], "failed": failed,
             "skipped": {name: tools for name, tools in missing.items() if tools}}, indent=2) + "\n")
        filename = out / f"{stage.name}.tar.gz"
        pack_tar(filename, [(stage, stage.name)])
        print(filename)
    if failed:
        raise RuntimeError(problem)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tcl-build", type=Path, help="build and test an unpacked native Tcl package")
    parser.add_argument("--swift-package", type=Path,
                        help="package and test Swift using the existing release C archive")
    parser.add_argument("--tcl-shell", action="store_true", help="print the selected Tcl interpreter")
    parser.add_argument("--tools", action="store_true", help="show available builders")
    parser.add_argument("--strict", action="store_true", help="require every builder")
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    parser.add_argument("--version", action="version", version=VERSION)
    args = parser.parse_args()
    if args.tcl_build:
        env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET))
        abi = tcl_binding.build(ROOT, args.tcl_build.resolve(), env)
        tcl_binding.test(ROOT, args.tcl_build.resolve(), env, abi)
        if sys.platform == "linux":
            tcl_binding.test_refused_registration(ROOT, env)
    elif args.swift_package:
        package = args.swift_package.resolve()
        package.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix=".swift-package-", dir=package.parent) as work:
            swift_package(package, Path(work), os.environ.copy())
    elif args.tcl_shell:
        if shell := tcl_shell():
            print(shell)
        else:
            parser.error("No Tcl 8.6–9.1 shell found. Set BIGIP_TCLSH to the interpreter path.")
    elif args.tools:
        for name, missing in requirements().items():
            print(f"{name}: " + (f"missing {', '.join(missing)}" if missing else "ready"))
        print("docs: " + ("ready" if shutil.which("pandoc") else "missing pandoc"))
    else:
        bundle(args.out.resolve(), args.strict)


if __name__ == "__main__":
    main()
