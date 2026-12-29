// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold nested blocks.

import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { after, before, test } from "node:test";
import { Adaptor, ArchiveDriver, Connection } from "../../dist/index.mjs";
import * as apm from "../../dist/model/apm.mjs";
import * as ltm from "../../dist/model/ltm.mjs";
import * as net from "../../dist/model/net.mjs";
import * as sys from "../../dist/model/sys.mjs";

const ARCHIVE = fileURLToPath(new URL("../../../../fixtures/blocks.scf", import.meta.url));
let adaptor, device;

before(async () => {
  adaptor = await Adaptor.open({ backup: new ArchiveDriver(Connection.file(ARCHIVE), { format: "scf" }) });
  device = adaptor.device("backup");
});
after(() => adaptor.close());

test("one block has typed fields and links", async () => {
  const follow = ["explicit-proxy.tunnel-name", "explicit-proxy.dns-resolver"];
  const view = await device.load({ kind: "ltm/profile/http", follow });
  const profile = view.get(ltm.ProfileHttp, "/Common/proxy");
  const proxy = profile.explicitProxy;
  assert.ok(proxy instanceof ltm.ProfileHttpExplicitProxy);
  assert.equal(proxy, profile.explicitProxy);
  assert.equal(proxy.enabled, true);
  assert.deepEqual(proxy.hostNames, ["proxy.example.com", "proxy.example.net"]);
  assert.equal(proxy.parent, profile);
  assert.equal(view.get(ltm.ProfileHttpExplicitProxy, proxy.ref), proxy);
  assert.ok(proxy.tunnelName instanceof net.TunnelsTunnel);
  const [use] = proxy.tunnelName.usedBy;
  assert.deepEqual([use.field, use.owner], ["explicit-proxy.tunnel-name", profile]);
  assert.deepEqual([...proxy.dnsResolver.forwardZones.keys()], ["example.com", "example.net"]);
});

test("a block that the file leaves out has no values", async () => {
  const view = await device.load({ kind: "ltm/profile/http" });
  const { explicitProxy } = view.get(ltm.ProfileHttp, "/Common/plain");
  assert.throws(() => explicitProxy.enabled, { code: "bigip.view.not-provided" });
});

test("blocks with names are a map at each depth", async () => {
  const view = await device.load({ kind: "net/dns-resolver" });
  const { forwardZones } = view.get(net.DnsResolver, "/Common/names");
  assert.deepEqual([...forwardZones.keys()], ["example.com", "example.net"]);
  const zone = forwardZones.get("example.com");
  assert.deepEqual([...zone.nameservers.keys()], ["192.0.2.53:53", "192.0.2.54:53"]);
  assert.equal(zone.nameservers.get("192.0.2.53:53").parent, zone);
});

test("blocks without names keep their order", async () => {
  const view = await device.load({ kind: "apm/policy/policy-item" });
  const { rules } = view.get(apm.PolicyPolicyItem, "/Common/start");
  assert.deepEqual(rules.map(({ caption, nextItem }) => [caption, nextItem.name]),
    [["Successful", "/Common/allow"], ["fallback", "/Common/deny"]]);
  assert.ok(Object.isFrozen(rules));
});

test("the facts and the JSON of an object have its blocks", async () => {
  const view = await device.load({ kind: "sys/snmp" });
  const [snmp] = view.all(sys.Snmp).values();
  assert.deepEqual([snmp.diskMonitors.get("root").path, snmp.diskMonitors.get("root").minspace], ["/", 2000]);
  assert.equal(snmp.processMonitors.get("bigd").maxProcesses, 1);
  const [disk] = view.observation(snmp.ref).blocks.get("disk-monitors");
  assert.equal(disk.field("path").value.value, "/");
  const facts = JSON.parse(JSON.stringify(view.observation(snmp.ref)));
  assert.equal(facts.blocks["disk-monitors"][0].fields.path.value.value, "/");
  assert.equal(JSON.parse(JSON.stringify(snmp)).diskMonitors.root.minspace, 2000);
});
