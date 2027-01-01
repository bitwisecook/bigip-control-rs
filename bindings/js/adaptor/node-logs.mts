// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "./call.mjs";
import { bindLogReader } from "./logs.mjs";
import type { LogOrigin, LogReader } from "./logs.mjs";

/** Open an in-process reader for bytes from one provisioned BIG-IP log. */
export function openLogReader(origin: LogOrigin): LogReader {
  return bindLogReader(origin, ({ source, authority, member, version, build }) => {
    const module = native();
    const reader = unwrap(module.logOpen(source === "audit" ? 1 : 2, authority, member, version, build));
    return {
      push: (bytes, receivedAtMs) => unwrap(module.logPush(reader, bytes, receivedAtMs)),
      interrupted: receivedAtMs => unwrap(module.logInterrupted(reader, receivedAtMs)),
      close: () => module.close(reader),
    };
  });
}
