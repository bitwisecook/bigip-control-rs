# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "socket"
require "bigip"

# macOS RubyGems can require uname during startup. The SDK runs with no executables on PATH.
ENV["PATH"] = ""

def check(condition, message)
  raise message unless condition
end

def rejects(type, code = nil)
  yield
  raise "expected #{code || type}"
rescue type => error
  raise unless code.nil? || error.code == code
end

endpoint, roots = ARGV
options = {
  authority: "localhost", vantage: "fixture", scope_revision: "scope-v1", resource: "/health?view=short",
  http_host: "service.test", ca_pem: roots, timeout: 3
}
before = Time.now.to_i
evidence = BigIP::HTTPProbe.observe(endpoint, **options)
check(evidence.frozen? && evidence.vantage == "fixture" && evidence.scope_revision == "scope-v1", "unexpected scope")
check(evidence.endpoint == endpoint && evidence.peer == endpoint && evidence.local, "unexpected endpoint")
check(evidence.authority == "localhost" && evidence.http_host == "service.test" &&
      evidence.resource == "/health?view=short", "incorrect request projection")
check(evidence.started_at.utc? && evidence.started_at.to_i >= before && evidence.headers_elapsed.positive?,
      "missing probe time")
check(evidence.requested_protocol == :http11 && evidence.observed_protocol == :http11 &&
      evidence.method == :head && evidence.status == 302, "unexpected response")
check(evidence.headers.frozen? && evidence.headers.all? { |pair| pair.frozen? && pair.all?(&:frozen?) },
      "headers must be immutable")
check(evidence.headers.include?(["server-timing", "backend;dur=2"]) &&
      evidence.headers.none? { |key, _| %w[location set-cookie].include?(key) }, "unsafe headers")
check(evidence.trust == :tls && evidence.verified_name == "localhost" &&
      [evidence.leaf_sha256, evidence.roots_sha256].all? { |digest|
        digest.bytesize == 32 && digest.encoding == Encoding::BINARY && digest.frozen?
      }, "bad certificate fingerprint")

wrong = evidence.leaf_sha256.dup
wrong.setbyte(0, wrong.getbyte(0) ^ 1)
rejects(BigIP::IntegrityError, "bigip.http.probe-leaf") do
  BigIP::HTTPProbe.observe(endpoint, **options.merge(leaf_sha256: wrong))
end
rejects(BigIP::IntegrityError, "bigip.http.probe-tls") do
  BigIP::HTTPProbe.observe(endpoint, **options.merge(authority: "other.test"))
end
rejects(BigIP::InvalidError, "bigip.http.probe-argument") do
  BigIP::HTTPProbe.observe(endpoint, **options.merge(resource: "//other.test"))
end
rejects(ArgumentError) { BigIP::HTTPProbe.observe(endpoint, **options.merge(leaf_sha256: "short")) }
rejects(ArgumentError) { BigIP::HTTPProbe.observe(endpoint, **options.merge(timeout: nil)) }

server = TCPServer.new("127.0.0.1", 0)
worker = Thread.new do
  rejects(BigIP::DeadlineError, "bigip.http.probe-deadline") do
    BigIP::HTTPProbe.observe("127.0.0.1:#{server.addr[1]}", **options.merge(timeout: 0.6))
  end
end
begin
  check(IO.select([server], nil, nil, 2), "native probe did not start")
  socket = server.accept
  check(worker.alive?, "the probe held the Ruby VM lock")
  check(worker.join(2), "the probe did not return after its deadline")
ensure
  socket&.close
  server.close
  worker.kill if worker.alive?
  worker.join
end

STDOUT.binmode
STDOUT.write(evidence.leaf_sha256)
STDOUT.write(evidence.roots_sha256)
