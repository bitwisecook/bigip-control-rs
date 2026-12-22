// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { DeclaredFailure } from "./driver/index.mjs";

/** The library rejected an operation. A reply that is not valid is an ordinary Error. */
export class BindingError extends Error {
  /** The namespaced code of the taxonomy, such as `bigip.read.failed`. */
  readonly code: string;
  /** Fields of the error, or null. Only the operations on declared applications give them. */
  readonly detail: DeclaredFailure | null;
  /** The whole error as the library gave it, with the code and the class of the taxonomy, or null. */
  readonly record: Record<string, unknown> | null;
  constructor(
    code: string, message: string, detail?: DeclaredFailure | null,
    options?: { cause?: unknown; record?: Record<string, unknown> },
  );
}
