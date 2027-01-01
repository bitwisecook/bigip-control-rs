// SPDX-License-Identifier: MIT

import init, { NativeAdaptor, NativeDrivers } from "bigip-control-wasm";
import { loadedView, objectKey } from "bigip-control-wasm/browser";

export async function inspectListener(file) {
  await init();
  const drivers = new NativeDrivers();
  let adaptor;
  let device;
  let nativeView;
  let view;
  let key;

  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    drivers.addArchive("snapshot", file.name ?? "archive-objects.scf", bytes, "scf");
    adaptor = NativeAdaptor.open(drivers);
    device = adaptor.device("snapshot");

    // Copy the identity before loadView consumes the native key.
    const nativeKey = device.key("ltm/virtual", "/Tenant/App/checkout");
    key = objectKey(nativeKey);
    nativeView = device.loadView(null, [nativeKey], "[]", false);
    view = loadedView(nativeView);
  } finally {
    nativeView?.free();
    device?.free();
    adaptor?.free();
    drivers.free();
  }

  return view.observation(key);
}
