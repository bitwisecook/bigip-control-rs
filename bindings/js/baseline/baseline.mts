// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The setup of a device. Each draft has a request ID of the program, because a change of a device can end the session
// that sent it.

import { native, wait } from "../adaptor/call.mjs";
import type { Start } from "../adaptor/call.mjs";
import { draftsOn, needed, tokenOf } from "../adaptor/draft.mjs";
import type { DraftMaker } from "../adaptor/draft.mjs";
import type { DeviceHandle, TokenTexts } from "../adaptor/host.mjs";
import type { WaitOptions } from "../adaptor/run.mjs";
import { draftOf } from "../adaptor/transaction.mjs";
import type { Draft, RequestIdentity } from "../adaptor/transaction.mjs";
import { frozen, made, onlyLibrary, optionsOf } from "../internal.mjs";
import type { SecretToken } from "../secret/index.mjs";

export interface ReadinessFlags {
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

/** The settings of one service. */
export type NetworkSettingsOf<S extends NetworkService> = Extract<NetworkSettings, { service: S }>;

/** The reads of a baseline: what starts each of them, and what reads its report. */
export function baselineReads(device: DeviceHandle) {
  const read = (name: string, argument: string | TokenTexts | null = null): Start<string> =>
    (sync, call) => native().deviceBaseline(sync, call, device, name, argument);
  return {
    readiness: () => read("readiness"),
    license: () => read("license"),
    firstContact: (current: SecretToken) => read("firstContact", tokenOf(current, "current")),
    network: (service: NetworkService) => read("network", String(service)),
    software: () => read("software"),
  };
}

export const reports = {
  readiness(json: string): Readiness {
    const { mcp_phase, config, license, provision, configuration_ready } = JSON.parse(json);
    return Object.freeze({ configurationReady: configuration_ready, mcpPhase: mcp_phase, config, license, provision });
  },
  license(json: string): LicenseStatus {
    const status = JSON.parse(json);
    return Object.freeze({
      licensedVersion: status.licensed_version, platformId: status.platform_id,
      licenseEndDate: status.license_end_date, serviceCheckDate: status.service_check_date,
    });
  },
  firstContact(json: string): FirstContact {
    const { state, http_status } = JSON.parse(json);
    return Object.freeze({ state, httpStatus: http_status });
  },
  network<S extends NetworkService>(json: string): NetworkSettingsOf<S> {
    const settings = JSON.parse(json);
    return frozen(settings.service === "dns"
      ? { service: "dns", nameServers: settings.name_servers, search: settings.search }
      : { service: "ntp", servers: settings.servers }) as NetworkSettingsOf<S>;
  },
  software: (json: string): SoftwareInventory => frozen(JSON.parse(json)),
};

/** The drafts of `device.baseline`, with the `Draft` of the entry. */
export abstract class BaselineDrafts<D> {
  readonly #draft: DraftMaker<D>;

  /** @internal */
  protected constructor(token: typeof made, draft: DraftMaker<D>) {
    onlyLibrary(token, "use device.baseline");
    this.#draft = draft;
  }

  /** Drafts a new password in place of an expired one. Both tokens need a version. It has no inverse. */
  replacePassword(change: RequestIdentity & { current: SecretToken; replacement: SecretToken }): D {
    const { current, replacement, requestId } = needed(change, "current", "replacement");
    return this.#draft("replacePassword", [requestId],
      { tokens: [tokenOf(current, "current"), tokenOf(replacement, "replacement")] });
  }

  /** Drafts the level of a module, such as `asm`. Services of the device restart. */
  provision(change: RequestIdentity & { module: string; level: ProvisionLevel }): D {
    const { module, level, requestId } = needed(change, "module", "level");
    return this.#draft("provision", [module, level, requestId]);
  }

