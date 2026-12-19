# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Ownership claims: an adoption, a claim and a relinquish.

require_relative "adaptor_case"

class ClaimTest < AdaptorCase
  def adopt(device, pool, owner = "shop", **extra)
    device.adopt([pool], owner: owner, managed: ["members"], actor: "ops", approval: "CHG-1", **extra)
  end

  def test_an_adoption_is_a_claim_in_the_journal_and_writes_nothing
    lab = fixture
    Dir.mktmpdir do |journal|
      providers = BigIP::Providers.journal(journal)
      device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)), providers: providers)
      pool = device.key("ltm/pool", POOL)
      review = device.load(keys: [pool])
      claim, = adopt(device, pool, expected: review)
      assert_equal ["shop", ["members"], "ops", "CHG-1"], [claim.owner, claim.managed, claim.actor, claim.approval]
      assert_equal [pool, "east-a"], [claim.key, claim.authority]
      refute_nil claim.revision
      assert claim.frozen? && claim.managed.frozen?
      later = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)), providers: providers)
      assert_equal [claim], later.claims([pool])
    end
    assert_equal 0, lab.writes
  end

  def test_a_claim_blocks_another_owner_until_it_is_relinquished
    lab = fixture
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    pool = device.key("ltm/pool", POOL)
    adopt(device, pool)
    [nil, "billing"].each do |owner|
      tx = device.transaction(owner: owner)
      tx.set(pool, ratio_path, 5)
      tx.load
      assert_equal ["bigip.ownership.other"], tx.preview.blocker_codes
      refused = assert_raises(BigIP::ConflictError) { tx.commit }
      assert_equal "bigip.ownership.other", refused.code
    end
    assert_raises(BigIP::ConflictError) { adopt(device, pool, "billing") }
    assert_equal 0, lab.writes
    tx = device.transaction(owner: "shop")
    tx.set(pool, ratio_path, 5)
    assert tx.commit.committed?
    assert_equal 5, lab.ratio(POOL, WEB1)
    gone, = device.relinquish([pool], owner: "shop", actor: "ops", approval: "CHG-2")
    assert_equal "shop", gone.owner
    assert_equal [nil], device.claims([pool])
    none = assert_raises(BigIP::NotFoundError) do
      device.relinquish([pool], owner: "shop", actor: "ops", approval: "CHG-2")
    end
    assert_equal "bigip.ownership.none", none.code
  end

  def test_an_adoption_needs_the_object_as_reviewed
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(fixture)))
    pool = device.key("ltm/pool", POOL)
    review = device.load(keys: [pool])
    tx = device.transaction
    tx.set(pool, ratio_path, 7)
    tx.commit
    stale = assert_raises(BigIP::StaleError) { adopt(device, pool, expected: review) }
    assert_equal "bigip.adopt.changed", stale.code
    absent = assert_raises(BigIP::NotFoundError) { adopt(device, device.key("ltm/pool", "/P/none")) }
    assert_equal "bigip.adopt.absent", absent.code
    invalid = assert_raises(BigIP::InvalidError) do
      device.adopt([pool], owner: "shop", actor: "ops", approval: "")
    end
    assert_equal "bigip.adopt.invalid", invalid.code
    assert_raises(TypeError) { adopt(device, pool, expected: "view") }
  end
end
