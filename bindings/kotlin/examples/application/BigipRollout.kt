// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.kotlin.application.Application
import java.nio.file.Files
import java.nio.file.Path

fun main(args: Array<String>) {
    require(args.size == 1) { "usage: BigipRollout RELEASE.json" }
    val plan = Application.plan(Files.readAllBytes(Path.of(args.single())))
    println("application ${plan.application()} from ${plan.blueRevision()} to ${plan.greenRevision()}")
    for (stage in plan.stages()) {
        val number = stage.number()
        val kind = if (stage.promotion()) "promotion" else "canary"
        for (allocation in stage.allocations()) {
            val before = allocation.before().joinToString(" ") { "${it.`object`().name()}:${it.basisPoints()}" }
            val after = allocation.after().joinToString(" ") { "${it.`object`().name()}:${it.basisPoints()}" }
            println("stage $number $kind ${allocation.site()} ${allocation.ingress().name()} before $before after $after")
        }
        for (step in stage.steps()) {
            val identity = step.`object`()
            val action = if (step.activation()) "activate" else "prepare"
            val prerequisites = step.prerequisites().joinToString("") { " requires ${it.authority()} ${it.name()}" }
            println("step $number $action ${identity.authority()} ${identity.name()}$prerequisites")
        }
    }
}
