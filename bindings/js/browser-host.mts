// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/** Wait for an explicit host callback and stop accepting its answer on abort. */
export async function readFromHost<T>(read: () => PromiseLike<T>, signal?: AbortSignal): Promise<T> {
  signal?.throwIfAborted();
  const work = Promise.resolve().then(() => {
    signal?.throwIfAborted();
    return read();
  });
  if (!signal) return work;
  let cancel: () => void;
  const aborted = new Promise<never>((_, reject) => {
    cancel = () => reject(signal.reason);
    signal.addEventListener("abort", cancel, { once: true });
  });
  try {
    const result = await Promise.race([work, aborted]);
    signal.throwIfAborted();
    return result;
  } finally {
    signal.removeEventListener("abort", cancel!);
  }
}
