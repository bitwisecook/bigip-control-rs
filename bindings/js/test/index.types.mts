// SPDX-License-Identifier: MIT

import {
  ArchiveDriver, ChainSecretResolver, Connection, DotEnvSecretResolver, Endpoint, EnvSecretResolver, Estate, EstateFixture,
  Exchange, MonitorPolicy, RestDriver, SecretAgent, BigipError, SecretMap, SecretToken, TmshDriver,
  estateSecrets, planRelease,
  type ConnectionLookup, type ConnectionLookupSample, type DesiredManifest, type Ingress, type Key, type ReleasePlan, type SecretLookup, type SecretResolver,
  type RrdQuery, type RrdSample, type SecretResolverFunction, type TCPListenerScope, type TCPSample, type TCPTuple, type TmshCommand, type TmshOutput, type TmshWriter,
  type Transaction,
} from "bigip-control";
import { RestDriver as SyncRestDriver, TmshDriver as SyncTmshDriver } from "bigip-control/sync";
import type { Device as AsyncDevice } from "bigip-control/adaptor";
import type { Device as SyncDevice } from "bigip-control/sync";
import type {
  RrdArchive, RrdArchiveOrigin, RrdArchiveProvider, RrdArchiveRequest, SyncRrdArchiveProvider,
} from "bigip-control/profile";

export const routeDomain: number | null = Endpoint.parse("/Common/App/[2001:db8::1%0]:any").routeDomain;
export const monitorPath: string = MonitorPolicy.parse("min 1 of { /Common/tcp /Common/https }").monitors[0].folder.path;

const map = SecretMap.parse({
  sources: { vault: { kind: "vault", allow: [{ application: "a", locations: ["*"] }], port: 8200 } },
});
const agent = new SecretAgent(map, { vault: async ({ settings, location }) => `${settings.address}${location}` });
export async function write(send: (body: Uint8Array) => Promise<void>): Promise<string | undefined> {
  try {
    using value = await agent.get("checkout", new SecretToken("kv/shop/probe", { source: "vault", version: "12" }));
    await send(value.revealBytes());
  } catch (error) {
    if (error instanceof BigipError && error.code === "bigip.secret.not-allowed") return error.message;
    throw error;
  }
  return undefined;
}

class StoreSecretResolver implements SecretResolver {
  async resolve({ location, version }: SecretLookup): Promise<Uint8Array | null> {
    return version === null ? new TextEncoder().encode(location) : null;
  }
}
const found: SecretResolverFunction = ({ settings }) => settings.value;
const secrets = new ChainSecretResolver(new EnvSecretResolver("SHOP_"), new DotEnvSecretResolver(), new StoreSecretResolver(), found);
const settings = { secrets, credentials: async () => "fixture" };
const syncSettings = { secrets: () => "fixture", credentials: () => "fixture" };
export const applicationProviders = { secrets: agent.forApplication("checkout") };
export function draftPassword(transaction: Transaction, key: Key): void {
  transaction.secret(key, ["password"], new SecretToken("checkout-probe"));
  // @ts-expect-error: a transaction accepts a token, not a cleartext password.
  transaction.secret(key, ["password"], "value");
}
// @ts-expect-error: a number is not a secret.
void new ChainSecretResolver(() => 5);
export const tokens: SecretToken[] | undefined = estateSecrets({} as DesiredManifest).get("east");

const https = Connection.https("bigip.example:443", "deploy");
const rest = new RestDriver(https);
const tmsh = new TmshDriver(Connection.shellOverRest(https));
// @ts-expect-error: a driver takes a connection, not settings with a password.
void (() => new RestDriver({ host: "bigip", username: "deploy", password: "fixture" }));

const tcpExpected = { member: "baseMac:02:00:00:00:00:01", version: "21.1.0.4", build: "0.0.3" };
const tcpQuery: TCPTuple = {
  client: Endpoint.parse("192.0.2.1%0:51000"), listener: Endpoint.parse("192.0.2.2%0:443"),
};
const tcpScope: TCPListenerScope = { virtualServer: "/Common/listener", virtualAddress: "/Common/192.0.2.2" };
export function readExactTCP(signal: AbortSignal): Promise<TCPSample> {
  return tmsh.listenerTCPConnection(tcpExpected, tcpQuery, tcpScope, { ...settings, signal });
}
export function readSyncTCP(): TCPSample {
  return new SyncTmshDriver(Connection.shellOverRest(https)).exactTCPConnection(
    tcpExpected, tcpQuery, { ...syncSettings, timeout: 500 },
  );
}
// @ts-expect-error: each endpoint is a parsed Endpoint, not arbitrary text.
void (() => tmsh.exactTCPConnection(tcpExpected, { ...tcpQuery, listener: "192.0.2.2%0:443" }));
void (() => new SyncTmshDriver(Connection.shellOverRest(https)).listenerTCPConnection(
  // @ts-expect-error: a sync TCP read takes no signal.
  tcpExpected, tcpQuery, tcpScope, { signal: AbortSignal.timeout(1) },
));

