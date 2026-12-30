# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"
require "socket"

# The parent fixture provides a literal address and two ephemeral public CA certificates.
# Clear PATH after Ruby startup because older Ruby builds use it during initialisation.
ENV["PATH"] = ""
endpoint, ca_pem, unrelated = ARGV

def check(condition, message)
  raise message unless condition
end

def rejects(expected, code = nil)
  yield
rescue expected => error
  check(code.nil? || error.code == code, "unexpected TLS failure: #{error}")
else
  raise "expected #{expected}"
end

options = {verification_name: "localhost", sni: :send, ca_pem: ca_pem, timeout: 3}
before = Time.now
named = BigIP::TLS.probe_handshake(endpoint, **options)
fallback = BigIP::TLS.probe_handshake(endpoint, **options.merge(sni: :omit))
check(named.sni == :send && fallback.sni == :omit, "unexpected SNI mode")
[named, fallback].each do |observed|
  check(observed.is_a?(BigIP::TLS::Observation) && observed.frozen?, "observation should be frozen")
  check(observed.endpoint == endpoint && observed.endpoint.frozen?, "unexpected endpoint")
  check(observed.verified_name == "localhost" && observed.verified_name.frozen?, "unexpected name")
  check(observed.started_at.utc? && observed.started_at.frozen? &&
        (before..Time.now).cover?(observed.started_at), "unexpected start time")
  check(observed.leaf_der.frozen? && observed.leaf_der.encoding == Encoding::BINARY &&
        !observed.leaf_der.empty?, "invalid DER buffer")
  check(observed.trust_roots_sha256.frozen? && observed.trust_roots_sha256.encoding == Encoding::BINARY &&
        observed.trust_roots_sha256.bytesize == 32, "invalid root digest")
end
check(named.leaf_der == fallback.leaf_der && !named.leaf_der.equal?(fallback.leaf_der), "DER is not owned")
check(named.trust_roots_sha256 == fallback.trust_roots_sha256, "root set changed")

rejects(BigIP::IntegrityError, "bigip.transport.certificate") do
  BigIP::TLS.probe_handshake(endpoint, **options.merge(sni: :omit, verification_name: "wrong.example"))
end
rejects(BigIP::IntegrityError, "bigip.transport.certificate") do
  BigIP::TLS.probe_handshake(endpoint, **options.merge(sni: :omit, ca_pem: unrelated))
end
rejects(BigIP::InvalidError, "bigip.c.argument") { BigIP::TLS.probe_handshake("localhost:443", **options) }
rejects(ArgumentError) { BigIP::TLS.probe_handshake(endpoint, **options.merge(timeout: 0)) }
rejects(ArgumentError) { BigIP::TLS.probe_handshake(endpoint, **options.merge(sni: :other)) }
rejects(ArgumentError) { BigIP::TLS.probe_handshake(endpoint, **options.merge(verification_name: "localhost\0other")) }
rejects(BigIP::InvalidError, "bigip.connection.ca") do
  BigIP::TLS.probe_handshake(endpoint, **options.merge(ca_pem: ""))
end

server = TCPServer.new("127.0.0.1", 0)
address = "127.0.0.1:#{server.addr[1]}"
worker = Thread.new do
  rejects(BigIP::DeadlineError, "bigip.tls.probe-timeout") do
    BigIP::TLS.probe_handshake(address, **options.merge(timeout: 0.6))
  end
end
begin
  check(IO.select([server], nil, nil, 2), "native probe did not start")
  socket = server.accept
  check(worker.alive?, "the native probe held the Ruby VM lock")
  check(worker.join(2), "the native probe did not return after its deadline")
ensure
  socket&.close
  server.close
  worker.kill if worker.alive?
  worker.join
end

STDOUT.binmode
STDOUT.write(named.trust_roots_sha256)
STDOUT.write(named.leaf_der)
