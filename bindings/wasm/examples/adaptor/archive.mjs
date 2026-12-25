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

/** Reads a virtual server with the objects that it uses, and a wide IP. */
export async function readTopology(file, format, folder = "/Tenant/App") {
  await start();

  // Open the archive as a device. The format is "scf", "ucs" or "qkview".
  const drivers = new NativeDrivers();
  drivers.addArchive("archive", file.name ?? "archive", new Uint8Array(await file.arrayBuffer()), format);
  const adaptor = NativeAdaptor.open(drivers);
  const device = adaptor.device("archive");

  // Load one object and the objects that its links lead to. Each native object needs a call of free.
  const load = (kind, name, follow = []) => {
    const native = device.loadView(null, [device.key(kind, name)], JSON.stringify(follow), false);
    try {
      return loadedView(native);
    } finally {
      native.free();
    }
  };

  try {
    // Load the virtual server with its pool, the monitors of the pool and its iRules.
    // The steps after it use the view.
    const view = load("ltm/virtual", `${folder}/checkout`, ["default-pool.monitor", "rules"]);
    const find = (kind, name) => {
      const found = view.observation(objectKey({ kind, name }));
      if (found?.presence !== "present") throw new Error(`the archive has no ${kind} ${name}`);
      return found;
    };

    // Follow the link from the virtual server to its pool.
    const virtual = find("ltm/virtual", `${folder}/checkout`);
    const pool = find("ltm/pool", valueOf(virtual.field("default-pool")));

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
        ({ name, source: valueOf(find("ltm/rule", name).field("code")) })),
      wideIp: { kind: wideIp.key.kind, poolLbMode: valueOf(wideIp.field("pool-lb-mode")),
        pools: [...wideIp.parts.values()].map(part => part.key.name) },
    };
  } finally {
    // Free the memory of the module, also after an error.
    device.free();
    adaptor.free();
    drivers.free();
  }
}
