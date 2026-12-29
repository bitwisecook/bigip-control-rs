// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

/**
 * The installed Declarative Onboarding (DO) extension and its schema range.
 *
 * @param version extension version
 * @param schemaCurrent most recent supported declaration schema
 * @param schemaMinimum earliest supported declaration schema
 */
public record OnboardingExtension(String version, String schemaCurrent, String schemaMinimum) {}
