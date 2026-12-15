#!/usr/bin/env python3
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Build the management bridge and installable wrapper packages."""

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
import zipfile

import java_wrapper
import tcl_wrapper

ROOT = Path(__file__).resolve().parents[2]
WRAPPER = ROOT / "wrapper"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
NAME = f"bigip-control-{VERSION}"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
GO_MODULE = (WRAPPER / "go/go.mod").read_text().split()[1]

REQUIREMENTS = {
    "cargo": ("git", "cargo"),
    "c-cpp": ("cargo", "cc", "ar", "c++"),
    "go": ("cargo", "go"),
    "java": ("cargo", "cc", "javac", "jar", "java"),
    "javascript": ("cargo", "node", "npm"),
    "python": ("cargo", "maturin"),
    "ruby": ("cargo", "gem", "ruby"),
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


def tcl_shell():
    return next((shell for shell, _ in tcl_wrapper.shells()), None)


def requirements():
    result = {
        name: [tool for tool in tools if not shutil.which(tool)]
        for name, tools in REQUIREMENTS.items()
    }
    configs = tcl_wrapper.sdks()
    if not any(family in configs and tcl_wrapper.has_tcllib(shell)
               for shell, family in tcl_wrapper.shells()):
        result["tcl"].append("a Tcl 8.6 or 9.0 SDK and runtime with Tcllib")
    if not result["go"]:
        version = subprocess.run(["go", "version"], capture_output=True, text=True, check=False)
        release = re.match(r"go version go(\d+)\.(\d+)", version.stdout)
        if not release or tuple(map(int, release.groups())) < (1, 22):
            result["go"].append("Go 1.22+ toolchain")
    if platform.system() not in ("Linux", "Darwin"):
        for name in result.keys() - {"cargo", "python", "wasm"}:
            result[name].append("Linux or macOS bridge host")
    if not result["wasm"]:
        targets = run("rustup", "target", "list", "--installed", capture=True)
        if "wasm32-unknown-unknown" not in targets.splitlines():
            result["wasm"].append("wasm32-unknown-unknown Rust target")
        lock = tomllib.loads((WRAPPER / "wasm/Cargo.lock").read_text())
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


def cargo_sources(package, scratch):
    conf = ROOT.parent / "bigip-conf-rs"
    tree = ROOT.parent / "bigip-conf-tree-rs"
    snapshots = {
        conf: (ROOT / "bigip-conf-rs.rev").read_text().strip(),
        tree: (conf / "bigip-conf-tree-rs.rev").read_text().strip(),
    }
    # Keep the original sibling layout so Cargo resolves the locked path dependencies.
    source = scratch / "cargo-source"
    source.mkdir()
    for path in run("git", "ls-files", "-z", capture=True).split("\0"):
        tracked = ROOT / path
        if not path or not tracked.is_file():
            continue
        dest = source / "bigip-control-rs" / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(tracked, dest, follow_symlinks=False)
    for repo, revision in snapshots.items():
        name = repo.name
        archive = scratch / f"{name}.tar"
        run("git", "archive", f"--prefix={name}/", "-o", archive, revision, cwd=repo)
        with tarfile.open(archive) as snapshot:
            snapshot.extractall(source, filter="data")
        archive.unlink()
    pack_tar(package / f"{NAME}-cargo.tar.gz", [(source, NAME)])


def c_package(package, scratch, env):
    native = scratch / "c-sdk"
    (native / "include/c").mkdir(parents=True)
    (native / "include/cpp").mkdir()
    (native / "lib").mkdir()
    shutil.copy(WRAPPER / "c/bigip.h", native / "include/c")
    shutil.copy(WRAPPER / "cpp/bigip.hpp", native / "include/cpp")
    shutil.copy(WRAPPER / "cpp/archive.hpp", native / "include/cpp")
    shutil.copy(WRAPPER / "cpp/application.hpp", native / "include/cpp")
    shutil.copy(WRAPPER / "cpp/estate.hpp", native / "include/cpp")
    shutil.copy(WRAPPER / "cpp/profile.hpp", native / "include/cpp")
    shutil.copy(ROOT / "LICENSE", native)
    obj = scratch / "bigip.o"
    library = native / "lib/libbigip-control.a"
    run("cc", "-std=c11", "-O2", "-fPIC", "-c", WRAPPER / "c/bigip.c", "-o", obj)
    shutil.copyfile(TARGET / "release/libbigip_control_c.a", library)
    run("ar", "rcs", library, obj)
    examples = native / "include/examples"
    examples.mkdir()
    binary = scratch / "c-sdk-smoke"
    for compiler, source in (("cc", "c_layers.c"), ("c++", "cpp_layers.cpp")):
        shutil.copy(WRAPPER / "examples" / source, examples)
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            examples / source, library, "-o", binary)
        assert_response(run(binary, request_file(scratch), capture=True, env=env))
    for compiler, source, expected in (
        ("cc", "c_endpoint.c", "2001:db8::1 domain=0 port=0 folder=/Common/apps"),
        ("c++", "cpp_endpoint.cpp", "IPv6, 16 bytes domain=0 port=0 folder=/Common/apps"),
    ):
        shutil.copy(WRAPPER / "examples" / source, examples)
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", examples / source, library, "-lpthread", "-ldl", "-lm", "-o", binary)
        assert run(binary, capture=True, env=env).strip() == expected
    for compiler, source in (("cc", "c_archive.c"), ("c++", "cpp_archive.cpp")):
        shutil.copy(WRAPPER / "examples" / source, examples)
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", examples / source, library, "-lpthread", "-ldl", "-lm", "-o", binary)
        run(sys.executable, ROOT / "scripts/dev/test_archive_fixture.py", "--", binary, env=env)
    for compiler, source in (("cc", "c_tmsh.c"), ("c++", "cpp_tmsh.cpp"),
                             ("cc", "c_rest.c"), ("c++", "cpp_rest.cpp")):
        shutil.copy(WRAPPER / "examples" / source, examples)
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", examples / source, library, "-lpthread", "-ldl", "-lm", "-o", binary)
    for compiler, source, check, *options in (
        ("cc", "c_estate.c", "test_native_estate.py"),
        ("cc", "c_estate_readers.c", "test_estate_readers.py"),
        ("c++", "cpp_estate.cpp", "test_native_estate.py"),
        ("c++", "cpp_estate_readers.cpp", "test_estate_readers.py"),
        ("cc", "c_rollout.c", "test_native_rollout.py"),
        ("c++", "cpp_rollout.cpp", "test_native_rollout.py"),
        ("cc", "c_rest_target.c", "test_rest_target.py"),
        ("c++", "cpp_rest_target.cpp", "test_rest_target.py"),
        ("cc", "c_rule_timing.c", "test_rule_timing.py"),
        ("cc", "c_sample_timing.c", "test_timing_sample.py", "--check-codes"),
        ("c++", "cpp_rule_timing.cpp", "test_rule_timing.py"),
        ("c++", "cpp_sample_timing.cpp", "test_timing_sample.py", "--check-codes"),
        ("cc", "c_sample_connections.c", "test_connection_sample.py", "--check-codes"),
        ("c++", "cpp_sample_connections.cpp", "test_connection_sample.py", "--check-codes"),
    ):
        shutil.copy(WRAPPER / "examples" / source, examples)
        run(compiler, "-std=c11" if compiler == "cc" else "-std=c++17",
            "-I", native / "include", examples / source, library, "-lpthread", "-ldl", "-lm", "-o", binary)
        run(sys.executable, ROOT / "scripts/dev" / check, *options, "--", binary, env=env)
    binary.unlink()
    shutil.rmtree(examples)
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
    shutil.copy(WRAPPER / "go/go.mod", versions / f"{version}.mod")
    timestamp = run("git", "show", "-s", "--format=%cI", "HEAD", capture=True).strip()
    (versions / f"{version}.info").write_text(json.dumps({"Version": version, "Time": timestamp}))
    (versions / "list").write_text(f"{version}\n")
    with zipfile.ZipFile(versions / f"{version}.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        prefix = f"{GO_MODULE}@{version}"
        for path in sorted((WRAPPER / "go").glob("*")):
            if path.is_file():
                archive.write(path, f"{prefix}/{path.name}")
        archive.write(ROOT / "LICENSE", f"{prefix}/LICENSE")
    consumer = scratch / "go-consumer"
    consumer.mkdir()
    shutil.copy(WRAPPER / "examples/go/main.go", consumer)
    (consumer / "go.mod").write_text(f"module smoke\ngo 1.22\nrequire {GO_MODULE} {version}\n")
    go_env = dict(env, GOPROXY=proxy.as_uri(), GOSUMDB="off",
                  GOMODCACHE=str(scratch / "go-cache"), GOCACHE=str(scratch / "go-build-cache"))
    run("go", "test", "./...", cwd=WRAPPER / "go",
        env=dict(go_env, BIGIP_TEST_BRIDGE=shutil.which("bigip-control-bridge", path=env["PATH"])))
    run("go", "mod", "download", GO_MODULE, cwd=consumer, env=go_env)
    assert_response(run("go", "run", ".", request_file(scratch), cwd=consumer, env=go_env, capture=True))
    pack_tar(package / f"{NAME}-go-proxy.tar.gz", [(proxy, "go-proxy")])


def java_package(package, scratch, env):
    classes = scratch / "classes"
    jar = package / f"{NAME}.jar"
    library = java_wrapper.build(classes, scratch / "jni", TARGET / "release/libbigip_control_c.a")
    shutil.copy(library, package)
    shutil.copy(ROOT / "LICENSE", classes)
    run("jar", "--create", "--file", jar, "-C", classes, ".")
    example = scratch / "java-example"
    example.mkdir()
    run("javac", "-cp", jar, "-d", example, WRAPPER / "examples/BigipLayers.java")
    assert_response(run("java", "-cp", f"{jar}{os.pathsep}{example}",
                        "BigipLayers", request_file(scratch), env=env, capture=True))
    output = run("java", "--enable-native-access=ALL-UNNAMED", f"-Djava.library.path={package}", "-cp", jar,
                 WRAPPER / "examples/BigipEndpoint.java", env=env, capture=True)
    assert "IP address, 16 bytes" in output and "Port 0 (any)" in output
    run("javac", "--release", "17", "-encoding", "UTF-8", "-cp", jar, "-d", example,
        WRAPPER / "examples/BigipArchive.java", WRAPPER / "java/test/ArchiveTest.java",
        WRAPPER / "examples/BigipRollout.java", WRAPPER / "java/test/RolloutTest.java",
        WRAPPER / "examples/BigipEstate.java", WRAPPER / "java/test/EstateTest.java",
        WRAPPER / "examples/BigipEstateReaders.java",
        WRAPPER / "examples/BigipTmsh.java", WRAPPER / "examples/BigipRest.java",
        WRAPPER / "examples/BigipRestTarget.java", WRAPPER / "examples/BigipRuleTiming.java",
        WRAPPER / "examples/BigipSampleTiming.java", WRAPPER / "examples/BigipSampleConnections.java")
    run(sys.executable, ROOT / "scripts/dev/test_archive_fixture.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "ArchiveTest", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "RolloutTest",
        ROOT / "docs/design/f5/examples/checkout-two-site-release.json", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_native_rollout.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipRollout", env=env)
    run("java", "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "EstateTest",
        ROOT / "docs/design/f5/examples/checkout-rehearsal.json", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_native_estate.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipEstate", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_estate_readers.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipEstateReaders", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_rest_target.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipRestTarget", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_rule_timing.py", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipRuleTiming", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_timing_sample.py", "--check-codes", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipSampleTiming", env=env)
    run(sys.executable, ROOT / "scripts/dev/test_connection_sample.py", "--check-codes", "--", "java",
        "--enable-native-access=ALL-UNNAMED", "-Xcheck:jni", "-ea", f"-Djava.library.path={package}",
        "-cp", f"{jar}{os.pathsep}{example}", "BigipSampleConnections", env=env)



def npm_package(package, scratch, env, wasm=False):
    stage = scratch / ("npm-wasm" if wasm else "npm-js")
    stage.mkdir()
    shutil.copy(ROOT / "LICENSE", stage)
    if wasm:
        wasm_env = dict(env)
        wasm_env.setdefault("CC_wasm32_unknown_unknown", "clang")
        run("cargo", "build", "--release", "--locked", "--target", "wasm32-unknown-unknown",
            "--manifest-path", WRAPPER / "wasm/Cargo.toml", env=wasm_env)
        module = TARGET / "wasm32-unknown-unknown/release/tcl_bigip_bindings_wasm.wasm"
        run("wasm-bindgen", module, "--target", "web", "--out-name", "index", "--out-dir", stage)
        manifest = {"name": "@tcl-lsp/bigip-wasm", "version": VERSION, "type": "module",
                    "exports": {
                        ".": {"types": "./index.d.ts", "default": "./index.js"},
                        "./browser": {"types": "./browser.d.mts", "default": "./browser.mjs"},
                    }, "license": "MIT"}
        (stage / "package.json").write_text(json.dumps(manifest))
        for name in ("browser.mjs", "browser.d.mts", "management.mjs", "management.d.mts", "index.d.mts"):
            shutil.copy(WRAPPER / "js" / name, stage)
        shutil.copy(WRAPPER / "wasm/README.md", stage)
    else:
        for name in ("package.json", "index.mjs", "index.d.mts", "management.mjs", "management.d.mts", "README.md"):
            shutil.copy(WRAPPER / "js" / name, stage)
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
import {{ createBrowserClient }} from {json.dumps(browser)};
initSync({{ module: readFileSync({module}) }});
const client = createBrowserClient(invoke);
const policy = client.monitorPolicy("min 1 of {{ /Common/Checkout/tcp /Common/https }}");
if (policy.mode !== "at_least" || policy.minimum !== 1 || policy.monitors[0].folder.path !== "/Common/Checkout") {{
  throw new Error("The packaged browser shim lost monitor policy fields");
}}
const endpoint = client.endpoint("/Common/App/[2001:db8::1%0]:any");
if (endpoint.routeDomain !== 0 || endpoint.port !== 0 || endpoint.folder.path !== "/Common/App") {{
  throw new Error("The packaged browser shim lost endpoint fields");
}}
console.log(invoke({json.dumps(REQUEST)}));"""
        assert_response(run("node", "--input-type=module", "-", input=smoke, env=env, capture=True))
        archive_example = installed / "package/archive-example.mjs"
        shutil.copy(WRAPPER / "examples/wasm/archive.mjs", archive_example)
        run(sys.executable, ROOT / "scripts/dev/test_archive_fixture.py", "--", "node",
            WRAPPER / "wasm/test/archive.mjs", entry, browser, archive_example.as_uri(), env=env)
        estate_example = installed / "package/estate-example.mjs"
        shutil.copy(WRAPPER / "examples/wasm/estate.mjs", estate_example)
        estate_test = (WRAPPER / "wasm/test/estate.mjs", entry, browser, estate_example.as_uri(),
                       ROOT / "docs/design/f5/examples/checkout-rehearsal.json",
                       ROOT / "docs/design/f5/examples/checkout-two-site-release.json")
        run("node", *estate_test, env=env)
        if minimum := env.get("BIGIP_WASM_MIN_NODE"):
            run(minimum, *estate_test, env=env)
        run("node", WRAPPER / "wasm/test/rest-target.mjs", entry, browser,
            ROOT / "rust/tcl-bigip-rest/data/v21-routes.json", env=env)
        run(sys.executable, ROOT / "scripts/dev/test_rule_timing.py", "--", "node",
            WRAPPER / "wasm/test/timing.mjs", entry, browser, env=env)
    else:
        example = installed / "example.mjs"
        text = (WRAPPER / "examples/node_layers.mjs").read_text()
        example.write_text(text.replace("../js/index.mjs", "./package/index.mjs"))
        assert_response(run("node", example, request_file(scratch), env=env, capture=True))
        for declaration in ("index.d.mts", "management.d.mts"):
            if not (installed / "package" / declaration).is_file():
                raise RuntimeError(f"The npm package is missing {declaration}")
        entry = (installed / "package/index.mjs").as_uri()
        smoke = f"""import {{ createClient }} from {json.dumps(entry)};
const endpoint = createClient().endpoint("/Common/App/[2001:db8::1%0]:any");
if (endpoint.folder.path !== "/Common/App" || endpoint.port !== 0 || endpoint.routeDomain !== 0) {{
  throw new Error("The packaged management client lost endpoint fields");
}}
"""
        run("node", "--input-type=module", "-", input=smoke, env=env, capture=True)
        for name, fixture, *options in (
            ("timing", "test_rule_timing.py"),
            ("sample_timing", "test_timing_sample.py", "--check-codes"),
            ("sample_connections", "test_connection_sample.py", "--check-codes"),
        ):
            sample = installed / f"{name}.mjs"
            text = (WRAPPER / f"examples/javascript_{name}.mjs").read_text()
            sample.write_text(text.replace("../js/index.mjs", "./package/index.mjs"))
            run(sys.executable, ROOT / "scripts/dev" / fixture, *options, "--", "node", sample, env=env)


