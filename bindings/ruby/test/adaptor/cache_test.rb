# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Caches and lists of drivers.

require_relative "adaptor_case"

class CacheTest < AdaptorCase
  HOUR = 3600

  def checkout
    BigIP::Model::Ltm::Pool.ref(POOL)
  end

  def commit(device, ratio)
    tx = device.transaction
    tx.set(checkout, ratio_path, ratio)
    tx.commit
  end

  # A change by another program, which the caches of this one do not see.
  def change_elsewhere(lab, ratio)
    commit(device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab))), ratio)
  end

  def ratio(device, **options)
    device.load(checkout, **options)[checkout].members[WEB1].ratio
  end

  def cached(driver, **options)
    BigIP::CachedDriver.new(driver, max_age: HOUR, **options)
  end

  def test_a_kept_answer_serves_a_load
    lab = fixture
    exchange = Forward.new(lab)
    device = device_of(cached(rest_over(exchange)))
    start = Time.now - 0.001
    device.load(checkout)
    answered = Time.now
    requests = exchange.calls
    change_elsewhere(lab, 5)

    view = device.load(checkout)
    assert_equal [2, requests], [view[checkout].members[WEB1].ratio, exchange.calls]
    assert_includes start..answered, view.read_at
    assert_equal 1, device.caches.size
    cache = device.caches.first
    assert_predicate cache, :frozen?
    [cache.entries, cache.bytes, cache.hits, cache.misses].each { |number| assert_operator number, :>, 0 }
    assert_equal 0, cache.writes

    # With no age the device answers, and the cache keeps the new answer.
    assert_equal [5, 5], [ratio(device, max_age: 0), ratio(device)]
    change_elsewhere(lab, 6)
    assert_equal 5, ratio(device, max_age: HOUR)
    assert_same device, device.clear_caches
    assert_equal 0, device.caches.first.entries
    assert_equal 6, ratio(device)
    assert_raises(ArgumentError) { ratio(device, max_age: -1) }
    assert_raises(TypeError) { ratio(device, max_age: "5") }
  end

  def test_names_come_from_the_cache
    exchange = Forward.new(fixture)
    device = device_of(cached(rest_over(exchange)))
    assert_equal [checkout], device.names(BigIP::Model::Ltm::Pool)
    requests = exchange.calls
    assert_equal [checkout], device.names("ltm/pool", timeout: 10)
    assert_equal requests, exchange.calls
    assert_raises(BigIP::Error) { device.names("ltm/no-such-kind") }
  end

  def test_a_write_never_uses_a_kept_answer
    lab = fixture
    device = device_of(cached(BigIP::RestDriver.new(BigIP::Connection.fixture(lab))))
    kept = device.load(checkout)
    change_elsewhere(lab, 5)
    assert_equal 2, ratio(device)

    # The value before the change is that of the device, and not the kept one.
    tx = device.transaction
    tx.set(checkout, ratio_path, 7)
    tx.load
    assert_equal 5, tx.preview.changes.first.before

    # An adoption finds that the device changed after the kept view.
    stale = assert_raises(BigIP::StaleError) do
      device.adopt(checkout, owner: "shop", actor: "ops", approval: "CHG-1", expected: kept)
    end
    assert_equal "bigip.adopt.changed", stale.code

    # The write empties the cache.
    outcome = commit(device, 7)
    assert_equal 7, ratio(device)

    # A revert finds a later change by another program, although the cache does not have it.
    change_elsewhere(lab, 9)
    assert_equal 7, ratio(device)
    assert_raises(BigIP::Error) { outcome.revert }
    assert_equal 9, lab.ratio(POOL, WEB1)
  end

  def test_a_recovery_behind_a_cache_reads_from_the_device
    lab = fixture
    lose = false
    rest = rest_over do |request|
      reply = lab.answer(request)
      if lose && request.method == "PATCH" && request.target.start_with?("/mgmt/tm/transaction/")
        lose = false
        raise "the reply is lost"
      end
      reply
    end
    adaptor = BigIP::Adaptor.open({ "east-a" => cached(rest) })
    device = adaptor.device("east-a")
    assert_equal 2, ratio(device)
    lose = true
    assert_raises(BigIP::Error) { commit(device, 4) }
    refute lose
    runs = adaptor.recover
    assert_equal ["committed"], runs.map { |run| run.state.to_s }
    assert_equal [0, 4], [device.caches.first.writes, ratio(device)]
  end

  def test_caches_and_lists_nest
    lab = fixture
    rest = BigIP::RestDriver.new(BigIP::Connection.fixture(lab))
    tmsh = BigIP::TmshDriver.new(BigIP::Connection.fixture(lab))
    list = BigIP::DriverList
    trees = {
      cached(list.new(rest, tmsh), max_bytes: 1 << 20) => 1,
      list.new(cached(rest), tmsh) => 1,
      cached(list.new([cached(rest), cached(tmsh)])) => 3
    }
    trees.each do |tree, caches|
      device = device_of(tree)
      assert_equal caches, device.caches.size
      device.load(checkout)
      [11, 12].each do |value|
        commit(device, value)
        assert_equal value, ratio(device)
      end
    end
  end

  def test_a_name_belongs_to_a_real_driver
    over = BigIP::Connection.fixture(fixture)
    rest = BigIP::RestDriver.new(over)
    named = BigIP::RestDriver.new(over, name: :main)
    assert_equal [nil, "main"], [rest.name, named.name]
    assert_equal "main", device_of(cached(named)).load(checkout).observation(checkout).source
    twice = assert_raises(BigIP::InvalidError) { device_of(BigIP::DriverList.new(rest, rest)) }
    assert_equal "bigip.adaptor.drivers", twice.code
    assert_equal 2, ratio(device_of(BigIP::DriverList.new(rest, named)))
  end

  def test_the_arguments_are_checked
    rest = BigIP::RestDriver.new(BigIP::Connection.fixture(fixture))
    cache = cached(rest)
    assert_equal [rest, HOUR, 64 << 20], [cache.driver, cache.max_age, cache.max_bytes]
    assert_equal [rest, cache], BigIP::DriverList.new(rest, cache).drivers
    assert_raises(ArgumentError) { BigIP::DriverList.new }
    assert_raises(TypeError) { BigIP::DriverList.new(rest, nil) }
    assert_raises(TypeError) { cached(BigIP::TmuiDriver.new(BigIP::Connection.https("bigip.example:443", "admin"))) }
    assert_raises(TypeError) { BigIP::CachedDriver.new(rest, max_age: nil) }
    assert_raises(ArgumentError) { BigIP::CachedDriver.new(rest, max_age: -1) }
    assert_raises(ArgumentError) { cached(rest, max_bytes: 0) }
    assert_equal Float::INFINITY, BigIP::CachedDriver.new(rest, max_age: Float::INFINITY).max_age
  end
end
