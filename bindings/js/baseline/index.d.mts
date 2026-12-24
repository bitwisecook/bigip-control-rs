// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The setup of a device. Each draft has a request ID of the program, because a change of a device can end the session
// that sent it.

import type { WaitOptions } from "../adaptor/run.mjs";
import type { Draft, RequestIdentity } from "../adaptor/transaction.mjs";
import type { SecretToken } from "../secret/index.mjs";

interface ReadinessFlags {
  /** The words of the device, or null if it gave none. */
  readonly mcpPhase: string | null;
  readonly config: boolean | null;
  /** True if the device can process licence commands. It is also true without a licence. */
  readonly license: boolean | null;
  readonly provision: boolean | null;
}

/** Whether the device can take configuration. Null is no evidence, and it is not false. */
export type Readiness =
  | (ReadinessFlags & { readonly configurationReady: true; readonly mcpPhase: "running"; readonly config: true })
  | (ReadinessFlags & { readonly configurationReady: false });

/** The licence, without its registration key. A null is a field that the device did not give. */
export interface LicenseStatus {
  readonly licensedVersion: string | null;
  readonly platformId: string | null;
  /** Dates in the format of the device. */
  readonly licenseEndDate: string | null;
  readonly serviceCheckDate: string | null;
}

/** What the device says about a password. `unconfirmed` is every reply that proves neither of the other two. */
export interface FirstContact {
  readonly state: "active" | "expired" | "unconfirmed";
  readonly httpStatus: number;
}

/** The services of the management network. */
export type NetworkService = "dns" | "ntp";

/** The lists of the management DNS or NTP. A null is a list that the device did not give. */
export type NetworkSettings =
  | { readonly service: "dns"; readonly nameServers: readonly string[] | null; readonly search: readonly string[] | null }
  | { readonly service: "ntp"; readonly servers: readonly string[] | null };

/** New lists for the management DNS or NTP, in order. A list that a change leaves out stays as it is. */
export type NetworkChange =
  | { service: "dns"; nameServers?: readonly string[] | undefined; search?: readonly string[] | undefined }
  | { service: "ntp"; servers: readonly string[] };

export type ProvisionLevel = "none" | "minimum" | "nominal" | "dedicated";

export interface SoftwareRelease {
  readonly product: string;
  readonly version: string;
  readonly build: string;
}

export interface SoftwareImage {
  /** The name of the ISO file. */
  readonly name: string;
  readonly release: SoftwareRelease | null;
  /** The result of the check that the device made. */
  readonly verified: boolean | null;
}

export interface BootVolume {
  readonly name: string;
  readonly active: boolean | null;
  readonly release: SoftwareRelease | null;
  /** True only if the device says that the volume has no release. */
  readonly empty: boolean;
  /** The words of the device for the last install. */
  readonly status: string | null;
}

export interface SoftwareInventory {
  readonly images: readonly SoftwareImage[];
  readonly volumes: readonly BootVolume[];
}

/** The drafts of `device.baseline`, with the `Draft` of the entry. */
export interface BaselineDrafts<D> {
  /** Drafts a new password in place of an expired one. Both tokens need a version. It has no inverse. */
  replacePassword(change: RequestIdentity & { current: SecretToken; replacement: SecretToken }): D;
  /** Drafts the level of a module, such as `asm`. Services of the device restart. */
  provision(change: RequestIdentity & { module: string; level: ProvisionLevel }): D;
  /** Drafts the management DNS or NTP lists. */
  setNetwork(change: RequestIdentity & NetworkChange): D;
  /**
   * Drafts Declarative Onboarding. `reviewed` is the JSON text that a person approved, and `document` is the token of
   * the same document with its secrets.
   */
  onboard(change: RequestIdentity & { reviewed: string; document: SecretToken }): D;
  /**
   * Drafts the install of a staged extension package, such as `example-worker-1.2.0-0001.noarch`. The driver checks the
   * RPM against `sha256` before the send.
   */
  installPackage(change: RequestIdentity & { package: string; sha256: string }): D;
  /** Drafts the replacement of one installed extension package by a staged one. */
  upgradePackage(change: RequestIdentity & { from: string; to: string; sha256: string }): D;
  /** Drafts the removal of an extension package. */
  uninstallPackage(change: RequestIdentity & { package: string }): D;
  /** Drafts the install of a staged image on a boot volume that is not active. It does not boot the volume. */
  installSoftware(change: RequestIdentity & { image: string; sha256: string; volume: string }): D;
}

/** The setup of a device, from `device.baseline`. */
export interface Baseline extends BaselineDrafts<Draft> {
  /** Reads whether the device can take configuration. */
  readiness(options?: WaitOptions): Promise<Readiness>;
  /** Reads the licence. */
  license(options?: WaitOptions): Promise<LicenseStatus>;
  /** Tries a password of the account of the REST driver, for example the one of the first login. */
  firstContact(current: SecretToken, options?: WaitOptions): Promise<FirstContact>;
  /** Reads the management DNS or NTP lists. It needs a driver with tmsh. */
  network<S extends NetworkService>(service: S, options?: WaitOptions): Promise<Extract<NetworkSettings, { service: S }>>;
  /** Reads the images on the device and its boot volumes. It needs a driver with tmsh. */
  software(options?: WaitOptions): Promise<SoftwareInventory>;
}