def python_package(package, scratch, env):
    compatibility = ("--compatibility", "linux") if sys.platform == "linux" else ()
    run("maturin", "build", "--release", "--locked", *compatibility,
        "--manifest-path", WRAPPER / "python/Cargo.toml", "--out", package,
        "--interpreter", sys.executable, env=env)
    venv = scratch / "wheel-test"
    run(sys.executable, "-m", "venv", venv)
    python = venv / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    run(python, "-m", "pip", "--disable-pip-version-check", "install", "--no-deps",
        *package.glob("*.whl"), env=env)
    assert_response(run(python, WRAPPER / "examples/python_layers.py", request_file(scratch),
                        env=env, capture=True))
    run(python, WRAPPER / "examples/python_layers.py", "--typed", env=env)


def ruby_package(package, scratch, env):
    source = scratch / "gem-source"
    shutil.copytree(WRAPPER / "ruby", source)
    shutil.copy(ROOT / "LICENSE", source)
    shutil.copy(WRAPPER / "examples/ruby_sample_connections.rb", source)
    for path in (source / "LICENSE", source / "README.rdoc", *source.rglob("*.rb")):
        path.chmod(0o644)
    gem = package / f"bigip-control-{VERSION}.gem"
    run("gem", "build", "--strict", "bigip-control.gemspec", "--output", gem, cwd=source,
        env=dict(env, BIGIP_CONTROL_VERSION=VERSION))
    home = scratch / "gem-home"
    run("gem", "install", "--local", "--ignore-dependencies", "--no-document", "--install-dir", home, gem, env=env)
    code = ('require "bigip"; request = JSON.parse(STDIN.read); '
            'puts JSON.generate({version: 1, result: BigIP::Client.new.invoke(request["operation"], request["input"])})')
    installed = dict(env, GEM_HOME=str(home), GEM_PATH=str(home))
    assert_response(run("ruby", "-e", code, capture=True, input=REQUEST, env=installed))
    run("ruby", WRAPPER / "ruby/test/types_test.rb", env=installed)
    run(sys.executable, ROOT / "scripts/dev/test_rule_timing.py", "--", "ruby",
        WRAPPER / "examples/ruby_timing.rb", env=installed)
    run(sys.executable, ROOT / "scripts/dev/test_timing_sample.py", "--check-codes", "--", "ruby",
        WRAPPER / "examples/ruby_sample_timing.rb", env=installed)
    run(sys.executable, ROOT / "scripts/dev/test_connection_sample.py", "--check-codes", "--", "ruby",
        source / "ruby_sample_connections.rb", env=installed)
    run(sys.executable, ROOT / "scripts/dev/test_archive_fixture.py", "--", "ruby",
        WRAPPER / "ruby/test/archive_fixture_test.rb", env=installed)
    run("ruby", WRAPPER / "ruby/test/estate_test.rb",
        ROOT / "docs/design/f5/examples/checkout-rehearsal.json", env=installed)
    run("ruby", WRAPPER / "ruby/test/application_test.rb",
        ROOT / "docs/design/f5/examples/checkout-two-site-release.json", env=installed)


