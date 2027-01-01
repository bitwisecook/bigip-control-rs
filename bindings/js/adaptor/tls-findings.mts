// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { native, unwrap } from "./call.mjs";
import { argumentError } from "./errors.mjs";
import type { ViewHandle } from "./host.mjs";
import { copyCertificateFindings, copySslProfileFindings } from "./tls-findings-types.mjs";
import type { CertificateFindings, SslProfileFinding } from "./tls-findings-types.mjs";
import { nativeView, View } from "./view.mjs";

function loaded(view: View): ViewHandle {
  const handle = view instanceof View ? nativeView(view) : null;
  if (handle === null) throw argumentError("expected a loaded native view for configured TLS findings");
  return handle;
}

/** Copies configured certificates and unread files without I/O. Use the view for coverage. */
export function certificateFindings(view: View): CertificateFindings {
  return copyCertificateFindings(unwrap(native().viewCertificateFindings(loaded(view))),
    ({ expires: [seconds, nanoseconds] }) => seconds * 1_000_000_000n + BigInt(nanoseconds));
}

/** Resolves SSL settings without I/O. Include parent profiles and custom cipher groups and rules. */
export function sslProfileFindings(view: View): readonly SslProfileFinding[] {
  return copySslProfileFindings(unwrap(native().viewSslProfileFindings(loaded(view))));
}
