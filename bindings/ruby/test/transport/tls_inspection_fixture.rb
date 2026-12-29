# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"

def assert(condition)
  raise "TLS inspection assertion failed" unless condition
end

def rejects(type)
  yield
  raise "expected #{type}"
rescue type => error
  error
end

endpoint, ca_pem, unrelated, admin, ca_file = ARGV
connection = BigIP::Connection.https(admin, "reader", ca_file: ca_file)
driver = BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(connection))
providers = BigIP::Providers.in_memory(credentials: lambda do |_authority, account|
  assert(account == "reader")
  "fixture"
end)
expected = BigIP::DeviceIdentity.new("member" => "baseMac:02:00:00:00:00:01",
                                    "version" => "21.1.0.4", "build" => "0.0.3")
options = {verification_name: "localhost", sni: :send, ca_pem: ca_pem, timeout: 5}
defaults = options.merge(sni: :omit)
held = []
origin = Thread.current
observation = BigIP::TLS.inspect_handshake(endpoint, **options) do |socket|
  held << socket
  assert(Thread.current.equal?(origin))
  assert(socket.handshake.endpoint == endpoint && socket.handshake.sni == :send)
  assert(socket.handshake.frozen? && socket.handshake.leaf_der.frozen?)
  assert(socket.local.frozen? && socket.peer.frozen? && socket.frozen?)
  assert(socket.local.scope_id.zero? && socket.peer.scope_id.zero?)
  assert("#{socket.peer.ip}:#{socket.peer.port}" == endpoint)
  shadow = Thread.new { rejects(BigIP::InvalidError) { socket.remaining } }
  assert(shadow.value.code == "bigip.c.argument")

  tag = Object.new
  nested = catch(tag) do
    BigIP::TLS.inspect_handshake(endpoint, **defaults) do |inner|
      held << inner
      assert(inner.local.port != socket.local.port)
      assert(inner.remaining.positive?)
      rejects(BigIP::InvalidError) { socket.remaining }
      throw tag, :left_nested_inspection
    end
    :unexpected_return
  end
  assert(nested == :left_nested_inspection)
  assert(socket.remaining.positive?)
  rejects(BigIP::InvalidError) { held.last.remaining }
  rejects(ArgumentError) { socket.read(0) }
  rejects(ArgumentError) { socket.write("".b) }

  request = "HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n".b
  until request.empty?
    written = socket.write(request)
    assert(written.positive?)
    request = request.byteslice(written..-1)
  end
  socket.flush
  response = "".b
  until response.include?("\r\n\r\n")
    chunk = socket.read(4096 - response.bytesize)
    assert(!chunk.empty?)
    response << chunk
  end
  assert(response.start_with?("HTTP/1.1 204 "))
  query = BigIP::TcpTuple.new(client: BigIP::Endpoint.parse("#{socket.local.ip}%0:#{socket.local.port}"),
                             listener: BigIP::Endpoint.parse("#{socket.peer.ip}%0:#{socket.peer.port}"))
  sample = driver.exact_tcp_connection(expected, query, providers: providers, timeout: socket.remaining)
  assert(sample.match == :unique && sample.count == 1)
  assert(sample.query.client == query.client && sample.query.listener == query.listener)
  assert(sample.connection.origin == BigIP::Endpoint.parse("198.51.100.20:8443"))
  sample
end
assert(observation.frozen? && observation.result.match == :unique)
assert(observation.handshake.leaf_der == held.first.handshake.leaf_der)
held.each { |socket| rejects(BigIP::InvalidError) { socket.flush } }

refusal = proc { raise "a failed handshake invoked the block" }
assert(rejects(BigIP::IntegrityError) do
  BigIP::TLS.inspect_handshake(endpoint, **options.merge(verification_name: "wrong.example"), &refusal)
end.code == "bigip.transport.certificate")
assert(rejects(BigIP::IntegrityError) do
  BigIP::TLS.inspect_handshake(endpoint, **defaults.merge(ca_pem: unrelated), &refusal)
end.code == "bigip.transport.certificate")

original = RuntimeError.new("the application refused inspection")
caught = rejects(RuntimeError) do
  BigIP::TLS.inspect_handshake(endpoint, **defaults) do |socket|
    held << socket
    raise original
  end
end
assert(caught.equal?(original))
rejects(BigIP::InvalidError) { held.last.flush }

timed_out = rejects(BigIP::DeadlineError) do
  BigIP::TLS.inspect_handshake(endpoint, **options.merge(timeout: 0.5)) do |socket|
    held << socket
    sleep(socket.remaining + Rational(1, 20))
    rejects(BigIP::DeadlineError) { socket.remaining }
    GC.start
  end
end
assert(timed_out.code == "bigip.tls.inspection-deadline")
rejects(BigIP::InvalidError) { held.last.flush }
rejects(ArgumentError) { BigIP::TLS.inspect_handshake(endpoint, **options) }
puts "TLS inspection verified"
