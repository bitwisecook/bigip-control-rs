// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import io.github.bitwisecook.bigip.errors.BigipException;

/**
 * Describes the proposed changes, their requirements and their effects before admission.
 *
 * <p>{@link Draft#preview()} uses the current draft and its loaded baseline. It returns
 * immediately without contacting BIG-IP or admitting a run. Check {@link #ready()} first.
 * An unread baseline can give {@code false} with an empty {@link #blockers()} list.
 * Inspect the requirements in {@link #json()}, use {@link Transaction#load()} or
 * {@link AsyncTransaction#load()}, then preview again.
 *
 * <p>Correct any reported blockers before proceeding. A ready preview lets you proceed to
 * qualification. {@link Transaction#qualify()} can read current device evidence.
 * {@link AsyncTransaction#qualify()} returns a future for the same check. Qualification
 * does not apply the proposed changes.
 *
 * <p id="preview-decision-diagram">
 * <a href="../../../../../../bindings/java/docs/errors.html#java-preview-error-states">
 * <img src="../../../../../../docs/design/diagrams/error-execution-state.svg" alt="Load missing evidence or correct blockers before admitting a run">
 * </a></p>
 *
 * <p><a href="../../../../../../python-api/glossary.html#term-Preview">Preview</a> ·
 * <a href="../../../../../../python-api/glossary.html#term-Baseline">Baseline</a> ·
 * <a href="../../../../../../docs/design/execution-timelines.html#preview-and-qualification">Preview and qualification</a></p>
 *
 * <h2 id="preview-decision-example">Check why a draft is not ready</h2>
 * <p>Inspect a drafted change before loading its baseline. The
 * <a href="../../../../../../bindings/java/docs/errors.html#java-preview-decision-example">complete Java example</a>
 * loads the baseline and checks a separate blocked draft. It sends no writes.</p>
 *
 * {@snippet :
 * var preview = tx.preview(); // @link substring="preview()" target="Draft#preview()"
 * if (!preview.ready()) { // @link substring="ready()" target="#ready()"
 *     System.out.println(preview.json()); // @link substring="json()" target="#json()"
 *     System.out.println(preview.blockerCodes()); // @link substring="blockerCodes()" target="#blockerCodes()"
 * }
 * }
 *
 * @param digest digest that a stored preview and an approval name
 * @param ready true when nothing blocks the change
 * @param json whole preview as JSON: changes, units, requirements and blockers
 * @param changes each change
 * @param blockers each reason why the change cannot go
 * @param irreversible each step that has no inverse, with code {@code bigip.preview.irreversible}
 *     and the reason as its message. The JSON gives the target of each
 * @param inPlace each owner that traffic uses and that changes in place, before the switch, with
 *     code {@code bigip.activation.in-place} and the effect as its message
 * @param warnings what the plan cannot check and the program should, with the advice as its message.
 *     The JSON gives the target of each. A warning blocks nothing
 * @param groups each ordered group, in order. It is empty when one driver carries the whole change
 *     as one switch. A commit refuses groups until {@link Draft#acceptOrdered}
 */
public record Preview(String digest, boolean ready, String json, List<Change> changes,
                      List<BigipException> blockers, List<BigipException> irreversible,
                      List<BigipException> inPlace, List<BigipException> warnings, List<Group> groups) {
    /** Keeps immutable copies. */
    public Preview {
        Objects.requireNonNull(digest, "digest");
        Objects.requireNonNull(json, "json");
        changes = List.copyOf(changes);
        blockers = List.copyOf(blockers);
        irreversible = List.copyOf(irreversible);
        inPlace = List.copyOf(inPlace);
        warnings = List.copyOf(warnings);
        groups = List.copyOf(groups);
    }

    /**
     * One ordered group: the objects that one driver changes in its own native transaction.
     *
     * @param driver driver, such as {@code tmsh}
     * @param keys each object of the group, in order
     */
    public record Group(String driver, List<Key> keys) {
        /** Keeps an immutable copy. */
        public Group {
            Objects.requireNonNull(driver, "driver");
            keys = List.copyOf(keys);
        }
    }

    /** {@return the code of each blocker} */
    public List<String> blockerCodes() { return blockers.stream().map(BigipException::code).toList(); }
}
