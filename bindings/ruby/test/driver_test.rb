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

# A device in memory that has one monitor.
class Device
  attr_accessor :before_answer, :status, :headers, :shown
  attr_reader :changes, :requests

  def initialize
    @headers = HEADERS
    @shown = "$M$ab$sealed"
    @changes = []
    @requests = []
  end

  def call(request)
    raise "the request has credentials" if request.headers.keys.any? { |name| name.casecmp?("authorization") }

    @requests << request
    before_answer&.call(request)
    case request.target
    when "/mgmt/tm/sys/version" then answer(200, VERSION)
    when "/mgmt/tm/cm/device" then answer(200, JSON.generate(items: [{ selfDevice: true, machineId: "lab" }]))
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

CLIENT = BigIP::Client.new
PROBE = BigIP::SecretToken.new("checkout-probe")
GIVES = ->(_) { SECRET }

# The device is in this process.
def open(sender, secrets: nil, verifies_tls: true)
  CLIENT.adaptor(driver: BigIP::CustomRestDriver.new(sender, secrets: secrets, verifies_tls: verifies_tls),
                 authority: "site")
end

def write(sender, secrets: GIVES, object: "/Common/probe", field: "password", verifies_tls: true)
  open(sender, secrets: secrets, verifies_tls: verifies_tls).write_secret("ltm monitor http", object, field, PROBE)
end

device = Device.new
rest = CLIENT.rest(BigIP::CustomRestDriver.new { |request| device.call(request) })
version = rest["/mgmt/tm/sys/version"]
response = version.get
same(response.status, 200)
same(response.body, VERSION.b)
same(response.header_values("set-cookie"), ["a=1", "b=é"])
same(device.requests.map(&:body).uniq, [nil])

# The exception of the driver is the cause, and its text is not in the message.
adaptor = open(device)
offline = IOError.new(SECRET)
device.before_answer = ->(_) { raise offline }
[
  -> { version.get }, -> { adaptor.pool("/Common/web").members }, -> { adaptor.sample_rule_timing("/Common/rule") },
  -> { adaptor.sample_connections(443) }, -> { adaptor.declared_applications }
].each { |read| same(fails(BigIP::BindingError, &read).cause, offline) }
device.before_answer = nil
same(fails(BigIP::BindingError) { rest["not a route"].get }.cause, nil)

[-1, 0, 99, 1000, 65_736, nil, "text"].each do |status|
  wrong = BigIP::CustomRestDriver.new { [status, {}, ""] }
  raise "expected a cause" unless fails(BigIP::BindingError) { CLIENT.rest(wrong)["/mgmt/tm/sys/version"].get }.cause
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

# A write sends the value, and does not keep it.
device = Device.new
same(write(device), :encrypted)
same(device.changes, [JSON.generate(password: SECRET)])
raise "the request shows its body" if device.requests.any? { |request| request.inspect.include?("sentinel") }
same(device.requests.map(&:body).compact.map(&:bytes).map(&:uniq), [[0]])

lost = Device.new
lost.before_answer = ->(request) { raise offline if request.body }
error = fails(BigIP::SecretError) { write(lost) }
same([error.reason, error.cause], [:uncertain, offline])
same(lost.requests.map(&:body).compact.map(&:bytes).map(&:uniq), [[0]])

clear = Device.new
clear.shown = SECRET
same(fails(BigIP::SecretError) { write(clear) }.reason, :not_encrypted)
refuses = Device.new
refuses.before_answer = ->(request) { refuses.status = request.body ? 400 : nil }
same(fails(BigIP::SecretError) { write(refuses) }.reason, :refused)
same(fails(BigIP::SecretError) { write(device, secrets: nil) }.reason, :no_resolver)
same(fails(BigIP::SecretError) { write(device, secrets: ->(_) {}) }.reason, :not_found)
same(fails(BigIP::SecretError) { write(device, object: "/Common/absent") }.reason, :not_written)
# A driver that does not say that it verifies the appliance gets no secret.
same(fails(BigIP::SecretError) { write(device, verifies_tls: false) }.reason, :not_written)
same(fails(BigIP::BindingError) { write(device, field: "description") }.code, "invalid_request")
same(device.changes.size, 1)
same(write(Device.new, secrets: ->(_) { "a\0#{SECRET}" }), :encrypted)

secret_sender = ->(_) { SECRET }
secret_sender.define_singleton_method(:inspect) { SECRET }
shown = [open(secret_sender, secrets: GIVES), BigIP::CustomRestDriver.new(secret_sender, secrets: GIVES)]
raise "the driver shows its sender" if shown.any? { |object| /sentinel|Proc/.match?(object.inspect) }

fails(ArgumentError) { BigIP::CustomRestDriver.new }
fails(ArgumentError) { BigIP::CustomRestDriver.new(device) { nil } }
puts "Ruby calls a driver of the user in this process, and keeps the secret out of text and errors"
