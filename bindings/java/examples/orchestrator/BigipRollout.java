// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.application.Application;

public class BigipRollout {
    public static void main(String[] args) {
        if (args.length != 1) {
            System.err.println("usage: BigipRollout RELEASE.json");
            System.exit(2);
        }
        try {
            var plan = Application.plan(Path.of(args[0]));
            System.out.printf("application %s from %s to %s%n", plan.application(), plan.blueRevision(), plan.greenRevision());
            for (var stage : plan.stages()) {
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
