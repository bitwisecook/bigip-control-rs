// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Writes dist: the compiled source, and the generated model as it is.

import { execFileSync } from "node:child_process";
import { constants, copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const root = import.meta.dirname;
const dist = join(root, "dist");
const compiler = join(dirname(createRequire(import.meta.url).resolve("typescript/package.json")), "bin/tsc");
rmSync(dist, { recursive: true, force: true });
execFileSync(process.execPath, [compiler, "--project", root], { stdio: "inherit" });
const model = join(root, "model");
for (const path of readdirSync(model, { recursive: true }).filter(path => /\.(mjs|d\.mts)$/.test(path))) {
  mkdirSync(dirname(join(dist, "model", path)), { recursive: true });
  copyFileSync(join(model, path), join(dist, "model", path), constants.COPYFILE_EXCL);
}
