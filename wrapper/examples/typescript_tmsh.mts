// SPDX-License-Identifier: MIT

import { createClient, RestDriver, TmshDriver, type VirtualServer } from "../js/index.mjs";

declare const process: { argv: string[]; env: Record<string, string | undefined> };

const { BIGIP_HOST: host, BIGIP_USERNAME: username, BIGIP_PASSWORD: password,
  BIGIP_KNOWN_HOSTS: knownHosts, BIGIP_SSH_PORT: sshPort, BIGIP_REST_PORT: restPort,
  BIGIP_TMSH_TRANSPORT: transport = "ssh", BIGIP_REST_TEST_INSECURE: insecure } = process.env;
if (!host || !username || password === undefined) {
  throw new Error("Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

let driver: TmshDriver;
switch (transport) {
  case "ssh": {
    if (!knownHosts) throw new Error("Set BIGIP_KNOWN_HOSTS");
    const port = Number(sshPort ?? 22);
    if (!Number.isInteger(port) || port < 1 || port > 65535) throw new RangeError("Invalid BIGIP_SSH_PORT");
    driver = TmshDriver.overSSH({ host, username, password, knownHosts, port });
    break;
  }
  case "rest":
    driver = TmshDriver.overREST(new RestDriver({
      host, username, password, port: Number(restPort ?? 443),
      verifyTLS: !(host === "127.0.0.1" && insecure === "1"),
    }));
    break;
  default:
    throw new Error("BIGIP_TMSH_TRANSPORT must be ssh or rest");
}
const appliance = createClient().adaptor({ authority: host, driver });
const virtual: VirtualServer = appliance.virtualServer(process.argv[2] ?? "/Common/checkout");
const configuration = virtual.readConfiguration();
const { destination, pool, rules } = configuration;

console.log(JSON.stringify({
  destination: { address: destination.address, routeDomain: destination.routeDomain, port: destination.port },
  rules: rules.map(rule => ({ path: String(rule.path), source: rule.source })),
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