  /** Drafts the management DNS or NTP lists. A list that the change leaves out stays as it is. */
  setNetwork(change: RequestIdentity & NetworkChange): D {
    // The core refuses a service that it does not know.
    const lists = [...change?.service === "ntp" ? [] : ["nameServers", "search"],
      ...change?.service === "dns" ? [] : ["servers"]];
    const { service, nameServers, search, servers, requestId } =
      optionsOf<Record<string, unknown>>({ ...change }, ["service", "requestId", ...lists], ["service", "requestId"]);
    const settings = JSON.stringify({ service, name_servers: nameServers, search, servers });
    return this.#draft("setNetwork", [settings, String(requestId)]);
  }

  /**
   * Drafts Declarative Onboarding. `reviewed` is the JSON text that a person approved, and `document` is the token of
   * the same document with its secrets.
   */
  onboard(change: RequestIdentity & { reviewed: string; document: SecretToken }): D {
    const { reviewed, document, requestId } = needed(change, "reviewed", "document");
    return this.#draft("onboard", [reviewed, requestId], { tokens: [tokenOf(document, "document")] });
  }

  /**
   * Drafts the install of a staged extension package, such as `example-worker-1.2.0-0001.noarch`. The driver checks the
   * RPM against `sha256` before the send.
   */
  installPackage(change: RequestIdentity & { package: string; sha256: string }): D {
    const { package: id, sha256, requestId } = needed(change, "package", "sha256");
    return this.#draft("installPackage", [id, sha256, requestId]);
  }

  /** Drafts the replacement of one installed extension package by a staged one. */
  upgradePackage(change: RequestIdentity & { from: string; to: string; sha256: string }): D {
    const { from, to, sha256, requestId } = needed(change, "from", "to", "sha256");
    return this.#draft("upgradePackage", [to, from, sha256, requestId]);
  }

  /** Drafts the removal of an extension package. */
  uninstallPackage(change: RequestIdentity & { package: string }): D {
    const { package: id, requestId } = needed(change, "package");
    return this.#draft("uninstallPackage", [id, requestId]);
  }

  /** Drafts the install of a staged image on a boot volume that is not active. It does not boot the volume. */
  installSoftware(change: RequestIdentity & { image: string; sha256: string; volume: string }): D {
    const { image, sha256, volume, requestId } = needed(change, "image", "sha256", "volume");
    return this.#draft("installSoftware", [image, sha256, volume, requestId]);
  }
}

export let baselineOf: (device: DeviceHandle) => Baseline;

/** The setup of a device, from `device.baseline`. A read gives a report, and a change gives a `Draft`. */
export class Baseline extends BaselineDrafts<Draft> {
  readonly #reads: ReturnType<typeof baselineReads>;

  static { baselineOf = device => new Baseline(made, device); }

  private constructor(token: typeof made, device: DeviceHandle) {
    super(token, draftsOn(device, draftOf));
    this.#reads = baselineReads(device);
    Object.freeze(this);
  }

  /** Reads whether the device can take configuration. */
  async readiness(options?: WaitOptions): Promise<Readiness> {
    return wait(options, this.#reads.readiness(), reports.readiness);
  }

  /** Reads the dates and the version of the licence, without its registration key. */
  async license(options?: WaitOptions): Promise<LicenseStatus> {
    return wait(options, this.#reads.license(), reports.license);
  }

  /** Tries a password of the account of the REST driver, for example the one of the first login. */
  async firstContact(current: SecretToken, options?: WaitOptions): Promise<FirstContact> {
    return wait(options, this.#reads.firstContact(current), reports.firstContact);
  }

  /** Reads the management DNS or NTP lists. It needs a driver with tmsh. */
  async network<S extends NetworkService>(service: S, options?: WaitOptions): Promise<NetworkSettingsOf<S>> {
    return wait(options, this.#reads.network(service), json => reports.network<S>(json));
  }

  /** Reads the images on the device and its boot volumes. It needs a driver with tmsh. */
  async software(options?: WaitOptions): Promise<SoftwareInventory> {
    return wait(options, this.#reads.software(), reports.software);
  }
}
