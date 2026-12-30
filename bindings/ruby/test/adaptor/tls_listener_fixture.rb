# SPDX-License-Identifier: MIT

# macOS RubyGems can need uname during startup.
ENV["PATH"] = "" if RUBY_VERSION.start_with?("2.6") && RUBY_PLATFORM.include?("darwin")
require "bigip"
require "digest"

def assert(condition)
  raise "TLS listener evidence assertion failed" unless condition
end

def refuses(code)
  yield
  raise "expected #{code}"
rescue BigIP::IntegrityError => error
  raise "expected #{code}, got #{error.code}" unless error.code == code
end

assert(ENV["PATH"].empty?)
endpoint, ca, roots_hex, leaf_hex, authority, ca_file = ARGV
roots, leaf = [roots_hex, leaf_hex].map { |hex| [hex].pack("H*") }
identity = BigIP::DeviceIdentity.new("member" => "baseMac:02:00:00:00:00:01",
                                      "version" => "21.1.0.4", "build" => "0.0.3")
local = BigIP::TcpListenerScope.new(virtual_server: "/Common/listener", virtual_address: "/Common/addr")
owner = BigIP::TcpOwnerScope.new(group: "/Common/floating", local: "/Common/local",
                                 members: ["/Common/local", "/Common/peer"])
floating = BigIP::TcpListenerScope.new(virtual_server: local.virtual_server, virtual_address: local.virtual_address,
                                      owner: owner)
https = BigIP::Connection.https(authority, "reader", ca_file: ca_file)
driver = BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(https))
insecure = BigIP::Connection.https(authority, "reader", verify_tls: false)
unprotected = BigIP::TmshDriver.new(BigIP::Connection.shell_over_rest(insecure))
providers = BigIP::Providers.in_memory(credentials: lambda do |_authority, account|
  assert(account == "reader")
  "fixture"
end)

now = Time.now
reviewed = {endpoint: endpoint, verification_name: "localhost", vantage: "fixture-agent",
            scope_revision: "listener-v1", trust_roots_sha256: roots, leaf_sha256: leaf,
            not_before: now - 1, not_after: now + 30, timeout: 3}
observe = lambda do |target, scope, **changes|
  review = BigIP::TLS::ListenerReview.new(**reviewed.merge({sni: :send}).merge(changes))
  target.observe_tls_listener(identity, scope, review: review, ca_pem: ca, route_domain: 7, providers: providers)
end
named = observe.call(driver, local)
default = observe.call(driver, floating, sni: :omit)
refuses("bigip.connection.evidence") { observe.call(driver, local) }
refuses("bigip.tls.probe-evidence") { observe.call(driver, local, leaf_sha256: "\x00".b * 32) }
refuses("bigip.tls.probe-evidence") { observe.call(driver, local, trust_roots_sha256: "\x01".b * 32) }
refuses("bigip.tls.probe-evidence") { observe.call(driver, local, not_before: now - 30, not_after: now - 20) }
refuses("bigip.connection.carrier") { observe.call(unprotected, local) }

assert(named.listener.equal?(local) && named.handshake.sni == :send)
assert(default.listener.equal?(floating) && default.handshake.sni == :omit)
[named, default].each do |observed|
  assert(observed.frozen? && observed.handshake.leaf_der.frozen? && observed.sample.frozen?)
  assert(observed.vantage == "fixture-agent" && observed.scope_revision == "listener-v1")
  assert(observed.handshake.endpoint == endpoint && observed.handshake.verified_name == "localhost")
  assert(observed.handshake.trust_roots_sha256 == roots && Digest::SHA256.digest(observed.handshake.leaf_der) == leaf)
  assert(observed.sample.device.member == identity.member && observed.sample.device.build == identity.build)
  assert(observed.sample.observed_at >= observed.handshake.started_at)
  assert(observed.sample.match == :unique && observed.sample.count == 1)
  assert(observed.sample.query.client == BigIP::Endpoint.parse("#{observed.local.ip}%7:#{observed.local.port}"))
  assert(observed.sample.query.listener == BigIP::Endpoint.parse("#{observed.peer.ip}%7:#{observed.peer.port}"))
  assert(observed.sample.connection.origin == BigIP::Endpoint.parse("198.51.100.20:8443"))
  assert(observed.sample.connection.translated_source.nil?)
end
puts "TLS listener attribution verified"
