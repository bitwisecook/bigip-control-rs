# SPDX-License-Identifier: MIT

require "bigip"

member = "/Common/node:80"
fixture = BigIP::FixtureDevice.with_pool("/Common/web", [[member, 2]])
adaptor = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(BigIP::Connection.fixture(fixture)) })
device = adaptor.device("site")
key = device.key("ltm/pool", "/Common/web")
pool_type = BigIP::Model::Ltm::Pool
ratio = -> { device.load(key).fetch(pool_type, key.name).members.fetch(member).ratio }

transaction = device.transaction(request_id: "fixture-member-ratio")
transaction.set(key, ["members", member, "ratio"], 5)
transaction.load
preview = transaction.preview
abort "expected a ready draft and unchanged device" unless preview.ready? && ratio.call == 2

outcome = transaction.commit
run = adaptor.run(outcome.run.id)
changed = ratio.call
abort "expected one committed member change" unless outcome.committed? && changed == 5

outcome.revert
restored = ratio.call
abort "expected the original member ratio" unless restored == 2
puts [preview.ready?, run.status.state, changed, restored].join(" ")
