# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Caches and ordered drivers.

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

  def ratio(device)
    device.load(checkout)[checkout].members[WEB1].ratio
  end

  def kept(device, max_age: HOUR)
    device.load_kept(checkout, max_age: max_age)[checkout].members[WEB1].ratio
  end

  def ordered(*children)
    BigIP::ListDriver.new(children, rule: :ordered)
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

    view = device.load_kept(checkout, max_age: HOUR)
    assert_equal [2, requests], [view[checkout].members[WEB1].ratio, exchange.calls]
    assert_includes start..answered, view.read_at
    assert_equal 1, device.caches.size
    cache = device.caches.first
    assert_predicate cache, :frozen?
    [cache.entries, cache.bytes, cache.hits, cache.misses].each { |number| assert_operator number, :>, 0 }
    assert_equal 0, cache.writes

    # A plain load asks the device, and the cache keeps the new answer.
    assert_equal [5, 5], [ratio(device), kept(device)]
    change_elsewhere(lab, 6)
    assert_equal [5, 6], [kept(device), kept(device, max_age: 0)]
    change_elsewhere(lab, 7)
    assert_same device, device.clear_caches
    assert_equal 0, device.caches.first.entries
    assert_equal 7, kept(device)
  end

  def test_names_use_the_cache_on_request
    exchange = Forward.new(fixture)
    device = device_of(cached(rest_over(exchange)))
    assert_equal [checkout], device.names(BigIP::Model::Ltm::Pool)
    requests = exchange.calls
    assert_equal [checkout], device.names_kept("ltm/pool", max_age: HOUR, timeout: 10)
    assert_equal requests, exchange.calls
    assert_equal [checkout], device.names("ltm/pool")
    assert_operator exchange.calls, :>, requests
    assert_raises(ArgumentError) { device.names_kept("ltm/pool", max_age: -1) }
    assert_raises(BigIP::Error) { device.names("ltm/no-such-kind") }
  end

  def test_a_write_never_uses_a_kept_answer
    lab = fixture
    device = device_of(cached(BigIP::RestDriver.new(BigIP::Connection.fixture(lab))))
    before = device.load(checkout)
    change_elsewhere(lab, 5)
    assert_equal 2, kept(device)

    # The value before the change is that of the device, and not the kept one.
    tx = device.transaction
    tx.set(checkout, ratio_path, 7)
    tx.load
    assert_equal 5, tx.preview.changes.first.before

    # An adoption finds that the device changed after the kept view.
    stale = assert_raises(BigIP::StaleError) do
      device.adopt(checkout, owner: "shop", actor: "ops", approval: "CHG-1", expected: before)
    end
    assert_equal "bigip.adopt.changed", stale.code

    # The write empties the cache.
    outcome = commit(device, 7)
    assert_equal 7, kept(device)

    # A revert finds a later change by another program, although the cache does not have it.
    change_elsewhere(lab, 9)
    assert_equal 7, kept(device)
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
    assert_equal [0, 4], [device.caches.first.writes, kept(device)]
  end

  def test_caches_and_ordered_drivers_nest
    lab = fixture
    rest = BigIP::RestDriver.new(BigIP::Connection.fixture(lab))
    tmsh = BigIP::TmshDriver.new(BigIP::Connection.fixture(lab))
    trees = {
      cached(ordered(rest, tmsh), max_bytes: 1 << 20) => 1,
      ordered(cached(rest), tmsh) => 1,
      cached(ordered(cached(rest), cached(tmsh))) => 3
    }
    trees.each do |tree, caches|
      device = device_of(tree)
      assert_equal caches, device.caches.size
      device.load(checkout)
      [11, 12].each do |value|
        commit(device, value)
        assert_equal value, kept(device)
      end
    end
  end

  def test_a_name_belongs_to_a_real_driver
    over = BigIP::Connection.fixture(fixture)
    rest = BigIP::RestDriver.new(over)
    named = BigIP::RestDriver.new(over, name: :main)
    assert_equal [nil, "main"], [rest.name, named.name]
    assert_equal "main", device_of(cached(named)).load(checkout).observation(checkout).source
    twice = assert_raises(BigIP::InvalidError) { device_of(ordered(rest, rest)) }
    assert_equal "bigip.adaptor.drivers", twice.code
    assert_equal 2, ratio(device_of(ordered(rest, named)))
  end
end
