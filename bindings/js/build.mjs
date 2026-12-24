// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Writes dist: the compiled source, and the generated model and documents as they are.

import { execFileSync } from "node:child_process";
import { constants, copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const root = import.meta.dirname;
const dist = join(root, "dist");
const compiler = join(dirname(createRequire(import.meta.url).resolve("typescript/package.json")), "bin/tsc");
rmSync(dist, { recursive: true, force: true });
execFileSync(process.execPath, [compiler, "--project", root], { stdio: "inherit" });
for (const folder of ["model", "document"]) {
  for (const path of readdirSync(join(root, folder), { recursive: true }).filter(path => /\.(mjs|d\.mts)$/.test(path))) {
    mkdirSync(dirname(join(dist, folder, path)), { recursive: true });
    copyFileSync(join(root, folder, path), join(dist, folder, path), constants.COPYFILE_EXCL);
  }
}
