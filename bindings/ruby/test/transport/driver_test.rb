# SPDX-License-Identifier: MIT

require "bigip"
require "json"
require "timeout"

SECRET = "sentinel-hunter2"
HEADERS = { "Content-Type" => "application/json", "Set-Cookie" => ["a=1", "b=\xE9".b] }.freeze
VERSION = JSON.generate(
  entries: { version: { nestedStats: { entries: { Version: { description: "21.1.0.1" },
                                                  Build: { description: "0.0.26" } } } } }
)

PROJECTED = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition" \
            "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"

# A device in memory that has one monitor.
class Device
  attr_accessor :before_answer, :status, :headers, :shown, :generation
  attr_reader :changes, :requests

  def initialize
    @headers = HEADERS
    @shown = "$M$ab$sealed"
    @changes = []
    @requests = []
    @generation = 9_007_199_254_740_993
  end

  def call(request)
    raise "the request has credentials" if request.headers.keys.any? { |name| name.casecmp?("authorization") }

    @requests << request
    before_answer&.call(request)
    case request.target
    when "/mgmt/tm/sys/version" then answer(200, VERSION)
    when "/mgmt/tm/cm/device" then answer(200, JSON.generate(items: [{ selfDevice: true, machineId: "lab" }]))
    when PROJECTED
      answer(200, JSON.generate(kind: "tm:ltm:monitor:http:httpcollectionstate", totalItems: 2, items: [
        { name: "probe", partition: "Common", fullPath: "/Common/probe", generation: generation, interval: 5 },
        { name: "probe-b", partition: "Common", fullPath: "/Common/probe-b", generation: 3, interval: 7 }
      ]))
    when "/mgmt/tm/ltm/pool?%24select=fullPath%2Cgeneration%2Cname%2Cpartition" \
      "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"
      answer(200, JSON.generate(kind: "tm:ltm:pool:poolcollectionstate", totalItems: 1, items: [
        { name: "back", partition: "Common", fullPath: "/Common/back", generation: 42 }
      ]))
    when "/mgmt/tm/ltm/monitor/http/~Common~probe"
      @changes << request.body.dup if request.method == "PATCH"
      monitor = { kind: "tm:ltm:monitor:http:httpstate", name: "probe", fullPath: "/Common/probe" }
      monitor[:password] = shown unless @changes.empty?
      answer(200, JSON.generate(monitor))
    else answer(404, JSON.generate(code: 404, message: "The requested object was not found."))
    end
  end

  private

  def answer(normal, body)
    [status || normal, headers, body]
  end
end

def same(found, expected)
  raise "expected #{expected.inspect}, found #{found.inspect}" unless found == expected
end

def fails(type)
  yield
rescue type => error
  raise "the message has the secret" if error.message.include?("sentinel")

  error
else
  raise "expected #{type}"
end

# The device is in this process.
def open(sender)
  BigIP::RestDriver.new(BigIP::Connection.exchange(sender))
end

device = Device.new
driver = open(device)
version = driver.route("/mgmt/tm/sys/version")
response = version.get
same(response.status, 200)
same(response.body, VERSION.b)
same(response.header_values("set-cookie"), ["a=1", "b=é"])
same(device.requests.map(&:body).uniq, [nil])

inventory = driver.inventory(authority: "site", kind: "ltm/monitor/http", partition: "Common",
                             fields: ["interval"], page_size: 2, max_rows: 2)
same([inventory.authority, inventory.member, inventory.version, inventory.build], ["site", "machineId:lab", "21.1.0.1", "0.0.26"])
same(inventory.read_at.utc?, true)
row, = inventory.observations
same([row.key.name, row.revision, row.field("interval").value], ["/Common/probe", 9_007_199_254_740_993, 5])
same(row.field("interval").type, :integer)
same(device.requests.count { |request| request.target == PROJECTED && request.method == "GET" }, 1)

projection = BigIP::InventoryRequest.new(authority: "site", kind: "ltm/monitor/http", partition: "Common",
                                         fields: ["interval"], page_size: 2, max_rows: 2)
pool = BigIP::InventoryRequest.new(authority: "site", kind: "ltm/pool", partition: "Common", page_size: 2, max_rows: 2)
pinned = driver.inventory_snapshot([pool, projection])
before = device.requests.length
same([pinned.authority, pinned.member, pinned.version, pinned.build], ["site", "machineId:lab", "21.1.0.1", "0.0.26"])
same(pinned.observation("ltm/monitor/http", "/Common/probe").revision, 9_007_199_254_740_993)
same(pinned.observation("ltm/pool", "/Common/back").revision, 42)
scan = pinned.scan("ltm/monitor/http", fields: [])
other = pinned.scan("ltm/monitor/http")
pinned = nil
GC.start
same(scan.shares_revision?(other), true)
same(scan.coverage?, false)
first = scan.page(1)
same(first.rows.first.key.name, "/Common/probe")
same(first.rows.first.fields.empty?, true)
cursor = first.next_cursor
first = nil
GC.start
fails(BigIP::StaleError) { other.page(1, after: cursor) }
second = scan.page(1, after: cursor)
same([second.rows.first.key.name, second.next_cursor], ["/Common/probe-b", nil])
same(other.page(2).rows.first.field("interval").value, 5)
same(device.requests.length, before)
fails(BigIP::IntegrityError) { driver.inventory_snapshot([projection, projection]) }