const members: TmshCommand = {
  verb: "modify", component: "ltm pool", name: "/Common/web",
  arguments: ["members", "add", ["192.0.2.1:80", ["description", "web 1"]], "password", new SecretToken("probe")],
};
const toFile: TmshCommand = { verb: "save-to-file", query: { action: "show", component: "sys connection" }, file: "connections" };
export async function changeThroughTmsh(signal: AbortSignal): Promise<string | undefined> {
  const query = { component: "ltm pool", pattern: "/Common/w*", withoutDefaults: true };
  const output: TmshOutput = await tmsh.read(query, { ...settings, signal });
  const writer: TmshWriter = tmsh.writer({ limitMs: 90_000, ...settings });
  await writer.transaction([members], "validate");
  await writer.run({ verb: "reboot" });
  const changed: boolean = await writer.edit("ltm pool", "/Common/web", "apply", (text) => text);
  return changed ? await writer.run(toFile) : output.entries?.[0]?.settings[0]?.[1];
}
// @ts-expect-error: reboot has no component.
export const reboot: TmshCommand = { verb: "reboot", component: "sys" };

// The sync entry gives the result, and takes a limit in place of a signal.
export function changeWithoutPromises(): string {
  const { status } = new SyncRestDriver(https).route("/mgmt/tm/sys/version").get({}, { ...syncSettings, timeout: 500 });
  const writer = new SyncTmshDriver(Connection.shellOverRest(https)).writer(syncSettings);
  return `${status} ${writer.run({ verb: "reboot" })}`;
}
// @ts-expect-error: the sync entry takes no async function.
void (() => new SyncRestDriver(https).sampleConnections(443, settings));
// @ts-expect-error: a sync read takes no signal.
void (() => new SyncRestDriver(https).sampleConnections(443, { signal: AbortSignal.timeout(1) }));

const flow: ConnectionLookup = { endpoints: { translatedSource: { ip: "192.0.2.5", routeDomain: 0 }, origin: { port: 8443 } }, maxRows: 25 };
export const pendingFlow = (signal: AbortSignal): Promise<ConnectionLookupSample> => rest.lookupConnections(flow, { signal });
export const scopedBytes = (): bigint | null => new SyncRestDriver(https).lookupConnections(flow).connections[0].clientLeg.bytesReceived;
// @ts-expect-error: a route domain requires an IP address.
void (() => rest.lookupConnections({ endpoints: { client: { routeDomain: 7 } }, maxRows: 25 }));
// @ts-expect-error: the sync lookup takes no signal.
void (() => new SyncRestDriver(https).lookupConnections(flow, { signal: AbortSignal.timeout(1) }));
const historyQuery: RrdQuery = {
  dataset: "connections", start: new Date(1_700_000_000_000),
  end: new Date(1_700_000_110_000), resolutionSeconds: 30,
};
export async function readHistory(signal: AbortSignal): Promise<number | null | undefined> {
  const sample: RrdSample = await rest.rrdHistory(historyQuery, { ...settings, signal });
  return sample.rows[0]?.values[0];
}
export function readHistoryWithoutPromises(): RrdSample {
  return new SyncRestDriver(https).rrdHistory(historyQuery, { ...syncSettings, timeout: 500 });
}
// @ts-expect-error: an RRD dataset is one of the fixed BIG-IP datasets.
void (() => rest.rrdHistory({ ...historyQuery, dataset: "/var/rrd/custom" }));
// @ts-expect-error: the synchronous read takes a timeout instead of a signal.
void (() => new SyncRestDriver(https).rrdHistory(historyQuery, { signal: AbortSignal.timeout(1) }));

const custom = new RestDriver(Connection.exchange(new Exchange(({ method, target, headers, body }) =>
  fetch(new URL(target, "https://bigip"), { method, headers: { ...headers, authorization: "fixture" }, body }))));
