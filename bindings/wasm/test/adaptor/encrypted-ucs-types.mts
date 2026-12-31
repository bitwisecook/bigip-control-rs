// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import { importEncryptedUCSReceipt, readHostedEncryptedUCS } from "./browser.mjs";
import type { EncryptedUCSReview, HostedEncryptedUCSReader, HostedEncryptedUCSReceipt } from "./browser.mjs";

declare const review: EncryptedUCSReview;
declare const receipt: HostedEncryptedUCSReceipt;
declare const read: HostedEncryptedUCSReader;

const local: bigint = importEncryptedUCSReceipt(review, receipt).size;
const remote: Promise<bigint> = readHostedEncryptedUCS(review, read).then(evidence => evidence.size);
// @ts-expect-error The native bigint goes over the host boundary as canonical decimal text.
importEncryptedUCSReceipt(review, { ...receipt, receipt: { ...receipt.receipt, size: 27n } });
void [local, remote];
