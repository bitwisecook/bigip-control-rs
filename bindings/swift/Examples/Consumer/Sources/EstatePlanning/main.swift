// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipApplication
import BigipDriver
import BigipErrors
import BigipEstate
import BigipTransport
import Foundation

let paths = Array(CommandLine.arguments.dropFirst())
guard paths.count == 3 else {
    throw BigipError.invalidArgument("give the release document, estate fixture and saved SCF")
}

// Plan the release before opening any driver.
let release = try Data(contentsOf: URL(fileURLWithPath: paths[0]))
let plan = try ReleasePlan(document: Array(release))
print("Application \(plan.application) from \(plan.blueRevision) to \(plan.greenRevision)")
for stage in plan.stages {
    let phase = stage.promotion ? "promotion" : "canary"
    print("Stage \(stage.number) \(phase)")
    for allocation in stage.allocations {
        let weights = allocation.after.map { "\($0.object.name) \($0.basisPoints)" }
        print("  \(allocation.site): \(weights.joined(separator: ", "))")
    }
}

// Extract the manifest from the shared rehearsal file. Open only the east
// archive. The DNS authority has no driver in this fixture.
let source = try Data(contentsOf: URL(fileURLWithPath: paths[1]))
guard let fixture = try JSONSerialization.jsonObject(with: source) as? [String: Any],
    let manifest = fixture["manifest"]
else {
    throw BigipError.invalidArgument("the rehearsal file needs a manifest")
}
let document = try JSONSerialization.data(withJSONObject: manifest)
let estate = Estate(manifest: Array(document))
let archive = try ArchiveDriver(.file(paths[2]), format: .scf)
let preview = try await estate.preview(drivers: ["east": archive])

// Report each action and each failed read. The preview applies no changes.
for step in preview.steps {
    print("\(step.action) \(step.object.authority) \(step.object.name)")
}
for diagnostic in preview.diagnostics {
    print("\(diagnostic.object.authority) \(diagnostic.object.name): \(diagnostic.message)")
}
