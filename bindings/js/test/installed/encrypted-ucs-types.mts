// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { Device, EncryptedUCSReceipt, EncryptedUCSRequest, UCSStaging } from "bigip-control";
import type { Device as SyncDevice } from "bigip-control/sync";

declare const device: Device;
declare const syncDevice: SyncDevice;
declare const reviewed: EncryptedUCSRequest;
declare const writer: UCSStaging;
declare const syncWriter: UCSStaging<void | undefined>;

const pending: Promise<EncryptedUCSReceipt> = device.downloadEncryptedUCS(reviewed, writer, { maxBytes: 27 });
const complete: EncryptedUCSReceipt = syncDevice.downloadEncryptedUCS(reviewed, syncWriter, { maxBytes: 27n });
const size: bigint = complete.size;
// @ts-expect-error Sync downloads cannot await a staging writer.
syncDevice.downloadEncryptedUCS(reviewed, writer, { maxBytes: 27 });
void [pending, size];
