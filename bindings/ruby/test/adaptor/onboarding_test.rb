# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "adaptor_case"

class OnboardingTest < AdaptorCase
  FIXTURES = File.expand_path("../../../../fixtures/onboarding", __dir__)
  TASK = "d7b29a78-374f-4d15-ae25-90e23bfc312c"

  def setup
    super
    # Each line has the method, the path, the status and the body.
    replies = File.readlines("#{FIXTURES}/replies.tsv", chomp: true).to_h do |line|
      method, path, status, body = line.split("\t", 4)
      [[method, path], [Integer(status), { "Content-Type" => "application/json" }, body]]
    end
    @device = device_of(rest_over { |request| replies.fetch([request.method, request.target[/\A[^?]*/]]) })
    @document = File.read("#{FIXTURES}/document.json")
  end

  def test_a_preview_has_the_scope
    assert_equal BigIP::Onboarding::Extension.new("1.49.0", "1.49.0", "1.0.0"), @device.onboarding_extension
    [@document, JSON.parse(@document)].each do |document|
      preview = @device.onboarding_preview(document, timeout: 10)
      assert_equal BigIP::Onboarding::Entry.new("VLAN", "internal", %w[mtu tag]), preview.requested.first
      assert_equal [[], []], [preview.previous, preview.possible_restores]
      assert_equal %w[spare], preview.observed.map(&:name)
      assert_predicate preview, :side_effects_known?
      case preview.side_effects
      in [BigIP::Onboarding::ObjectEffect[kind: :remove, class_name: "VLAN", name: "spare"] => effect]
        assert_includes effect.to_s, "/Common/spare"
      end
      refute_includes preview.inspect, "fixture-document-value"
      assert Ractor.shareable?(preview)
    end
  end

  def test_the_changes_have_both_values
    changes = @device.onboarding_changes(@document)
    mtu = changes.fields.find { |change| change.field == "mtu" }
    assert_equal ["net/vlan /Common/internal", :change, nil], [mtu.key.to_s, mtu.effect, mtu.reason]
    assert_equal [1500, 9000], [mtu.now.value, mtu.after.value]
    assert_equal %w[/Common/internal/mtu], mtu.paths
    assert_includes changes.unmapped, BigIP::Onboarding::Unmapped.new("License", "/Common/license/regKey")
    refute_includes changes.inspect, "fixture-document-value"
  end

  def test_a_task_and_a_deployment
    task = @device.onboarding_task(TASK)
    assert_equal BigIP::Onboarding::Task.new(TASK, :succeeded, 200, false, nil), task
    refute_predicate task, :rolled_back?
    token = BigIP::SecretToken.new("document", version: "v1")
    assert_equal "reviewed", @device.onboarding(@document, token, request_id: "reviewed").request_id
  end

  def test_a_wrong_input_is_refused
    assert_equal "bigip.key.invalid", assert_raises(BigIP::InvalidError) { @device.onboarding_task("../info") }.code
    assert_raises(TypeError) { @device.onboarding(@document, "document") }
    error = assert_raises(BigIP::InvalidError) { @device.onboarding_preview('{"password": fixture-secret}') }
    refute_includes error.message, "fixture-secret"
  end
end
