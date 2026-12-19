# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# A secret field: only a driver that verifies the device gets the value.

require_relative "adaptor_case"

class SecretTest < AdaptorCase
  def test_a_driver_of_the_program_carries_a_secret
    lab = fixture.verified
    lab.add_monitor(PROBE, 5)
    driver = Driver.new(lab)
    store = Store.new
    providers = BigIP::Providers.in_memory(secrets: store)
    device = device_of(BigIP::Profile.rest(driver, verifies_tls: true), providers: providers)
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
    assert_operator driver.calls, :>, 0

    revert = assert_raises(BigIP::Error) { outcome.revert }
    assert_equal "bigip.revert.irreversible", revert.code
    assert_same outcome, outcome.accept_irreversible
    assert_same outcome, outcome.forbid_irreversible

    # A block is a resolver too. A SecretValue gives its value and is cleared.
    value = BigIP::SecretValue.new("dummy-two")
    blocked = device_of(BigIP::Profile.rest(Driver.new(lab), verifies_tls: true),
                        providers: BigIP::Providers.in_memory { |_lookup| value })
    other = blocked.transaction
    other.secret(probe, ["password"], BigIP::SecretToken.new("probe-v2"))
    other.accept_irreversible
    assert other.commit.committed?
    assert_equal 0, value.bytesize
  end

  def test_a_secret_needs_a_driver_that_verifies_the_device
    lab = fixture
    lab.add_monitor(PROBE, 5)
    providers = BigIP::Providers.in_memory(secrets: Store.new)
    device = device_of(BigIP::Profile.rest(Driver.new(lab)), providers: providers)
    tx = device.transaction
    tx.secret(device.key("ltm/monitor/http", PROBE), ["password"], BigIP::SecretToken.new("probe-v1"))
    refused = assert_raises(BigIP::Error) { tx.commit }
    assert_equal "bigip.secret.not-allowed", refused.code
    assert_equal 0, lab.writes
  end
end
