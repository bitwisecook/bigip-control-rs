# SPDX-License-Identifier: MIT

require "bigip"

pool_name = "/P/checkout"
member = "/P/web1:8443"
fixture = BigIP::FixtureDevice.with_pool(pool_name, [[member, 2]])
fixture.add_portal("/P/portal")
adaptor = BigIP::Adaptor.open({ "site" => BigIP::RestDriver.new(BigIP::Connection.fixture(fixture)) })
device = adaptor.device("site")
pool = device.key("ltm/pool", pool_name)
item = device.key("apm/policy/policy-item", "/P/portal_ent")
draft = ->(id, caption, ratio) do
  transaction = device.transaction(request_id: id)
  transaction.set(item, ["caption"], caption)
  transaction.set(pool, ["members", member, "ratio"], ratio)
  transaction
end

prepared = draft.call("fixture-switch", "Begin", 7).prepare
abort "expected a held change" unless prepared.preview.ready? && prepared.run.status.state == "prepared"
abort "expected the original pool ratio" unless fixture.ratio(pool_name, member) == 2
outcome = prepared.commit
abort "expected the same run to commit" unless outcome.committed? && outcome.run.id == prepared.run.id
abort "expected the new pool ratio" unless fixture.ratio(pool_name, member) == 7

stopped = draft.call("fixture-stop", "Again", 3).prepare.stop
abort "expected a stop before the switch" unless stopped.state == "stopped" && fixture.ratio(pool_name, member) == 7
puts "prepared 2 committed 7 stopped 7"
