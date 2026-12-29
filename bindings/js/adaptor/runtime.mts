// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The versions of Node.js that the binding refuses. The package does not export this module.

const ADVISORY = "https://nodejs.org/en/blog/vulnerability/december-2026-json-parse-vulnerability";

/** True if `JSON.parse` of this Node.js can corrupt memory on malformed input (CVE-2026-143945). */
export function hasUnsafeParser(version: string): boolean {
  const alpha = /^27\.0\.0-alpha\.0\.(\d+)\./.exec(version);
  if (alpha) return Number(alpha[1]) < 4;
  const [major = 0, minor = 0, patch = 0] = version.split(".").map(part => Number.parseInt(part, 10));
  return major === 26 && (minor < 15 || (minor === 15 && patch < 1));
}

/** Refuses an unsafe Node.js. `RestResponse.json()` and the program can parse text from a device. */
export function checkRuntime(version = process.versions.node): void {
  if (hasUnsafeParser(version)) {
    throw new Error(`bigip-control refuses Node.js ${version}: its JSON.parse has CVE-2026-143945. `
      + `Use 26.15.1 or later, or 22 or 24. See ${ADVISORY}`);
  }
}
