// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.application.Application;

/**
 * Shows the plan that moves an application from its blue version to its green version. The program reads
 * the release from a JSON file. It does not connect to a device.
 */
public class BigipRollout {
    public static void main(String[] args) {
        if (args.length != 1) {
            System.err.println("usage: BigipRollout RELEASE.json");
            System.exit(2);
        }
        try {
            // Read the release, and make the plan. A mistake in the file gives an exception.
            var plan = Application.plan(Path.of(args[0]));
            System.out.printf("application %s from %s to %s%n", plan.application(), plan.blueRevision(), plan.greenRevision());
            // A stage moves a part of the traffic. A canary stage moves a small part, and the promotion moves
            // all of it.
            for (var stage : plan.stages()) {
                // Show how each site divides its traffic before and after the stage. 10000 basis points are
                // all the traffic.
                for (var allocation : stage.allocations()) {
                    System.out.printf("stage %d %s %s %s before", stage.number(), stage.promotion() ? "promotion" : "canary",
                        allocation.site(), allocation.ingress().name());
                    for (var target : allocation.before()) {
                        System.out.printf(" %s:%d", target.object().name(), target.basisPoints());
                    }
                    System.out.print(" after");
                    for (var target : allocation.after()) {
                        System.out.printf(" %s:%d", target.object().name(), target.basisPoints());
                    }
                    System.out.println();
                }
                // Show the steps of the stage. A step waits for each of the steps that it requires.
                for (var step : stage.steps()) {
                    System.out.printf("step %d %s %s %s", stage.number(), step.activation() ? "activate" : "prepare",
                        step.object().authority(), step.object().name());
                    for (var dependency : step.prerequisites()) {
                        System.out.printf(" requires %s %s", dependency.authority(), dependency.name());
                    }
                    System.out.println();
                }
            }
        } catch (IOException | IllegalArgumentException error) {
            System.err.println(error.getMessage());
            System.exit(1);
        }
    }
}