# The set keeps its driver and Ruby callback dispatch group after capture.
refresh_device = Device.new
set = open(refresh_device).inventory_set([projection])
scope = BigIP::InventoryScope.new(kind: "ltm/monitor/http", partition: "Common")
GC.start
before = set.snapshot
previous = before.scan(scope.kind, partition: scope.partition)
original = set.projection(scope)
same([original.member, original.read_at], [before.member, before.read_at])
same(original.observations.first.revision, 9_007_199_254_740_993)
requests = refresh_device.requests.length
set.refresh([])
same(refresh_device.requests.length, requests)

refusal = IOError.new("collection unavailable")
refresh_device.before_answer = ->(request) { raise refusal if request.target == PROJECTED }
same(fails(BigIP::UnavailableError) { set.refresh([scope]) }.cause, refusal)
same(previous.shares_revision?(set.snapshot.scan(scope.kind)), true)
refresh_device.generation += 1
held = Queue.new
refresh_device.before_answer = ->(request) do
  if request.target == PROJECTED
    held << true
    sleep(0.3)
  end
end
fails(BigIP::WaitTimeoutError) { set.refresh([scope], timeout: 0.1) }
same(held.size, 1)
same(previous.shares_revision?(set.snapshot.scan(scope.kind)), true)
refresh_device.before_answer = nil
reads = refresh_device.requests.count { |request| request.target == PROJECTED }
set.refresh([scope, scope])
same(refresh_device.requests.count { |request| request.target == PROJECTED }, reads + 1)
updated = set.snapshot.scan(scope.kind)
same(previous.shares_revision?(updated), false)
set = before = nil
GC.start
same(previous.page(2).rows.first.revision, 9_007_199_254_740_993)
same(updated.page(2).rows.first.revision, 9_007_199_254_740_994)
same(original.observations.first.revision, 9_007_199_254_740_993)

# The exception of the driver is the cause, and its text is not in the message.
offline = IOError.new(SECRET)
device.before_answer = ->(_) { raise offline }
[
  -> { version.get }, -> { driver.sample_rule_timing("/Common/rule") }, -> { driver.sample_connections(443) },
  -> { driver.declared_applications }, -> { driver.declared_application("/Common/shop") }
].each { |read| same(fails(BigIP::BindingError, &read).cause, offline) }
device.before_answer = nil
same(fails(BigIP::BindingError) { driver.route("not a route").get }.cause, nil)

[-1, 0, 99, 1000, 65_736, nil, "text"].each do |status|
  wrong = open(->(_) { [status, {}, ""] }).route("/mgmt/tm/sys/version")
  raise "expected a cause" unless fails(BigIP::BindingError) { wrong.get }.cause
end
[{ "not a name" => "text" }, { "X-Text" => "two\nlines" }, { "X-Text" => "a\0b" }].each do |headers|
  device.headers = headers
  same(fails(BigIP::BindingError) { version.get }.cause.class, ArgumentError)
end
device.headers = HEADERS.to_a
same(version.get.header_values("SET-COOKIE").size, 2)
same(fails(BigIP::BindingError) { open(->(_) {}).sample_connections(443) }.cause.class, TypeError)

# Another exception and a throw go through the library, and the driver operates after them.
device.before_answer = ->(_) { throw :stop, :stopped }
same(catch(:stop) { version.get }, :stopped)
device.before_answer = ->(_) { raise Interrupt, "stop" }
same(begin version.get; rescue Interrupt => error; error.message end, "stop")
device.before_answer = ->(_) { sleep }
fails(Timeout::Error) { Timeout.timeout(0.05) { version.get } }
thread = Thread.new { version.get }
sleep 0.01 until thread.stop?
thread.kill
same(thread.join(5).class, Thread)
nested = nil
device.before_answer = lambda do |_|
  device.before_answer = nil
  nested = version.get.status
end
same([version.get.status, nested], [200, 200])
device.before_answer = ->(_) { Thread.pass }
same(Array.new(8) { Thread.new { version.get.status } }.map(&:value), [200] * 8)
GC.stress = true
same(version.get.status, 200)
GC.stress = false

secret_sender = ->(_) { SECRET }
secret_sender.define_singleton_method(:inspect) { SECRET }
shown = [open(secret_sender), open(secret_sender).route("/mgmt/tm/sys/version"), BigIP::Exchange.new(secret_sender)]
raise "the driver shows its sender" if shown.any? { |object| /sentinel|Proc/.match?(object.inspect) }

# A raw operation needs a driver of its own kind, and Providers.
fails(TypeError) { driver.route("/mgmt/tm/sys/version", providers: { secrets: secret_sender }).get }
fails(TypeError) { BigIP::TmshDriver.new(driver.connection).read("ltm pool") }
device.before_answer = ->(_) { sleep }
fails(BigIP::WaitTimeoutError) { driver.route("/mgmt/tm/sys/version", timeout: 0.05).get }
device.before_answer = nil
fails(BigIP::BindingError) { BigIP.invoke("no_such_operation", {}) }

fails(ArgumentError) { BigIP::Exchange.new }
fails(ArgumentError) { BigIP::Exchange.new(device) { nil } }
puts "Ruby calls a driver of the user in this process, and keeps the secret out of text and errors"
