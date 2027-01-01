// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import type { Adaptor, AssociationLookup, AssociationReport, AssociationResolver, WorkloadId } from "bigip-control";
import type { Adaptor as SyncAdaptor, AssociationResolver as SyncResolver } from "bigip-control/sync";

declare const adaptor: Adaptor;
declare const sync: SyncAdaptor;
const id: WorkloadId = { provider: "registry", name: "checkout" };
const lookup: AssociationLookup = { by: "workload", workload: id };
const resolver: AssociationResolver = async input => {
  if (input.by === "object") input.object.key.parent;
  return [{ source: "registry", revision: "rev-1", associations: [] }];
};
const syncResolver: SyncResolver = () => [];
const report: AssociationReport = await adaptor.estate().workloadAssociations(lookup, resolver);
const reverse: AssociationReport = sync.estate().workloadAssociations(lookup, syncResolver);
void [report, reverse];

// @ts-expect-error a sync lookup cannot accept an async resolver
sync.estate().workloadAssociations(lookup, resolver);
