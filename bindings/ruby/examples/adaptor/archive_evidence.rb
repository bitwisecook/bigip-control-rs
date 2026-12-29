# SPDX-License-Identifier: MIT

require "bigip"

source = BigIP::Connection.file("fixtures/archive-objects.scf")
adaptor = BigIP::Adaptor.open({ "snapshot" => BigIP::ArchiveDriver.new(source, format: :scf) })
device = adaptor.device("snapshot")
key = device.key("ltm/virtual", "/Tenant/App/checkout")
view = device.load(key, follow: ["default_pool"])
observation = view.observation(key)
listener = view.fetch(BigIP::Model::Ltm::Virtual, "/Tenant/App/checkout")
abort "expected the saved listener with its pool" unless observation&.present? && listener.default_pool

puts [device.authority, observation.presence, listener.default_pool.name].join(" ")
