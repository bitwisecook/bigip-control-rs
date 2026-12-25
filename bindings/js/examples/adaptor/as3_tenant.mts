// SPDX-License-Identifier: MIT

// Show what AS3 changes for one tenant, and deploy the tenant.
//
// The program needs a BIG-IP with AS3, and the account of an administrator. Without --apply, it changes no object of
// the tenant. With --apply, it changes the device. It needs BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD in the
// environment.
//
//     node as3_tenant.mts declaration.json Shop --apply

import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { Adaptor, BigipError, Connection, RestDriver } from "bigip-control";

const [file, tenant, option, ...extra] = process.argv.slice(2);
if (!file || !tenant || extra.length !== 0 || (option !== undefined && option !== "--apply")) {
  throw new Error("usage: as3_tenant DECLARATION TENANT [--apply]");
}
const { BIGIP_HOST: host, BIGIP_USERNAME: account, BIGIP_PASSWORD: password } = process.env;
if (!host || !account || password === undefined) {
  throw new Error("supply BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD");
}

// Read the declaration from the file. A secret must be a token, for example {"secret": "probe", "version": "1"}.
const declaration = readFileSync(file, "utf8");

// Connect to the device with HTTPS. The library asks for the password only when it logs in.
const driver = new RestDriver(Connection.https(host, account));
const adaptor = await Adaptor.open({ site: driver }, { credentials: () => password });
try {
  // Draft the deployment of one tenant. AS3 owns the full partition of the tenant. The owner is the name of your
  // application. No other owner can change the partition after this. A program that must continue after a crash
  // keeps its request ID.
  const change = adaptor.device("site").workloads.as3(declaration, {
    tenant, owner: "example-shop", requestId: randomUUID(),
  });

  // Compare the declaration with the device. AS3 changes no object of the tenant. AS3 keeps a record of the
  // comparison, so the account must have permission to change the device.
  await change.compare();

  // Show each object that AS3 makes, changes or deletes. AS3 deletes an object that is in the partition and not in
  // the declaration.
  for (const { version, changes } of change.tenantReviews) {
    console.log("AS3", version);
    for (const { effect, key, onlySecrets } of changes) {
      // AS3 encrypts each secret again, so no comparison shows if a secret is another one.
      console.log(onlySecrets ? "can't compare the secret of" : effect, key.kind, key.name);
    }
  }

  // Show the reasons that stop the change, and the steps without an undo. A device that the laboratory did not test
  // gives the code bigip.qualify.capability.
  const { blockers, irreversible } = change.preview();
  for (const { code, message } of blockers) console.log(`stopped: ${code}: ${message}`);
  for (const step of irreversible) console.log("no undo:", step.reason);

  // Deploy the tenant. The library compares the stored declaration again before the request. A change of a different
  // program after the preview gives an error, and the device stays the same.
  if (option === "--apply") console.log("committed:", (await change.commit()).committed);
} catch (error) {
  if (!(error instanceof BigipError)) throw error;
  console.error(`${error.code}: ${error.message}`);
  process.exitCode = 1;
} finally {
  // Close the adaptor. The library then ends its session on the device.
  await adaptor.close();
}
