// SPDX-License-Identifier: MIT

import {
  ArchiveDriver, ChainSecretResolver, CustomRestDriver, DotEnvSecretResolver, EnvSecretResolver, RestDriver, SecretAgent,
  SecretError, SecretToken, createClient,
  type Adaptor, type DesiredManifest, type Endpoint, type NativeMonitorPolicy, type ObjectLink, type Pool,
  type PoolMember, type ReleasePlan, type SecretLookup, type SecretResolver, type SecretResolverFunction,
  type SecretState, type TmshCommand, type TmshOutput, type TmshWriter,
} from "../index.mjs";
import type { BrowserArchive } from "../browser.mjs";

const client = createClient();
const parsedEndpoint: Endpoint = client.endpoint("/Common/App/[2001:db8::1%0]:any");
const routeDomain: number | null = parsedEndpoint.routeDomain;
void routeDomain;
const policy: NativeMonitorPolicy = client.monitorPolicy("min 1 of { /Common/tcp /Common/https }");
const monitorPath: string = policy.monitors[0].folder.path;
void monitorPath;
const adaptor = client.adaptor({ authority: "east", driver: new ArchiveDriver("checkout.scf") });
const virtual = adaptor.virtualServer("/Common/checkout");
const link: ObjectLink<Pool> | null = virtual.poolLink;
const address: Endpoint | null | undefined = link?.target.members[0]?.endpoint;

const map = client.secretMap({ sources: { vault: { kind: "vault", allow: [{ application: "a", locations: ["*"] }], port: 8200 } } });
const agent = new SecretAgent(map, { vault: async ({ settings, location }) => `${settings.address}${location}` });
export async function write(send: (body: Uint8Array) => Promise<void>): Promise<string | undefined> {
  try {
    using value = await agent.get("checkout", new SecretToken("kv/shop/probe", { source: "vault", version: "12" }));
    await send(value.revealBytes());
  } catch (error) {
    if (error instanceof SecretError && error.reason === "not_allowed") return error.message;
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
const connection = { host: "bigip", username: "deploy", password: "fixture" };
const appliance = client.adaptor({ authority: "east", driver: new RestDriver({ ...connection, secrets }) });
export const state: Promise<SecretState> =
  appliance.writeSecret("ltm monitor http", "/Common/probe", "password", new SecretToken("checkout-probe"));
export const driver = new RestDriver({ ...connection, secrets: agent.forApplication("checkout") });
// @ts-expect-error: the adaptor accepts a token and not a value.
void (() => appliance.writeSecret("ltm monitor http", "/Common/probe", "password", "value"));
// @ts-expect-error: a number is not a secret.
void new ChainSecretResolver(() => 5);
// @ts-expect-error: a browser cannot write a secret.
export type BrowserWrite = BrowserArchive["writeSecret"];
export const tokens: SecretToken[] | undefined = client.estate({} as DesiredManifest, { agents: { east: map } }).secrets().get("east");

// tmsh: a query gives an output, and each change gives a Promise.
const members: TmshCommand = {
  verb: "modify", component: "ltm pool", name: "/Common/web",
  arguments: ["members", "add", ["192.0.2.1:80", ["description", "web 1"]], "password", new SecretToken("probe")],
};
const toFile: TmshCommand = { verb: "save-to-file", query: { action: "show", component: "sys connection" }, file: "connections" };
export async function changeThroughTmsh(): Promise<string | undefined> {
  const output: TmshOutput = appliance.tmsh({ component: "ltm pool", pattern: "/Common/w*", withoutDefaults: true });
  const writer: TmshWriter = appliance.tmshWriter({ limitSeconds: 90 });
  await writer.transaction([members], "validate");
  await writer.run({ verb: "reboot" });
  const changed: boolean = await writer.edit("ltm pool", "/Common/web", "apply", (text) => text);
  return changed ? await writer.run(toFile) : output.entries?.[0]?.settings[0]?.[1];
}
// @ts-expect-error: reboot has no component.
export const reboot: TmshCommand = { verb: "reboot", component: "sys" };

// Each read with a driver of the user gives a Promise, and the types of the other drivers do not change.
const custom = new CustomRestDriver(({ method, target, headers, body }) =>
  fetch(new URL(target, "https://bigip"), { method, headers: { ...headers, authorization: "fixture" }, body }), { secrets });
void new CustomRestDriver(() => ({ status: 200, headers: { "set-cookie": ["a=1", "b=2"], age: undefined }, body: "{}" }));
const own: Adaptor<CustomRestDriver> = client.adaptor({ authority: "east", driver: custom });
export async function readThroughOwnDriver(): Promise<string[]> {
  const pool: Pool<CustomRestDriver> | null = await own.virtualServer("/Common/checkout").pool;
  const monitors = await pool?.monitors ?? [];
  const { timing } = await own.rule("/Common/redirect").sampleTiming();
  const { status } = await own.route("/mgmt/tm/sys/version").get();
  const members: PoolMember<CustomRestDriver>[] = await own.pool("/Common/web").members;
  const interval: number = await monitors[0].interval;
  return [`${timing.path} ${status} ${interval}`, ...members.map(({ name }) => name)];
}
export const plainAdaptor: Adaptor = appliance;
export const plainMembers: PoolMember[] = appliance.pool("/Common/web").members;
// @ts-expect-error: the result is a Promise.
void (() => own.pool("/Common/web").members.length);
// @ts-expect-error: an estate needs drivers of the library.
void (() => client.estate({} as DesiredManifest, { drivers: { east: custom } }));
// @ts-expect-error: a driver of the user is not a driver of the library.
export const wrongDriver: RestDriver = custom;
// @ts-expect-error: a driver of the library is not a driver of the user.
export const wrongCustom: CustomRestDriver = new RestDriver(connection);
// @ts-expect-error: an answer has a status.
void new CustomRestDriver(() => ({ body: "{}" }));

if (address) {
  const numericPort: number | null = address.port;
  void numericPort;
}

export function preview(manifest: DesiredManifest): string {
  return client.estate(manifest).preview().steps[0].action;
}

export function deploy(manifest: DesiredManifest): string | undefined {
  const estate = client.estate(manifest);
  const check = estate.check();
  if (!check.ready) return check.blockers[0]?.id?.path?.name;
  return estate.deploy().observed[0]?.id.path?.partition;
}

export function rehearse(manifest: DesiredManifest): boolean {
  const result = client.estate(manifest, { reject: manifest.publication }).rehearse();
  return result.writes.some(write => write.restoring && write.object.path?.partition === "Common");
}

export function rewire(manifest: DesiredManifest, blue: Pool, green: Pool): ReleasePlan {
  return client.planRelease({
    topology: manifest,
    blueRevision: "blue",
    greenRevision: "green",
    ingress: { east: { listener: virtual.id, blue: blue.id, green: green.id } },
    rollout: { strategy: "blue_green" },
  });
}
