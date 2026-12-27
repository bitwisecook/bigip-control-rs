// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Loads BIG-IP observations and makes checked changes through an authority's drivers.
 *
 * <p>Use the <a href="../../../../../../docs/design/estate-definition.html">estate definition</a>
 * to map placements to authorities. Open {@link Adaptor#open(java.util.Map) Adaptor.open} with a
 * driver or ordered driver list for each authority. {@link Adaptor#device(String)} selects one
 * authority without reading the source.
 *
 * <p id="java-adaptor-package-layers">
 * <a href="../../../../../../docs/design/layers.html#control-layer-diagram">
 * <img src="../../../../../../docs/guides/control-layers.svg" alt="The adaptor connects the model to its driver and transport">
 * </a></p>
 *
 * <h2 id="java-adaptor-package-first-read">Load a listener from a saved archive</h2>
 * <p>The complete {@code BigipArchive} example opens a saved SCF with an
 * {@link io.github.bitwisecook.bigip.driver.ArchiveDriver}. It uses try-with-resources to close
 * the adaptor. Closing it releases the adaptor handle. Devices, drafts and runs it returned
 * keep their own handles until released. The view keeps its observations.
 *
 * <p>The excerpt reads the listener and follows its default pool, monitors and rules.
 * The typed lookup uses the returned view without reading the source again.
 *
 * {@snippet file="adaptor/BigipArchive.java" region="loadSavedListener"}
 *
 * <p>The fixture reports {@code 2001:db8::10%0.443} and {@code /Tenant/App/backend}.
 * <a href="../../../../../../bindings/java/docs/getting-started.html#read-a-saved-listener-and-tls-association">Run the complete saved listener example</a>.
 * It uses a local file and needs no device connection.
 *
 * <h2 id="java-adaptor-package-call-state">Choose a call style and inspect its state</h2>
 * <ul>
 * <li>{@link Device#load(LoadOptions)} waits for a source read.
 * {@link AsyncDevice#load(LoadOptions)} returns a {@link BigipFuture} for that read.
 * The result in both forms is a {@link View}.</li>
 * <li>{@link Device#transaction()} creates a local draft.
 * {@link Transaction#load()} reads its baseline and {@link Draft#preview()} uses that evidence
 * to show what the draft proposes.</li>
 * <li>{@link Transaction#submit()} returns a {@link Run} after admission.
 * {@link Transaction#commit()} also waits for its {@link Outcome}.
 * {@link AsyncTransaction#submit()} and {@link AsyncTransaction#commit()} return futures for
 * the same stages. {@link Transaction#prepare()} returns a {@link Prepared} handle that holds
 * its locks until commit, stop, close or its hold limit.</li>
 * <li>{@link Run#status()} reads the journal. {@link Run#outcome()} can continue an admitted run.
 * Keep the original run ID if a caller wait ends or the device reply is uncertain.</li>
 * </ul>
 *
 * <p>A blocking wait parks a virtual thread. To handle cancellation and recover the same run,
 * use the <a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">Java lost-reply fixture</a>
 * and the <a href="../../../../../../docs/design/async-calls.html#run-admission-and-caller-waits">admission and wait contract</a>.
 * Inspect {@link io.github.bitwisecook.bigip.errors.BigipException} for a stable error code.
 * An absent optional value is an empty {@link java.util.Optional}.
 *
 * <p>{@link Estate} compares an estate with the drivers of its authorities.
 */
package io.github.bitwisecook.bigip.adaptor;
