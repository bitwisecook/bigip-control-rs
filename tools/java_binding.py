# SPDX-License-Identifier: MIT

"""Build the Java 21 classes and the platform's JNI library."""

import argparse
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
BINDING = ROOT / "bindings/java"


def build(classes, native, library):
    classes.mkdir(parents=True, exist_ok=True)
    native.mkdir(parents=True, exist_ok=True)
    javac = Path(shutil.which("javac")).resolve()
    platform = "darwin" if sys.platform == "darwin" else "linux"
    if platform == "darwin" and not (javac.parents[1] / "include/jni.h").exists():
        jdk = Path(subprocess.check_output(["/usr/libexec/java_home"], text=True).strip())
    else:
        jdk = javac.parents[1]
    sources = sorted((BINDING / "src").rglob("*.java"))
    subprocess.run([javac, "--release", "21", "-h", native, "-d", classes, *sources], check=True)
    if platform == "darwin":
        flags = ["-dynamiclib", "-Wl,-dead_strip"]
        for header in sorted(native.glob("io_github_bitwisecook_bigip_*_Native.h")):
            flags.extend(f"-Wl,-exported_symbol,_{name}" for name in
                         re.findall(r"\b(Java_\w+)\s*\(", header.read_text()))
    else:
        flags = ["-shared", "-Wl,--exclude-libs,ALL", "-Wl,--gc-sections"]
    extension = "dylib" if platform == "darwin" else "so"
    output = native / f"libbigip_control_jni.{extension}"
    subprocess.run([
        os.environ.get("CC", "cc"), "-std=c11", "-Wall", "-Wextra", "-Werror", "-fPIC",
        *flags, "-I", jdk / "include", "-I", jdk / "include" / platform, "-I", native,
        *sorted((BINDING / "native").glob("*.c")), library, "-lpthread", "-ldl", "-lm",
        "-o", output,
    ], check=True)
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("classes", type=Path)
    parser.add_argument("native", type=Path)
    parser.add_argument("library", type=Path)
    args = parser.parse_args()
    build(args.classes, args.native, args.library)
