// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "../adaptor/native.mjs";

export { Estate, EstateFixture, EstateObjectId, estateSecrets } from "./estate.mjs";
export type {
  Authority, DeploymentCheck, DeploymentOutcome, DesiredManifest, EstateFixtureOptions, EstateObject, EstatePlanStep,
  EstatePreviewStep, Manifest, ReadDiagnostic, ServingPath,
} from "./estate.mjs";
