// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { certificateFindings, sslProfileFindings, type CertificateFindings, type SslProfileFinding, type View } from "bigip-control";
import * as blocking from "bigip-control/sync";

declare const view: View;

const reports: readonly CertificateFindings[] = [
  certificateFindings(view), blocking.certificateFindings(view),
];
const profiles: readonly (readonly SslProfileFinding[])[] = [
  sslProfileFindings(view), blocking.sslProfileFindings(view),
];

const expiry: bigint = reports[0]!.certificates[0]!.expiresUnixNs;
const groups: readonly string[] | null = profiles[0]![0]!.postQuantumGroups;
// @ts-expect-error The native snapshot projection owns immutable profile rows.
profiles[0]![0]!.side = "serverside";
void [expiry, groups];
