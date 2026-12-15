// SPDX-License-Identifier: MIT

import { createClient, TmshDriver, type VirtualServer } from "../js/index.mjs";

declare const process: { argv: string[]; env: Record<string, string | undefined> };

const { BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_KNOWN_HOSTS, BIGIP_SSH_PORT } = process.env;
if (!BIGIP_HOST || !BIGIP_USERNAME || !BIGIP_PASSWORD || !BIGIP_KNOWN_HOSTS) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS");
}

const port = BIGIP_SSH_PORT === undefined ? 22 : Number(BIGIP_SSH_PORT);
if (!Number.isInteger(port) || port < 1 || port > 65535) throw new RangeError("Invalid BIGIP_SSH_PORT");
const driver = TmshDriver.overSSH({
  host: BIGIP_HOST, username: BIGIP_USERNAME, password: BIGIP_PASSWORD,
  knownHosts: BIGIP_KNOWN_HOSTS, port,
});
const appliance = createClient().adaptor({ authority: BIGIP_HOST, driver });
const virtual: VirtualServer = appliance.virtualServer(process.argv[2] ?? "/Common/checkout");
const destination = virtual.destination;
const pool = virtual.pool;

console.log(JSON.stringify({
  destination: { address: destination.address, routeDomain: destination.routeDomain, port: destination.port },
  rules: virtual.rules.map(rule => ({ path: String(rule.path), source: rule.source })),
  pool: pool && {
    path: String(pool.path),
    members: pool.members.map(({ name, endpoint }) => ({
      name, address: endpoint?.address ?? null, port: endpoint?.port ?? null,
    })),
    monitorMode: pool.monitorPolicy.mode,
    monitors: pool.monitors.map(monitor => ({
      path: String(monitor.path), type: monitor.type, interval: monitor.interval, timeout: monitor.timeout,
    })),
  },
}));
