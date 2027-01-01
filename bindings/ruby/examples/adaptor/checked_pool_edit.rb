# SPDX-License-Identifier: MIT

require "bigip"

# Make a pool with one member, and open an adaptor on it. The device is only in memory.
member = "/Common/node:80"
fixture = BigIP::FixtureDevice.with_pool("/Common/web", [[member, 2]])
adaptor = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(BigIP::Connection.fixture(fixture)) })
device = adaptor.device("site")
key = device.key("ltm/pool", "/Common/web")
pool_type = BigIP::Model::Ltm::Pool
# Read the ratio from the device, with the class of the pool.
ratio = -> { device.load(key).fetch(pool_type, key.name).members.fetch(member).ratio }

# Put the new ratio in the draft. Then read the present state for the preview.
transaction = device.transaction(request_id: "fixture-member-ratio")
transaction.set(key, ["members", member, "ratio"], 5)
transaction.load
# The preview is ready, and the device keeps the old ratio.
preview = transaction.preview
abort "expected a ready draft and unchanged device" unless preview.ready? && ratio.call == 2

# Commit the change. The run records it in the journal.
outcome = transaction.commit
run = adaptor.run(outcome.run.id)
changed = ratio.call
abort "expected one committed member change" unless outcome.committed? && changed == 5

# Revert the change. The device has the first ratio again.
outcome.revert
restored = ratio.call
abort "expected the original member ratio" unless restored == 2
puts [preview.ready?, run.status.state, changed, restored].join(" ")
