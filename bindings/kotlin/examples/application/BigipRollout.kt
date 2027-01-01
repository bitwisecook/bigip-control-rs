// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.kotlin.application.Application
import java.nio.file.Files
import java.nio.file.Path

// Plan the move of an application from its old version (blue) to its new version (green). The
// program reads a file. It connects to no device and changes nothing.
fun main(args: Array<String>) {
    require(args.size == 1) { "usage: BigipRollout RELEASE.json" }
    val plan = Application.plan(Files.readAllBytes(Path.of(args.single())))
    println("application ${plan.application()} from ${plan.blueRevision()} to ${plan.greenRevision()}")
    // A blue/green release has one stage, and a canary has more. The last stage is the promotion.
    for (stage in plan.stages()) {
        val number = stage.number()
        val kind = if (stage.promotion()) "promotion" else "canary"
        // Show how much traffic each version gets before and after the stage. 10000 is all the
        // traffic.
        for (allocation in stage.allocations()) {
            val before = allocation.before().joinToString(" ") { "${it.`object`().name()}:${it.basisPoints()}" }
            val after = allocation.after().joinToString(" ") { "${it.`object`().name()}:${it.basisPoints()}" }
            println("stage $number $kind ${allocation.site()} ${allocation.ingress().name()} before $before after $after")
        }
        // Show the changes of the stage in their order. A step must wait for the steps that it
        // requires.
        for (step in stage.steps()) {
            val identity = step.`object`()
            val action = if (step.activation()) "activate" else "prepare"
            val prerequisites = step.prerequisites().joinToString("") { " requires ${it.authority()} ${it.name()}" }
            println("step $number $action ${identity.authority()} ${identity.name()}$prerequisites")
        }
    }
}
