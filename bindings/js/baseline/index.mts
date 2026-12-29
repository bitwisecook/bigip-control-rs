// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The setup of a device, from `device.baseline`. It exports only types.

export type {
  Baseline, BaselineDrafts, BootVolume, FirstContact, LicenseStatus, NetworkChange, NetworkService, NetworkSettings,
  NetworkSettingsOf, OnboardingChanges, OnboardingDocument, OnboardingEntry, OnboardingExtension,
  OnboardingFieldChange, OnboardingPreview, OnboardingSideEffect, OnboardingTask, OnboardingValue,
  ProvisionLevel, Readiness, ReadinessFlags, SoftwareImage, SoftwareInventory, SoftwareRelease,
} from "./baseline.mjs";