void new Exchange(() => ({ status: 200, headers: { "set-cookie": ["a=1", "b=2"], age: undefined }, body: "{}" }));
export async function readThroughOwnExchange(): Promise<string> {
  const { timing } = await custom.sampleRuleTiming("/Common/redirect");
  const { status } = await custom.route("/mgmt/tm/sys/version").get();
  return `${timing.path} ${status}`;
}
// @ts-expect-error: the result is a Promise.
void (() => rest.route("/mgmt/tm/sys/version").get().status);
// @ts-expect-error: an answer has a status.
void new Exchange(() => ({ body: "{}" }));

export function preview(manifest: DesiredManifest): string {
  return new EstateFixture(manifest).preview()[0].action;
}

export function deploy(manifest: DesiredManifest): string | undefined {
  const estate = new EstateFixture(manifest, { agents: { east: map } });
  const check = estate.check();
  if (!check.ready) return check.blockers[0]?.id?.path?.name;
  return estate.deploy().observed[0]?.id.path?.partition;
}

export async function connected(manifest: DesiredManifest): Promise<boolean> {
  const estate = new Estate(manifest, { east: rest, west: new ArchiveDriver(Connection.file("west.scf")) }, settings);
  // @ts-expect-error: a connected estate only reads.
  void (() => estate.deploy());
  const { steps, diagnostics } = await estate.preview();
  return diagnostics.length === 0 && steps.every(step => step.action === "already_satisfied");
}

export function rehearse(manifest: DesiredManifest): boolean {
  const result = new EstateFixture(manifest, { reject: manifest.publication }).rehearse();
  return result.writes.some(write => write.restoring && write.object.path?.partition === "Common");
}

export function rewire(manifest: DesiredManifest, ingress: Record<string, Ingress>): ReleasePlan {
  return planRelease({
    topology: manifest, blueRevision: "blue", greenRevision: "green", ingress, rollout: { strategy: "blue_green" },
  });
}

declare const caFile: string | undefined;
Connection.https("bigip.example:443", "deploy", { caFile });
// @ts-expect-error: the authorities are PEM text
Connection.https("bigip.example:443", "deploy", { caPem: new Uint8Array() });

export function persistenceTypes(device: import("bigip-control").Device, blocking: import("bigip-control/sync").Device) {
  const query: import("bigip-control").PersistenceQuery = {
    by: "poolMember", pool: "/Tenant/App/web", ip: "2001:db8::1", routeDomain: 0, port: 8443,
  };
  const asynchronous: Promise<import("bigip-control").PersistenceCount> =
    device.persistenceCount(query, { signal: AbortSignal.timeout(100) });
  const result: import("bigip-control/sync").PersistenceCount = blocking.persistenceCount(query, { timeout: 100 });
  // @ts-expect-error Pool member observations require a port.
  void (() => device.persistenceCount({ by: "poolMember", pool: "/Tenant/App/web", ip: "::1" }));
  // @ts-expect-error A node-address selector takes no pool or port.
  void (() => device.persistenceCount({ by: "node", ip: "::1", pool: "/Tenant/App/web", port: 443 }));
  // @ts-expect-error A synchronous read uses a timeout instead of an AbortSignal.
  void (() => blocking.persistenceCount(query, { signal: AbortSignal.timeout(100) }));
  const records: bigint = result.records;
  return { asynchronous, records };
}

export function exportArchive(
  device: AsyncDevice, origin: RrdArchiveOrigin, request: RrdArchiveRequest, provider: RrdArchiveProvider,
  signal: AbortSignal,
): Promise<RrdArchive> {
  return device.rrdArchive(request, origin, provider, { signal });
}

export function exportSyncArchive(
  device: SyncDevice, origin: RrdArchiveOrigin, request: RrdArchiveRequest, provider: SyncRrdArchiveProvider,
): RrdArchive {
  return device.rrdArchive(request, origin, provider, { timeout: 500 });
}

export function checkArchiveEntryTypes(
  device: SyncDevice, origin: RrdArchiveOrigin, request: RrdArchiveRequest, provider: RrdArchiveProvider,
): void {
  // @ts-expect-error: a blocking device requires a synchronous provider.
  void device.rrdArchive(request, origin, provider);
}

export function compareShop(device: import("bigip-control").Device, document: string): Promise<void> {
  const draft: import("bigip-control").Draft = device.workloads.as3(document, { tenant: "Shop", owner: "payments", requestId: "shop" });
  // @ts-expect-error: an AS3 draft requires the exact tenant.
  void (() => device.workloads.as3(document, { owner: "payments", requestId: "shop" }));
  return draft.compare();
}

export function compareShopSync(device: import("bigip-control/sync").Device, document: string): void {
  using draft = device.workloads.as3(document, { tenant: "Shop", owner: "payments", requestId: "shop" });
  draft.compare({ timeout: 500 });
}
