// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Writes dist: the compiled source, and the generated model as it is.

import { execFileSync } from "node:child_process";
import { cpSync, rmSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const root = import.meta.dirname;
const dist = join(root, "dist");
const compiler = join(dirname(createRequire(import.meta.url).resolve("typescript/package.json")), "bin/tsc");
rmSync(dist, { recursive: true, force: true });
execFileSync(process.execPath, [compiler, "--project", root], { stdio: "inherit" });
cpSync(join(root, "model"), join(dist, "model"), {
  recursive: true, filter: path => statSync(path).isDirectory() || /\.(mjs|d\.mts)$/.test(path),
});
