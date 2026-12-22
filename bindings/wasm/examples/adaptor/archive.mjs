// SPDX-License-Identifier: MIT

import init, { NativeAdaptor, NativeDrivers, invoke, useBrowserClock } from "bigip-control-wasm";
import { MonitorPolicy, loadedView, objectKey, useModule } from "bigip-control-wasm/browser";

let started = null;

function start() {
  started ??= init().then(() => {
    useModule(invoke);
    useBrowserClock();
  });
  return started;
}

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
  const drivers = new NativeDrivers();
  drivers.addArchive("archive", file.name ?? "archive", new Uint8Array(await file.arrayBuffer()), format);
  const adaptor = NativeAdaptor.open(drivers);
  const device = adaptor.device("archive");
  const load = (kind, name, follow = []) => {
    const native = device.loadView(null, [device.key(kind, name)], JSON.stringify(follow), false);
    try {
      return loadedView(native);
    } finally {
      native.free();
    }
  };
  try {
    const view = load("ltm/virtual", `${folder}/checkout`, ["default-pool.monitor", "rules"]);
    const find = (kind, name) => {
      const found = view.get(objectKey({ kind, name }));
      if (found?.presence !== "present") throw new Error(`the archive has no ${kind} ${name}`);
      return found;
    };
    const virtual = find("ltm/virtual", `${folder}/checkout`);
    const pool = find("ltm/pool", valueOf(virtual.field("default-pool")));
    const policy = MonitorPolicy.parse(valueOf(pool.field("monitor")) ?? "default");
    const used = policy.monitors.map(String);
    const wideIp = load("gtm/wideip/a", `${folder}/checkout.example.test`).values()[0];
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
    device.free();
    adaptor.free();
    drivers.free();
  }
}
