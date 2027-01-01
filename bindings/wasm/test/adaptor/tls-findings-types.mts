// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { NativeProjectedSnapshot, NativeView } from "bigip-control-wasm";
import { certificateFindings, sslProfileFindings, type CertificateFindings, type SslProfileFinding } from "bigip-control-wasm/browser";

declare const view: NativeView;
declare const projected: NativeProjectedSnapshot;

const reports: readonly CertificateFindings[] = [certificateFindings(view), certificateFindings(projected)];
const profiles: readonly (readonly SslProfileFinding[])[] = [sslProfileFindings(view), sslProfileFindings(projected)];

const expiry: bigint = reports[0]!.certificates[0]!.expiresUnixNs;
const groups: readonly string[] | null = profiles[0]![0]!.postQuantumGroups;
// @ts-expect-error The portable snapshot projection owns immutable profile rows.
profiles[0]![0]!.side = "serverside";
void [expiry, groups];
