# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

ENV["PATH"] = ""
require "bigip"

def check(condition, message)
  raise message unless condition
end

def refused(code)
  yield
  raise "expected #{code}"
rescue BigIP::Error => error
  raise unless error.code == code
  error
end

association = BigIP::WorkloadAssociations
requests = 0
exchange = BigIP::Exchange.new do |_request|
  requests += 1
  raise "workload lookup must not issue a device request"
end
driver = BigIP::RestDriver.new(BigIP::Connection.exchange(exchange))
adaptor = BigIP::Adaptor.open({"east" => driver, "west" => driver})
estate = adaptor.estate
pool = adaptor.device("east").key("ltm/pool", "/Tenant/pool")
member = pool.part("ltm/pool/members", "/Tenant/a:443")
object = association::ObjectId.new(authority: "east", key: member)
other = association::ObjectId.new(authority: "west", key: member)
workload = association::WorkloadId.new(provider: "registry", name: "checkout")
match = association::Match.new(workload: workload, object: object)
candidate = association::Match.new(workload: workload, object: other, ambiguity: "two owners")
catalogue = association::Source.new(source: "registry", revision: "r7", matches: [match, candidate])
partial = association::Source.new(source: "discovery", partial_reason: "offline", matches: [])
caller_thread = Thread.current

report = estate.workload_associations(workload) do |lookup|
  check(Thread.current.equal?(caller_thread), "resolver thread")
  check(lookup == workload && lookup.frozen?, "workload selector")
  empty = estate.workload_associations(lookup) { [] }
  check(empty.sources.empty?, "empty nested report")
  [catalogue, partial]
end
check(estate.is_a?(BigIP::Adaptor::ConnectedEstate), "estate layer")
check(report.lookup == workload && report.sources.length == 2, "workload report")
by_name = report.sources.to_h { |entry| [entry.source, entry] }
check(by_name["registry"] == catalogue && by_name["discovery"] == partial, "source evidence")
check(report.frozen? && report.sources.frozen? && by_name["registry"].matches.frozen?, "frozen report")
check(by_name["registry"].matches.all?(&:frozen?), "frozen relationships")

reverse = estate.workload_associations(object) do |lookup|
  check(lookup == object && lookup.key.parent == pool, "object selector including parent")
  [association::Source.new(source: "registry", revision: "r7", matches: [match])]
end
check(reverse.lookup == object && reverse.sources.first.matches == [match], "reverse lookup")
check(!reverse.lookup.key.equal?(member), "report owns the copied key")

foreign = association::ObjectId.new(authority: "unregistered", key: member)
refused("bigip.adaptor.authority") do
  estate.workload_associations(foreign) { raise "foreign lookup reached resolver" }
end
refused("bigip.observation.invalid") { estate.workload_associations(object) { [catalogue] } }
refused("bigip.observation.invalid") { estate.workload_associations(workload) { [catalogue, catalogue] } }
outside = association::Match.new(workload: workload, object: foreign)
refused("bigip.adaptor.authority") do
  estate.workload_associations(workload) do
    [association::Source.new(source: "registry", revision: "r7", matches: [outside])]
  end
end

cause = IOError.new("private resolver message")
error = refused("bigip.observation.invalid") { estate.workload_associations(workload) { raise cause } }
check(error.cause.equal?(cause) && !error.message.include?(cause.message), "original Ruby error cause")
error = refused("bigip.observation.invalid") { estate.workload_associations(workload) { nil } }
check(error.cause.is_a?(TypeError), "malformed resolver answer")

tag = Object.new
value = catch(tag) { estate.workload_associations(workload) { throw(tag, :returned) } }
check(value == :returned, "Ruby nonlocal control flow")

begin
  estate.workload_associations(workload, timeout: 0.02) do
    sleep 0.06
    [catalogue]
  end
  raise "late evidence was accepted"
rescue BigIP::WaitTimeoutError
  # The caller thread returns from its resolver before the SDK reports timeout.
end
ready = Queue.new
worker = Thread.new do
  begin
    estate.workload_associations(workload) do
      ready << true
      sleep
    end
  ensure
    ready << :left
  end
end
check(ready.pop == true, "resolver never started")
worker.kill
check(worker.join(2) && ready.pop == :left, "interrupted resolver did not unwind")
check(estate.workload_associations(workload) { [] }.sources.empty?, "lookup after interruption")
check(requests.zero?, "unexpected device requests")
estate = adaptor = nil
GC.start
check(reverse.lookup.key.parent.name == "/Tenant/pool", "key survives estate collection")
puts "Ruby workload associations: ok"