def tcl_package(package, scratch, env):
    archive = package / f"{NAME}-tcl.tar.gz"
    staged = scratch / "tcl-stage/bigip-binding"
    abi = tcl_wrapper.build(ROOT, staged, env, release=True)
    shutil.copy(ROOT / "LICENSE", staged)
    pack_tar(archive, [(staged, "bigip-binding")])
    installed = scratch / "tcl-packages"
    installed.mkdir()
    with tarfile.open(archive) as packed:
        packed.extractall(installed, filter="data")
    tcl_wrapper.test(ROOT, installed, env, abi)


def bundle(out, strict):
    missing = requirements()
    for name, tools in missing.items():
        if tools:
            print(f"{name}: missing {', '.join(tools)}", file=sys.stderr)
    if strict and (any(missing.values()) or tcl_wrapper.sdks().keys() != {"86", "90"}):
        raise RuntimeError("The complete bundle requires both Tcl stub SDKs and all package tools")
    available = [name for name, tools in missing.items() if not tools]
    if not available:
        raise RuntimeError("No packages can be built with the available tools")
    for name in ("bridge", "python", "wasm"):
        manifest = WRAPPER / name / "Cargo.toml"
        if tomllib.loads(manifest.read_text())["package"]["version"] != VERSION:
            raise RuntimeError(f"{manifest.relative_to(ROOT)} does not match the SDK version {VERSION}")
    if tomllib.loads((WRAPPER / "python/pyproject.toml").read_text())["project"]["version"] != VERSION:
        raise RuntimeError("The Python project version does not match the SDK version")
    if json.loads((WRAPPER / "js/package.json").read_text())["version"] != VERSION:
        raise RuntimeError("The npm package version does not match the SDK version")
    run("bash", ROOT / "scripts/dev/sync-bigip-conf-rs.sh")
    env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET))
    triplet = f"{sys.platform}-{platform.machine()}"
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        scratch = Path(work)
        stage = scratch / f"{NAME}-{triplet}"
        package = stage / "packages"
        package.mkdir(parents=True)
        shutil.copy(ROOT / "LICENSE", stage)
        if any(name in available for name in ("c-cpp", "go", "java", "javascript", "ruby")):
            run("cargo", "build", "--locked", "--release", "-p", "bigip-control-bridge", env=env)
            binary = stage / "bin"
            binary.mkdir()
            shutil.copy2(TARGET / "release/bigip-control-bridge", binary)
            env["PATH"] = str(binary) + os.pathsep + env["PATH"]
        if any(name in available for name in ("c-cpp", "java")):
            run("cargo", "build", "--locked", "--release", "-p", "bigip-control-c", env=env)
        builders = {
            "cargo": lambda: cargo_sources(package, scratch),
            "c-cpp": lambda: c_package(package, scratch, env),
            "go": lambda: go_package(package, scratch, env),
            "java": lambda: java_package(package, scratch, env),
            "javascript": lambda: npm_package(package, scratch, env),
            "python": lambda: python_package(package, scratch, env),
            "ruby": lambda: ruby_package(package, scratch, env),
            "tcl": lambda: tcl_package(package, scratch, env),
            "wasm": lambda: npm_package(package, scratch, env, wasm=True),
        }
        for name in available:
            print(f"Packaging {name}", flush=True)
            builders[name]()
        shutil.copy(ROOT / "docs/build-wrappers.md", stage / "README.md")
        (stage / "manifest.json").write_text(json.dumps(
            {"version": VERSION, "platform": triplet, "packages": available,
             "skipped": {name: tools for name, tools in missing.items() if tools}}, indent=2) + "\n")
        filename = out / f"{stage.name}.tar.gz"
        pack_tar(filename, [(stage, stage.name)])
        print(filename)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tcl-build", type=Path, help="build and test an unpacked native Tcl package")
    parser.add_argument("--tcl-shell", action="store_true", help="print the selected Tcl interpreter")
    parser.add_argument("--tools", action="store_true", help="show available builders")
    parser.add_argument("--strict", action="store_true", help="require every builder")
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    parser.add_argument("--version", action="version", version=VERSION)
    args = parser.parse_args()
    if args.tcl_build:
        env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET))
        abi = tcl_wrapper.build(ROOT, args.tcl_build.resolve(), env)
        tcl_wrapper.test(ROOT, args.tcl_build.resolve(), env, abi)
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
