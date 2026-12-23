# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# A secret field: only an exchange that verifies the device gets the value.

require_relative "adaptor_case"

class SecretTest < AdaptorCase
  def test_the_inputs_of_an_iapp_give_a_warning
    # A device with no iApp service, and a folder for it.
    driver = rest_over do |request|
      status = request.target.include?("/application/service/") ? 404 : 200
      [status, { "Content-Type" => "application/json" }, '{"fullPath":"/P"}']
    end
    device = device_of(driver)
    service = device.key("sys/application/service", "/P/shop.app/shop")
    tx = device.transaction
    tx.set(service, ["review"], JSON.generate(path: "/P/web", generation: 5))
    tx.secret(service, ["parameters"], BigIP::SecretToken.new("inputs", version: "v1"))
    preview = tx.load.preview
    # No lab record permits an iApp service, so the preview is not ready.
    assert_equal ["bigip.qualify.capability"], preview.blocker_codes
    assert_equal 1, preview.warnings.size
    warning = preview.warnings.first
    assert warning.frozen?
    assert_equal "sys application service /P/shop.app/shop", warning.target
    assert_includes warning.reason, "a double quote or a backslash"
  end

  def test_an_exchange_of_the_program_carries_a_secret
    lab = fixture.verified
    lab.add_monitor(PROBE, 5)
    exchange = Forward.new(lab)
    store = Store.new
    providers = BigIP::Providers.in_memory(secrets: store)
    device = device_of(rest_over(exchange, verifies_tls: true), providers: providers)
    probe = device.key("ltm/monitor/http", PROBE)

    tx = device.transaction
    tx.secret(probe, ["password"], BigIP::SecretToken.new("probe-v1"))
    error = assert_raises(TypeError) { tx.secret(probe, ["password"], "dummy-one") }
    refute_includes error.message, "dummy"
    tx.load
    refute_includes JSON.generate(tx.preview.to_h), "dummy"
    # No record gives the secret that it replaces, so the step has no inverse: the preview says
    # so, and the commit needs an accept.
    steps = tx.preview.irreversible
    assert_equal 1, steps.size
    assert_equal "bigip.preview.irreversible", steps.first.code
    assert_equal "ltm monitor http #{PROBE}", steps.first.target
    assert_includes steps.first.reason, "password"
    refused = assert_raises(BigIP::Error) { tx.commit }
    assert_equal "bigip.qualify.irreversible", refused.code
    assert_empty store.asked
    assert_same tx, tx.accept_irreversible
    tx.forbid_irreversible
    forbidden = assert_raises(BigIP::Error) { tx.commit }
    assert_equal "bigip.call.irreversible", forbidden.code
    assert_empty store.asked

    tx = device.transaction
    tx.secret(probe, ["password"], BigIP::SecretToken.new("probe-v1"))
    tx.accept_irreversible
    outcome = tx.commit
    assert outcome.committed?
    assert lab.password?(PROBE)
    assert_equal ["probe-v1"], store.asked
    assert_operator exchange.calls, :>, 0

    revert = assert_raises(BigIP::Error) { outcome.revert }
    assert_equal "bigip.revert.irreversible", revert.code
    assert_same outcome, outcome.accept_irreversible
    assert_same outcome, outcome.forbid_irreversible

    # A block is a resolver too. A SecretValue gives its value and is cleared.
    value = BigIP::SecretValue.new("dummy-two")
    blocked = device_of(rest_over(Forward.new(lab), verifies_tls: true),
                        providers: BigIP::Providers.in_memory { |_lookup| value })
    other = blocked.transaction
    other.secret(probe, ["password"], BigIP::SecretToken.new("probe-v2"))
    other.accept_irreversible
    assert other.commit.committed?
    assert_equal 0, value.bytesize
  end

  def test_a_secret_needs_an_exchange_that_verifies_the_device
    lab = fixture
    lab.add_monitor(PROBE, 5)
    providers = BigIP::Providers.in_memory(secrets: Store.new)
    device = device_of(rest_over(Forward.new(lab)), providers: providers)
    tx = device.transaction
    tx.secret(device.key("ltm/monitor/http", PROBE), ["password"], BigIP::SecretToken.new("probe-v1"))
    refused = assert_raises(BigIP::Error) { tx.commit }
    assert_equal "bigip.secret.not-allowed", refused.code
    assert_equal 0, lab.writes
  end
end
