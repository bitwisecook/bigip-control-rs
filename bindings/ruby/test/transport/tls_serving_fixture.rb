# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# RubyGems may need uname during macOS system Ruby startup.
ENV["PATH"] = "" if RUBY_VERSION.start_with?("2.6") && RUBY_PLATFORM.include?("darwin")
require "bigip"

def assert(condition)
  raise "TLS serving assertion failed" unless condition
end

def rejects(type)
  yield
  raise "expected #{type}"
rescue type => error
  error
end

rollout = BigIP::TLSRollout
endpoint, ca_pem, unrelated = ARGV
assert(ENV["PATH"].empty?)
trust = rollout.serving_trust_revision(ca_pem)
revision = "1" * 64
digest = "2" * 64
now = Time.now.to_i
named = rollout::Path.new(member: "lab2", listener: "/Common/shop", selector: :irule,
                          selector_object: "/Common/choose", server_name: "localhost")
fallback = rollout::Path.new(member: "lab2", listener: "/Common/shop", selector: :default_profile)
paths = [named, fallback]
required = paths.map do |path|
  rollout::Required.new(path: path, selector_digest: digest, verification_name: "localhost", trust_revision: trust)
end
wrong = rollout::Leaf.new(serial: "2", sha256: "0" * 64)
request = rollout::Request.new(generation: "order-1", scope_revision: revision, expected_leaf: wrong,
                               evidence_not_before: now, leaf_expires_at: now + 60,
                               max_evidence_age: 60, required: required)
options = {endpoint: endpoint, ca_pem: ca_pem, timeout: 3}
origin = Thread.current
retained = []
proofs = paths.map do |path|
  proof = rollout.observe_serving(request, path: path, **options) do |socket|
    assert(Thread.current.equal?(origin))
    retained << socket
    assert(socket.local.port != socket.peer.port)
    assert("#{socket.peer.ip}:#{socket.peer.port}" == endpoint)
    assert(socket.handshake.sni == (path.server_name ? :send : :omit))
    assert(socket.handshake.verified_name == "localhost" && socket.remaining.positive?)
    assert(socket.handshake.trust_roots_sha256.unpack1("H*") == trust)
    GC.start
    rollout::Attribution.new(member: path.member, selector_digest: digest)
  end
  assert(proof.frozen? && proof.path.frozen? && proof.leaf.frozen? && proof.leaf.sha256.frozen?)
  assert(proof.path == path && !proof.path.equal?(path))
  assert(proof.serving_member == path.member && proof.selector_digest == digest)
  assert(proof.trust_revision == trust && proof.verified_name == "localhost")
  assert(proof.fresh_handshake && proof.chain_verified && proof.leaf.serial == "2")
  assert(proof.observed_at.is_a?(Integer) && proof.observed_at.between?(now, Time.now.to_i))
  rejects(BigIP::InvalidError) { retained.last.remaining }
  proof
end
leaf = proofs.first.leaf
verify = lambda do |expected, receipts|
  time = Time.now.to_i
  approved = request.dup
  approved.expected_leaf = expected
  configured = paths.map do |path|
    rollout::Configured.new(path: path, observed_at: time, selector_digest: digest, leaf: expected)
  end
  inventory = rollout::Inventory.new(scope_revision: revision, complete: true, selections: configured)
  rollout.verify(approved, inventory: inventory, handshakes: receipts, now: time)
end
held = verify.call(wrong, proofs)
assert(!held.complete? && held.selections.map(&:status) == [:wrong_served_leaf, :wrong_served_leaf])
assert(verify.call(leaf, proofs).complete?)
unknown = rollout.observe_serving(request, path: named, **options) { rollout::Attribution.new }
assert(unknown.serving_member.nil? && unknown.selector_digest.nil?)
assert(verify.call(leaf, [unknown, proofs.last]).selections.first.status == :unverified_member)

if ENV["BIGIP_TLS_SERVING_NONLOCAL"] == "1"
  tag = Object.new
  result = catch(tag) do
    rollout.observe_serving(request, path: fallback, **options) do |socket|
      retained << socket
      throw tag, :refused
    end
    :unexpected
  end
  assert(result == :refused)
else
  error = RuntimeError.new("attribution refused")
  caught = rejects(RuntimeError) do
    rollout.observe_serving(request, path: fallback, **options) do |socket|
      retained << socket
      raise error
    end
  end
  assert(caught.equal?(error))
end
rejects(BigIP::InvalidError) { retained.last.remaining }

unexpected = proc { raise "verification failed before the block" }
assert(rejects(BigIP::IntegrityError) do
  rollout.observe_serving(request, path: fallback, **options.merge(ca_pem: unrelated), &unexpected)
end.code == "bigip.transport.certificate")
unscoped = named.dup
unscoped.member = "lab3"
assert(rejects(BigIP::InvalidError) do
  rollout.observe_serving(request, path: unscoped, **options, &unexpected)
end.code == "bigip.c.argument")
rejects(ArgumentError) { rollout.observe_serving(request, path: named, **options) }

puts trust, leaf.sha256
