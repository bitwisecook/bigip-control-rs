// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The setup of a device. Each draft has the request ID of the program, because a change can end the session that sent it.

import { io, native } from "../adaptor/call.mjs";
import { draftOf, needed, tokenOf } from "../adaptor/draft.mjs";
import { keyBrand } from "../adaptor/key.mjs";
import { optionsOf, then } from "../internal.mjs";
import { argumentError } from "../adaptor/errors.mjs";

const report = json => JSON.parse(json, (_, value) => Object.freeze(value));

/** The baseline of a device, from `device.baseline`. A read gives a report, and a change gives a `Draft`. */
export class Baseline {
  #device;
  #sync;

  constructor(token, device, sync) {
    if (token !== keyBrand) throw argumentError("use device.baseline");
    this.#device = device;
    this.#sync = sync;
    Object.freeze(this);
  }

  #draft(name, texts, tokens) { return draftOf(this.#device, this.#sync, name, texts, { tokens }); }

  #read(name, options, argument = () => null) {
    return then(io(this.#sync, options, (sync, call) =>
      native().deviceBaseline(sync, call, this.#device, name, argument())), report);
  }

  /** Whether the device can take configuration. A null is no evidence, and it is not false. */
  readiness(options) {
    return then(this.#read("readiness", options), ({ mcp_phase, config, license, provision, configuration_ready }) =>
      Object.freeze({ configurationReady: configuration_ready, mcpPhase: mcp_phase, config, license, provision }));
  }

  /** The dates and the version of the licence, without its registration key. */
  license(options) {
    return then(this.#read("license", options), status => Object.freeze({
      licensedVersion: status.licensed_version, platformId: status.platform_id,
      licenseEndDate: status.license_end_date, serviceCheckDate: status.service_check_date,
    }));
  }

  /** Tries a password of the account of the REST driver, for example the one of the first login. */
  firstContact(current, options) {
    return then(this.#read("firstContact", options, () => tokenOf(current, "current")), ({ state, http_status }) =>
      Object.freeze({ state, httpStatus: http_status }));
  }

  /** The management DNS (`"dns"`) or NTP (`"ntp"`) lists. It needs a driver with tmsh. */
  network(service, options) {
    return then(this.#read("network", options, () => String(service)), settings => Object.freeze(settings.service === "dns"
      ? { service: "dns", nameServers: settings.name_servers, search: settings.search }
      : { service: "ntp", servers: settings.servers }));
  }

  /** The images on the device and its boot volumes. It needs a driver with tmsh. */
  software(options) { return this.#read("software", options); }

  /** Drafts a new password in place of an expired one. Both tokens need a version. */
  replacePassword(change) {
    const { current, replacement, requestId } = needed(change, "current", "replacement");
    return this.#draft("replacePassword", [requestId],
      [tokenOf(current, "current"), tokenOf(replacement, "replacement")]);
  }

  /** Drafts the level of a module, such as `asm`. Services of the device restart. */
  provision(change) {
    const { module, level, requestId } = needed(change, "module", "level");
    return this.#draft("provision", [module, level, requestId]);
  }

  /** Drafts the management DNS or NTP lists. A list that the change leaves out stays as it is. */
  setNetwork(change) {
    const names = ["service", "requestId"];
    // The core refuses a service that it does not know.
    const lists = [...change?.service === "ntp" ? [] : ["nameServers", "search"],
      ...change?.service === "dns" ? [] : ["servers"]];
    const { service, nameServers, search, servers, requestId } = optionsOf(change, [...names, ...lists], names);
    const settings = JSON.stringify({ service, name_servers: nameServers, search, servers });
    return this.#draft("setNetwork", [settings, requestId]);
  }

  /**
   * Drafts Declarative Onboarding. `reviewed` is the JSON text that a person approved, and `document` is the token of
   * the same document with its secrets.
   */
  onboard(change) {
    const { reviewed, document, requestId } = needed(change, "reviewed", "document");
    return this.#draft("onboard", [reviewed, requestId], [tokenOf(document, "document")]);
  }

  /** Drafts the install of a staged extension package. The driver checks the RPM against `sha256` before the send. */
  installPackage(change) {
    const { package: id, sha256, requestId } = needed(change, "package", "sha256");
    return this.#draft("installPackage", [id, sha256, requestId]);
  }

  /** Drafts the replacement of one installed extension package by a staged one. */
  upgradePackage(change) {
    const { from, to, sha256, requestId } = needed(change, "from", "to", "sha256");
    return this.#draft("upgradePackage", [to, from, sha256, requestId]);
  }

  /** Drafts the removal of an extension package. */
  uninstallPackage(change) {
    const { package: id, requestId } = needed(change, "package");
    return this.#draft("uninstallPackage", [id, requestId]);
  }

  /** Drafts the install of a staged image on a boot volume that is not active. It does not boot the volume. */
  installSoftware(change) {
    const { image, sha256, volume, requestId } = needed(change, "image", "sha256", "volume");
    return this.#draft("installSoftware", [image, sha256, volume, requestId]);
  }
}
