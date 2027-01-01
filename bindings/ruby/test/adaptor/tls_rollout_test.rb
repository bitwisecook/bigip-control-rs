# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "digest"
require_relative "adaptor_case"

class TLSRolloutTest < AdaptorCase
  TLS = BigIP::TLSRollout
  FIXTURES = ENV.fetch("BIGIP_FIXTURES", File.expand_path("../../../../fixtures", __dir__))
  NAME = "checkout.fixture.example"

  def fixture(file)
    JSON.parse(File.read(File.join(FIXTURES, "tls", file)), symbolize_names: true)
  end

  def digest(text)
    Digest::SHA256.hexdigest(text)
  end

  def path(target)
    selector = target.fetch(:selector)
    TLS::Path.new(member: target.fetch(:device_id), listener: target.fetch(:virtual_server),
                  selector: selector == "no-sni" ? :default_profile : selector.to_sym,
                  selector_object: selector == "irule" ? "/Common/fixture" : nil,
                  server_name: selector == "no-sni" ? nil : NAME)
  end

  # The source records publish serials and observation times. Other proof metadata is synthetic.
  def leaf(serial)
    TLS::Leaf.new(serial: serial, sha256: digest(serial))
  end

  def revision(stage)
    stage.fetch(:coverage).fetch(:inventory_revision).delete_prefix("scope-v1:")
  end

  def scenario(record, stage, epoch: 0)
    scope = revision(stage)
    generation = record.fetch(:replacement_serial)
    trust = digest("fixture trust policy")
    times = ->(snapshot) { snapshot.fetch(:proofs).map { |proof| proof.fetch(:observed_at) + epoch } }
    request = TLS::Request.new(
      generation: generation, scope_revision: revision(record.fetch(:held)), expected_leaf: leaf(generation),
      evidence_not_before: times.call(record.fetch(:held)).min, leaf_expires_at: times.call(record.fetch(:verified)).max + 1,
      max_evidence_age: 120, required: record.fetch(:initial_selectors).map do |target|
        TLS::Required.new(path: path(target), selector_digest: digest(target.fetch(:selector)),
                          verification_name: NAME, trust_revision: trust)
      end
    )
    selections = stage.fetch(:proofs).map do |proof|
      target = proof.fetch(:selector)
      TLS::Configured.new(path: path(target), observed_at: proof.fetch(:observed_at) + epoch,
                          selector_digest: digest(target.fetch(:selector)), leaf: leaf(proof.fetch(:configured_serial)))
    end
    proofs = stage.fetch(:proofs).zip(selections).map do |proof, configured|
      TLS::Handshake.new(generation: generation, scope_revision: scope, path: configured.path,
                         serving_member: configured.path.member, observed_at: configured.observed_at,
                         fresh_handshake: true, leaf: leaf(proof.fetch(:served_serial)),
                         selector_digest: configured.selector_digest, chain_verified: true,
                         trust_revision: trust, verified_name: NAME)
    end
    [request, { inventory: TLS::Inventory.new(scope_revision: scope, complete: true, selections: selections),
                handshakes: proofs, now: times.call(stage).max }]
  end

  def test_offsite_four_and_six_paths_hold_then_clear
    { "fleet-renewal-evidence.json" => 4, "fleet-default-sni-evidence.json" => 6 }.each do |file, count|
      record = fixture(file)
      assert record.fetch(:one_recovered_order)
      request, evidence = scenario(record, record.fetch(:held))
      held = TLS.verify(request, **evidence)
      refute held.complete?
      assert_empty held.scope_holds
      assert_equal count, held.selections.length
      mismatches = held.selections.reject { |row| row.status == :verified }
      assert_equal [["lab2", :irule, :wrong_served_leaf]],
                   mismatches.map { |row| [row.path.member, row.path.selector, row.status] }

      request, evidence = scenario(record, record.fetch(:verified), epoch: 1 << 54)
      verified = TLS.verify(request, **evidence)
      assert verified.complete?
      assert_equal evidence.fetch(:now), verified.evaluated_at
      assert_equal request.scope_revision, verified.observed_scope_revision
      defaults = verified.selections.select { |row| row.path.selector == :default_profile }
      assert_equal count - 4, defaults.length
      assert defaults.all? { |row| row.path.server_name.nil? }
      assert verified.selections.all? { |row| row.status == :verified && row.frozen? && row.path.frozen? }
      assert verified.frozen? && verified.scope_holds.frozen? && verified.selections.frozen?
      original_member = request.required.first.path.member.dup
      request.required.first.path.member.replace("other")
      assert_equal original_member, verified.selections.first.path.member
    end
  end

  def test_scope_and_invalid_input
    record = fixture("fleet-default-sni-evidence.json")
    request, evidence = scenario(record, record.fetch(:verified))
    evidence.fetch(:inventory).complete = false
    evidence.fetch(:handshakes).reject! { |proof| proof.path.selector == :default_profile }
    held = TLS.verify(request, **evidence)
    assert_equal [:incomplete_inventory], held.scope_holds
    assert_equal 2, held.selections.count { |row| row.status == :missing_handshake }
    assert_raises(RangeError) { TLS.verify(request, **evidence.merge(now: -1)) }
    assert_raises(RangeError) { TLS.verify(request, **evidence.merge(now: 1 << 64)) }
    assert_raises(TypeError) { TLS.verify(request, **evidence.merge(now: 1.0)) }

    request.expected_leaf.sha256 = "wrong"
    assert_raises(BigIP::InvalidError) { TLS.verify(request, **evidence) }
    request.generation = "order\0other"
    assert_raises(ArgumentError) { TLS.verify(request, **evidence) }
  end
end
