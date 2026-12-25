// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The setup of a device. Each draft has a request ID of the program, because a change of a device can end the session
// that sent it.

import { native, wait } from "../adaptor/call.mjs";
import type { Start } from "../adaptor/call.mjs";
import { draftsOn, needed, tokenOf } from "../adaptor/draft.mjs";
import type { DraftMaker } from "../adaptor/draft.mjs";
import type { DeviceHandle, RawKey, TokenTexts } from "../adaptor/host.mjs";
import { keyFrom } from "../adaptor/key.mjs";
import type { Key } from "../adaptor/key.mjs";
import type { WaitOptions } from "../adaptor/run.mjs";
import { draftOf } from "../adaptor/transaction.mjs";
import type { Draft, RequestIdentity } from "../adaptor/transaction.mjs";
import type { Root, RootJson } from "../document/do.mjs";
import type { Document } from "../document/index.mjs";
import { frozen, made, onlyLibrary, optionsOf, textOf } from "../internal.mjs";
import type { JsonValue } from "../model/_values.mjs";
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

/** A Declarative Onboarding document: JSON text, its parsed value, or the result of `parse` of `bigip-control/document/do`. */
export type OnboardingDocument = string | Document<Root> | Root | RootJson;

/** The Declarative Onboarding extension on a device, and the schema versions that it takes. */
export interface OnboardingExtension {
  readonly version: string;
  readonly schemaCurrent: string;
  readonly schemaMinimum: string;
}

/** One entry of `Common`, with the names of its properties and without their values. */
export interface OnboardingEntry {
  readonly class: string;
  /** Null for the tenant itself, with a property such as `hostname`. The name of an SNMP community is hidden. */
  readonly name: string | null;
  readonly properties: readonly string[];
}

/** A change that Declarative Onboarding can make outside the document. `text` says it as a sentence. */
export type OnboardingSideEffect = { readonly text: string } & (
  /** `may-remove` is a class for which no test shows what the extension does. */
  | { readonly kind: "remove" | "may-remove" | "create"; readonly class: string; readonly name: string }
  | { readonly kind: "remove-communities" | "create-communities"; readonly count: number }
  /** It removes each SNMP community that the document does not name. These are the numbers of communities. */
  | { readonly kind: "other-communities"; readonly device: number; readonly document: number }
  | { readonly kind: "module"; readonly module: string; readonly from: string; readonly to: string });

/** What a deployment of a document would change, as far as the device shows it. It has no value of a document. */
export interface OnboardingPreview {
  readonly requested: readonly OnboardingEntry[];
  /** The last document that the extension deployed. With `unknown`, its entries are not known. */
  readonly previous:
    | { readonly state: "applied"; readonly entries: readonly OnboardingEntry[] }
    | { readonly state: "empty" | "unknown" };
  /** What the extension read from the device, or why it refused the read. */
  readonly observed:
    | { readonly state: "inspected"; readonly entries: readonly OnboardingEntry[] }
    | { readonly state: "refused"; readonly code: number; readonly reasons: readonly string[] };
  readonly knownClasses: readonly string[];
  /** What the last document had and this one does not have. Null if the last document is not known. */
  readonly possibleRestores: readonly OnboardingEntry[] | null;
  readonly sideEffects: readonly OnboardingSideEffect[];
  /** False if `sideEffects` has only the classes that the document names. */
  readonly sideEffectsKnown: boolean;
  /** Database variables that the device does not have. A deployment refuses a document with one of them. */
  readonly unknownVariables: readonly string[];
  /** The reason for each database variable whose value the device does not permit. A deployment refuses the document. */
  readonly wrongVariables: Readonly<Record<string, string>>;
}

/** The value of a field in the words of BIG-IP. Null is a field that is not set. */
export type OnboardingValue = JsonValue;

/** A native field that a document sets, or an entry that only the device has. */
export type OnboardingFieldChange = {
  /** The JSON pointers of the properties that set the field. Empty for an entry that only the device has. */
  readonly paths: readonly string[];
  /** The object that has the field. Null if the document does not name it. */
  readonly key: Key | null;
  /** The name of the field, such as `mtu`. */
  readonly field: string;
} & (
  | { readonly effect: "same" | "change"; readonly now: OnboardingValue; readonly after: OnboardingValue }
  /** The device does not have the object or the entry. */
  | { readonly effect: "create"; readonly now: null; readonly after: OnboardingValue }
  /** Only the device has this entry of a list that the document sets. The engine can remove it. */
  | { readonly effect: "extra"; readonly now: OnboardingValue; readonly after: null }
  /** The library compares no secret, and does not give one. */
  | { readonly effect: "secret"; readonly now: null; readonly after: null }
  | {
    readonly effect: "unclear";
    /**
     * `no-name`: the document does not name the object. `packed`: the device has the value inside the text in `now`.
     * `not-read`: the read did not give the field. `no-type`: the library does not know its type. `form`: the two
     * values have different forms. `unknown`: another reason.
     */
    readonly reason: "no-name" | "packed" | "not-read" | "no-type" | "form" | "unknown";
    readonly now: OnboardingValue;
    readonly after: OnboardingValue;
  });

