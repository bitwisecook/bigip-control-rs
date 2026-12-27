// SPDX-License-Identifier: MIT

// Read the objects of a virtual server and a wide IP from an archive that the user selects.
//
// All the work is in the web page: the archive does not leave the computer of the user, and there is no connection to
// a device.

import init, { NativeAdaptor, NativeDrivers, invoke, useBrowserClock } from "bigip-control-wasm";
import { MonitorPolicy, loadedView, objectKey, useModule } from "bigip-control-wasm/browser";

let started = null;

/** Starts the WebAssembly module one time, also if the user selects many archives. */
function start() {
  started ??= init().then(() => {
    // Give the module to the classes, and let it read the time of the browser.
    useModule(invoke);
    useBrowserClock();
  });
  return started;
}

/** The value of a field, or null if it is not set. A field that the archive does not show is an error. */
function valueOf(field) {
  switch (field.state) {
  case "known": return field.value.type === "list" ? field.value.items.map(item => item.value) : field.value.value;
  case "unset": return null;
  default: throw new Error(`${field.name} is ${field.state}`);
  }
}

/** Opens a selected archive and copies each requested view before releasing it. */
async function readArchive(file, format, read) {
  await start();
  const bytes = new Uint8Array(await file.arrayBuffer());
  const drivers = new NativeDrivers();
  let adaptor;
  let device;

  try {
    drivers.addArchive("archive", file.name ?? "archive", bytes, format);
    adaptor = NativeAdaptor.open(drivers);
    device = adaptor.device("archive");
    return read((kind, name, follow = []) => {
      const native = device.loadView(null, [device.key(kind, name)], JSON.stringify(follow), false);
      try {
        return loadedView(native);
      } finally {
        native.free();
      }
    });
  } finally {
    device?.free();
    adaptor?.free();
    drivers.free();
  }
}

function requireObject(view, kind, name) {
  const found = view.get(objectKey({ kind, name }));
  if (found?.presence !== "present") throw new Error(`the archive has no ${kind} ${name}`);
  return found;
}

/** Reads a virtual server with the objects that it uses, and a wide IP. */
export function readTopology(file, format, folder = "/Tenant/App") {
  return readArchive(file, format, load => {
    // Load the virtual server with its pool, the monitors of the pool and its iRules.
    // The steps after it use the view.
    const view = load("ltm/virtual", `${folder}/checkout`, ["default-pool.monitor", "rules"]);
    // Follow the link from the virtual server to its pool.
    const virtual = requireObject(view, "ltm/virtual", `${folder}/checkout`);
    const pool = requireObject(view, "ltm/pool", valueOf(virtual.field("default-pool")));

    // The rule of the monitors tells how many monitors must succeed. A pool without a rule uses "default".
    const policy = MonitorPolicy.parse(valueOf(pool.field("monitor")) ?? "default");
    const used = policy.monitors.map(String);

    // Load the wide IP. It is an object of BIG-IP DNS, so the virtual server has no link to it.
    const wideIp = load("gtm/wideip/a", `${folder}/checkout.example.test`).values()[0];

    // Return plain objects, so that the page can show them after the archive closes.
    return {
      destination: valueOf(virtual.field("destination")),
      pool: pool.key.name,
      members: [...pool.parts.values()].map(member => member.key.name),
      monitorPolicy: { mode: policy.mode, monitors: used },
      // A monitor name does not tell its kind.
      monitors: view.values().filter(({ key }) => key.kind.startsWith("ltm/monitor/") && used.includes(key.name))
        .map(monitor => ({
          kind: monitor.key.kind, name: monitor.key.name,
          interval: Number(valueOf(monitor.field("interval"))), timeout: Number(valueOf(monitor.field("timeout"))),
        })),
      rules: (valueOf(virtual.field("rules")) ?? []).map(name =>
        ({ name, source: valueOf(requireObject(view, "ltm/rule", name).field("code")) })),
      wideIp: { kind: wideIp.key.kind, poolLbMode: valueOf(wideIp.field("pool-lb-mode")),
        pools: [...wideIp.parts.values()].map(part => part.key.name) },
    };
  });
}

/** Reads the saved client TLS associations of one virtual server in an unencrypted UCS. */
export function readTlsAssociation(file, listener = "/Shop/checkout") {
  return readArchive(file, "ucs", load => {
    const view = load("ltm/virtual", listener,
      ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"]);
    const virtual = requireObject(view, "ltm/virtual", listener);
    const associations = [];

    // A listener can have other profile kinds. Inspect only loaded client SSL profiles.
    for (const attachment of virtual.parts.values()) {
      if (attachment.key.kind !== "ltm/virtual/profiles") continue;
      const name = valueOf(attachment.field("profile"));
      const profile = view.get(objectKey({ kind: "ltm/profile/client-ssl", name }));
      if (profile?.presence !== "present") continue;

      for (const entry of profile.parts.values()) {
        if (entry.key.kind !== "ltm/profile/client-ssl/cert-key-chain") continue;
        const certName = valueOf(entry.field("cert"));
        const keyName = valueOf(entry.field("key"));
        if (certName === null || keyName === null) continue;
        const certificate = requireObject(view, "sys/file/ssl-cert", certName);
        const key = requireObject(view, "sys/file/ssl-key", keyName);
        associations.push({
          profile: profile.key.name,
          certificate: certificate.key.name,
          key: key.key.name,
          serialNumber: valueOf(certificate.field("serial-number")),
        });
      }
    }

    return { listener: virtual.key.name, associations };
  });
}