/** What a document sets on a device, as native fields. */
export interface OnboardingChanges {
  readonly fields: readonly OnboardingFieldChange[];
  /** The properties for which the library knows no native field, such as those of a licence. */
  readonly unmapped: readonly { readonly class: string; readonly path: string }[];
}

interface RawFieldChange {
  readonly paths: readonly string[];
  readonly key: RawKey | null;
  readonly field: string;
  readonly effect: string;
  readonly reason?: string | null;
  readonly now?: { readonly value?: JsonValue } | null;
  readonly after?: { readonly value?: JsonValue } | null;
}

const EFFECTS = ["same", "change", "create", "extra", "secret"];

function fieldChange({ paths, key, field, effect, reason, now, after }: RawFieldChange): OnboardingFieldChange {
  const known = EFFECTS.includes(effect);
  return frozen({
    paths, key: key && keyFrom(key), field, effect: known ? effect : "unclear",
    ...known ? {} : { reason: reason?.replaceAll("_", "-") ?? "unknown" },
    now: now?.value ?? null, after: after?.value ?? null,
  }) as OnboardingFieldChange;
}

/** The result of one task. `unknown` is a reply that proves none of the other states. */
export interface OnboardingTask {
  readonly id: string;
  readonly state: "running" | "succeeded" | "failed" | "unknown";
  readonly resultCode: number | null;
  /** True if the extension says that it put the configuration back. It can be incomplete. */
  readonly rolledBack: boolean;
  /** The ID of the BIG-IP message in the errors of the task, such as `01070623`. */
  readonly messageId: string | null;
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
    onboardingExtension: () => read("onboardingExtension"),
    onboardingPreview: (document: OnboardingDocument) => read("onboardingPreview", textOf(document)),
    onboardingChanges: (document: OnboardingDocument) => read("onboardingChanges", textOf(document)),
    onboardingTask: (id: string) => read("onboardingTask", id),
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
  onboardingExtension(json: string): OnboardingExtension {
    const { version, schema_current, schema_minimum } = JSON.parse(json);
    return Object.freeze({ version, schemaCurrent: schema_current, schemaMinimum: schema_minimum });
  },
  onboardingPreview(json: string): OnboardingPreview {
    const preview = JSON.parse(json);
    return frozen({
      requested: preview.requested, previous: preview.previous, observed: preview.observed,
      knownClasses: preview.known_classes, possibleRestores: preview.possible_restores,
      sideEffects: preview.side_effects, sideEffectsKnown: preview.side_effects_known,
      unknownVariables: preview.unknown_variables, wrongVariables: preview.wrong_variables,
    });
  },
  onboardingChanges(json: string): OnboardingChanges {
    const { fields, unmapped } = JSON.parse(json);
    return Object.freeze({ fields: Object.freeze(fields.map(fieldChange)), unmapped: frozen(unmapped) });
  },
  onboardingTask(json: string): OnboardingTask {
    const { id, state, result_code, rolled_back, message_id } = JSON.parse(json);
    return Object.freeze({ id, state, resultCode: result_code, rolledBack: rolled_back, messageId: message_id });
  },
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

  /** Reads which Declarative Onboarding extension the device has. A device without it gives a `NotFoundError`. */
  async onboardingExtension(options?: WaitOptions): Promise<OnboardingExtension> {
    return wait(options, this.#reads.onboardingExtension(), reports.onboardingExtension);
  }

  /**
   * Shows what a deployment of this document would change. It changes nothing. Read `sideEffects`: Declarative
   * Onboarding also removes objects that the document does not name.
   */
  async onboardingPreview(document: OnboardingDocument, options?: WaitOptions): Promise<OnboardingPreview> {
    return wait(options, this.#reads.onboardingPreview(document), reports.onboardingPreview);
  }

  /**
   * Reads the objects that this document names, and gives the values of now and after for each native field that the
   * document sets. It changes nothing. The engine also changes objects that the document does not name, so read
   * `onboardingPreview` too.
   */
  async onboardingChanges(document: OnboardingDocument, options?: WaitOptions): Promise<OnboardingChanges> {
    return wait(options, this.#reads.onboardingChanges(document), reports.onboardingChanges);
  }

  /** Reads the result of one Declarative Onboarding task, from the ID that the extension gave. */
  async onboardingTask(id: string, options?: WaitOptions): Promise<OnboardingTask> {
    return wait(options, this.#reads.onboardingTask(id), reports.onboardingTask);
  }
}
