# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The front door in Ruby: an adaptor, a device, a load, and a transaction with its run and
# outcome, over the fixture device. The same cases as bindings/c/tests/adaptor/front_test.c.

require "minitest/autorun"
require "json"
require "tmpdir"
require "bigip"

class FrontTest < Minitest::Test
  POOL = "/P/checkout"
  WEB1 = "/P/web1:8443"
  WEB2 = "/P/web2:8443"
  PROBE = "/P/probe"

  # A driver of the program: it gives each request to the fixture, and can wait before a write.
  class Driver
    attr_reader :calls, :threads

    def initialize(fixture, pause: 0, &before)
      @fixture = fixture
      @pause = pause
      @before = before
      @calls = 0
      @threads = []
      @lock = Mutex.new
    end

    def call(request)
      @lock.synchronize do
        @calls += 1
        @threads << Thread.current
      end
      @before&.call(request)
      sleep @pause if @pause.positive? && request.method != "GET"
      @fixture.answer(request)
    end
  end

  # A resolver of the program, with dummy values. It records each lookup.
  class Store
    attr_reader :asked

    def initialize
      @asked = []
    end

    def resolve(lookup)
      @asked << lookup.location
      { "probe-v1" => "dummy-one", "probe-v2" => BigIP::SecretValue.new("dummy-two") }[lookup.location]
    end
  end

  def fixture
    BigIP::FixtureDevice.with_pool(POOL, [[WEB1, 2], [WEB2, 1]])
  end

  def device_of(profile, providers: nil)
    BigIP::Adaptor.open({ "east-a" => profile }, providers: providers).device("east-a")
  end

  def ratio_path(member = WEB1)
    ["members", member, "ratio"]
  end

  def test_a_load_gives_a_typed_view
    device = device_of(BigIP::Profile.fixture(fixture))
    assert_equal "east-a", device.authority
    pool = device.key("ltm/pool", POOL)
    assert_equal ["ltm/pool", POOL], [pool.kind, pool.name]
    assert_equal pool, device.key("ltm/pool", POOL)
    assert pool.frozen?

    view = device.load(keys: [pool])
    assert_equal 1, view.size
    assert_kind_of Enumerable, view
    observed = view.get(pool)
    assert_equal [:present, "rest"], [observed.presence, observed.source]
    assert observed.frozen? && observed.fields.frozen?
    mode = observed.field("load-balancing-mode")
    assert_equal [:known, :text], [mode.state, mode.type]
    assert_kind_of String, mode.value
    assert_equal 2, observed.parts.size
    web1 = observed.parts.values.first
    assert_equal [2, :integer], [web1["ratio"].value, web1["ratio"].type]
    members = observed["members"]
    assert_equal :list, members.type
    assert_equal [WEB1, WEB2], members.value
    assert members.value.frozen?
    assert_equal [pool], view.map(&:key)
    assert_raises(KeyError) { view.fetch(device.key("ltm/pool", "/P/other")) }

    empty = assert_raises(BigIP::InvalidError) { device.load }
    assert_kind_of ArgumentError, empty
    assert_kind_of BigIP::Error, empty
    assert_equal ["invalid", "bigip.c.argument"], [empty.error_class, empty.code]
    refute empty.retryable?
    assert_raises(BigIP::Error) { device.key("ltm/no-such-kind", "/P/x") }
    assert_raises(TypeError) { device.load(keys: ["ltm/pool"]) }
  end

  def test_a_transaction_commits_and_reverts
    lab = fixture
    adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::Profile.rest(lab) })
    device = adaptor.device("east-a")
    pool = device.key("ltm/pool", POOL)
    tx = device.transaction(request_id: "change-1")
    assert_equal "change-1", tx.request_id
    assert_same tx, tx.set(pool, ratio_path, 5)
    assert_raises(ArgumentError) { tx.set(pool, ratio_path, nil) }
    assert_raises(TypeError) { tx.set(pool, ratio_path, 1.5) }

    tx.load
    preview = tx.preview
    assert preview.ready?
    assert_equal 1, preview.changes.size
    change = preview.changes.first
    assert_equal ["managed_change", "ltm/pool", POOL], [change.classification, change.kind, change.name]
    assert_equal ratio_path, change.path
    assert_equal [2, "set", 5], [change.before, change.operation, change.value]
    assert_equal 64, preview.digest.size
    assert_empty tx.check

    assert_nil tx.run
    outcome = tx.commit
    assert outcome.committed?
    refute_nil outcome.attempt
    assert_equal [5, 1], [lab.ratio(POOL, WEB1), lab.ratio(POOL, WEB2)]

    run = tx.run
    assert_equal run, outcome.run
    found = adaptor.run(run.id)
    assert_equal ["committed", run.id], [found.status.state, found.status.id]

    reverted = outcome.revert
    assert reverted.committed?
    assert_equal 2, lab.ratio(POOL, WEB1)
  end

  def test_edits_converge_pending_and_a_stored_preview
    lab = fixture
    device = device_of(BigIP::Profile.fixture(lab))
    pool = device.key("ltm/pool", POOL)

    later = device.transaction
    later.converge(pool, { "description" => BigIP::Pending.new("the cloud address") })
    later.load
    assert_equal "pending", later.preview.changes.first.classification
    refused = assert_raises(BigIP::Error) { later.qualify }
    assert_equal "bigip.preview.pending", refused.code

    planned = device.transaction(request_id: "plan-1")
    planned.set(pool, ratio_path, 7)
    planned.load
    stored = planned.stored
    assert stored.frozen?
    assert_equal planned.preview.digest, stored.fetch("digest")

    again = device_of(BigIP::Profile.fixture(lab))
    restored = again.restore(stored)
    assert restored.commit.committed?
    assert_equal 7, lab.ratio(POOL, WEB1)
    assert_raises(BigIP::Error) { again.restore(JSON.generate(version: 0)) }
    tampered = stored.merge("digest" => "0" * 64)
    assert_raises(BigIP::Error) { again.restore(tampered) }

    managed = device.transaction
    managed.converge(pool, { "description" => "checkout" }, managed: ["description"])
    managed.load
    assert_equal [["description"]], managed.preview.changes.map(&:path)
  end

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

  def test_a_limit_ends_the_wait_and_not_the_run
    lab = fixture
    driver = Driver.new(lab, pause: 0.15)
    device = device_of(BigIP::Profile.rest(driver))
    pool = device.key("ltm/pool", POOL)
    tx = device.transaction(request_id: "late")
    tx.set(pool, ratio_path, 6)

    limit = assert_raises(BigIP::WaitTimeoutError) { tx.commit(timeout: 0.05) }
    assert_kind_of Timeout::Error, limit
    assert_kind_of BigIP::Error, limit
    refute_kind_of BigIP::DeadlineError, limit
    assert_equal ["cancelled", "bigip.wait.timeout"], [limit.error_class, limit.code]

    run = nil
    100.times do
      run = tx.run
      break if run

      sleep 0.01
    end
    refute_nil run
    outcome = run.outcome
    assert outcome.committed?
    assert_equal 6, lab.ratio(POOL, WEB1)
    assert_equal 1, lab.commits
    assert_equal run, limit.run if limit.run_id
    # The thread of the library gave the calls to a Ruby thread of the binding.
    refute driver.threads.all? { |thread| thread.equal?(Thread.main) }

    assert_raises(ArgumentError) { tx.commit(timeout: 0) }
    assert_raises(TypeError) { tx.commit(timeout: "1") }
  end

  # A driver that holds each write until the gate closes, and tells when a write starts.
  def held_driver(lab, started, gate)
    Driver.new(lab) do |request|
      if request.method != "GET"
        started << request
        gate.pop
      end
    end
  end

  # The run of the transaction, once the library gives it.
  def run_of(tx)
    100.times do
      run = tx.run
      return run if run

      sleep 0.01
    end
    nil
  end

  def test_thread_raise_ends_a_held_wait_and_not_the_run
    lab = fixture
    started = Queue.new
    gate = Queue.new
    driver = held_driver(lab, started, gate)
    device = device_of(BigIP::Profile.rest(driver))
    tx = device.transaction(request_id: "interrupted")
    tx.set(device.key("ltm/pool", POOL), ratio_path, 8)
    stop = Class.new(StandardError)

    # The wait has no limit, and the driver holds the write: only the interrupt ends the wait.
    waiter = Thread.new { tx.commit }
    waiter.report_on_exception = false
    started.pop
    waiter.raise(stop, "stop waiting")
    ended = assert_raises(stop) { waiter.value }
    assert_equal "stop waiting", ended.message
    refute_kind_of BigIP::Error, ended

    run = run_of(tx)
    refute_nil run
    gate.close
    outcome = run.outcome
    assert outcome.committed?
    assert_equal 8, lab.ratio(POOL, WEB1)
    assert_equal 1, lab.commits
    refute driver.threads.any? { |thread| thread.equal?(waiter) }
  end

  def test_timeout_timeout_ends_a_held_wait_and_not_the_run
    lab = fixture
    started = Queue.new
    gate = Queue.new
    device = device_of(BigIP::Profile.rest(held_driver(lab, started, gate)))
    tx = device.transaction(request_id: "timed-out")
    tx.set(device.key("ltm/pool", POOL), ratio_path, 9)

    before = Process.clock_gettime(Process::CLOCK_MONOTONIC)
    ended = assert_raises(Timeout::Error) { Timeout.timeout(0.1) { tx.commit } }
    refute_kind_of BigIP::Error, ended
    assert_operator Process.clock_gettime(Process::CLOCK_MONOTONIC) - before, :<, 5
    refute started.empty?

    run = run_of(tx)
    refute_nil run
    gate.close
    assert run.outcome.committed?
    assert_equal 9, lab.ratio(POOL, WEB1)
    assert_equal 1, lab.commits
  end

  def test_a_limit_ends_a_held_wait_with_the_run
    lab = fixture
    started = Queue.new
    gate = Queue.new
    device = device_of(BigIP::Profile.rest(held_driver(lab, started, gate)))
    tx = device.transaction(request_id: "held")
    tx.set(device.key("ltm/pool", POOL), ratio_path, 3)

    limit = assert_raises(BigIP::WaitTimeoutError) { tx.commit(timeout: 0.1) }
    assert_equal ["cancelled", "bigip.wait.timeout"], [limit.error_class, limit.code]
    refute started.empty?
    run = run_of(tx)
    refute_nil run
    assert_equal run.id, limit.run_id
    assert_equal run, limit.run
    gate.close
    assert run.outcome.committed?
    assert_equal [3, 1], [lab.ratio(POOL, WEB1), lab.commits]
  end

  def test_another_ruby_thread_runs_during_a_wait
    lab = fixture
    ticks = 0
    running = true
    heartbeat = Thread.new do
      while running
        ticks += 1
        Thread.pass
      end
    end
    seen = []
    driver = Driver.new(lab, pause: 0.05) { |_request| seen << ticks }
    device = device_of(BigIP::Profile.rest(driver))
    tx = device.transaction
    tx.set(device.key("ltm/pool", POOL), ratio_path, 4)
    before = ticks
    assert tx.commit(timeout: 10).committed?
    after = ticks
    running = false
    heartbeat.join
    assert_operator after, :>, before
    assert_operator seen.last, :>, seen.first
    assert_equal 4, lab.ratio(POOL, WEB1)
  end

  def test_an_exception_of_the_driver_is_the_cause
    lab = fixture
    offline = IOError.new("offline")
    failing = true
    device = device_of(BigIP::Profile.rest(Driver.new(lab) { |_request| raise offline if failing }))
    pool = device.key("ltm/pool", POOL)
    error = assert_raises(BigIP::Error) { device.load(keys: [pool]) }
    assert_same offline, error.cause
    refute_includes error.message, "offline"

    stopped = catch(:stop) do
      device_of(BigIP::Profile.rest { |_request| throw :stop, :stopped }).load(keys: [pool])
    end
    assert_equal :stopped, stopped

    failing = false
    assert_equal 1, device.load(keys: [pool]).size
    GC.stress = true
    begin
      assert_equal 2, device.load(keys: [pool]).get(pool).parts.size
    ensure
      GC.stress = false
    end
  end

  def test_a_durable_journal_finds_the_run_in_a_second_adaptor
    lab = fixture
    Dir.mktmpdir do |journal|
      first = BigIP::Adaptor.open({ "east-a" => BigIP::Profile.fixture(lab) },
                                  providers: BigIP::Providers.journal(journal))
      tx = first.device("east-a").transaction(request_id: "durable")
      tx.set(first.device("east-a").key("ltm/pool", POOL), ratio_path, 3)
      run = tx.submit
      assert run.outcome.committed?
      second = BigIP::Adaptor.open({ "east-a" => BigIP::Profile.fixture(lab) },
                                   providers: BigIP::Providers.journal(journal))
      assert_equal "committed", second.run(run.id).status.state
      assert_kind_of Array, second.recover
    end
  end

  def adopt(device, pool, owner = "shop", **extra)
    device.adopt([pool], owner: owner, managed: ["members"], actor: "ops", approval: "CHG-1", **extra)
  end

  def test_an_adoption_is_a_claim_in_the_journal_and_writes_nothing
    lab = fixture
    Dir.mktmpdir do |journal|
      providers = BigIP::Providers.journal(journal)
      device = device_of(BigIP::Profile.fixture(lab), providers: providers)
      pool = device.key("ltm/pool", POOL)
      review = device.load(keys: [pool])
      claim, = adopt(device, pool, expected: review)
      assert_equal ["shop", ["members"], "ops", "CHG-1"], [claim.owner, claim.managed, claim.actor, claim.approval]
      assert_equal [pool, "east-a"], [claim.key, claim.authority]
      refute_nil claim.revision
      assert claim.frozen? && claim.managed.frozen?
      later = device_of(BigIP::Profile.fixture(lab), providers: providers)
      assert_equal [claim], later.claims([pool])
    end
    assert_equal 0, lab.writes
  end

  def test_a_claim_blocks_another_owner_until_it_is_relinquished
    lab = fixture
    device = device_of(BigIP::Profile.fixture(lab))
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
    device = device_of(BigIP::Profile.fixture(fixture))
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

  def test_a_stop_ends_a_run_before_its_change
    lab = fixture
    device = device_of(BigIP::Profile.fixture(lab))
    tx = device.transaction.set(device.key("ltm/pool", POOL), ratio_path, 4)
    run = tx.submit
    assert_equal "admitted", run.status.state
    assert_equal "stopped", run.stop.state
    assert_equal 2, lab.ratio(POOL, WEB1)
  end

  def test_a_prepared_transaction_switches_on_commit_or_stops
    lab = fixture
    lab.add_portal("/P/portal")
    device = device_of(BigIP::Profile.fixture(lab))
    pool = device.key("ltm/pool", POOL)
    item = device.key("apm/policy/policy-item", "/P/portal_ent")

    tx = device.transaction.set(item, ["caption"], "Begin").set(pool, ratio_path, 7)
    tx.hold_limit = 120
    prepared = tx.prepare
    assert_kind_of BigIP::Prepared, prepared
    assert prepared.frozen?
    assert prepared.preview.ready?
    assert_equal prepared.run, tx.run
    assert_equal "prepared", prepared.run.status.state
    assert_equal [2, 6], [lab.ratio(POOL, WEB1), lab.locks]
    assert prepared.commit.committed?
    assert_equal [7, 0], [lab.ratio(POOL, WEB1), lab.locks]
    # A commit uses the handle up.
    done = assert_raises(BigIP::ConflictError) { prepared.stop }
    assert_equal "bigip.prepare.done", done.code

    # A stop gives up the locks and leaves traffic alone.
    other = device.transaction.set(item, ["caption"], "Again").set(pool, ratio_path, 3)
    assert_equal "stopped", other.prepare.stop.state
    assert_equal [7, 0], [lab.ratio(POOL, WEB1), lab.locks]
    assert_raises(ArgumentError) { other.hold_limit = -1 }
  end

  def test_an_owner_that_traffic_uses_changes_by_copy_or_in_place
    lab = fixture
    lab.add_portal("/P/portal").serve("/P/vs", "/P/portal")
    device = device_of(BigIP::Profile.fixture(lab))
    item = device.key("apm/policy/policy-item", "/P/portal_ent")
    profile = device.key("apm/profile/access", "/P/portal")

    tx = device.transaction.set(item, ["caption"], "Begin")
    refused = assert_raises(BigIP::InvalidError) { tx.activation(profile, "maybe") }
    assert_includes refused.message, "maybe"
    tx.activation(profile, "in-place").load
    preview = tx.preview
    assert preview.ready?
    assert_equal 1, preview.in_place.size
    owner = preview.in_place.first
    assert_kind_of BigIP::InPlaceOwner, owner
    assert owner.frozen?
    assert_includes owner.reason, "before the switch"
    assert tx.commit.committed?
    # In place: the virtual server keeps the profile, with no copy.
    assert_equal 2, lab.virtual_profiles("/P/vs")

    # A kind without a choice of activation is a blocker.
    other = device.transaction.activation(device.key("ltm/pool", POOL), "copy").load
    assert_equal ["bigip.activation.kind"], other.preview.blocker_codes
  end

  def test_an_archive_is_read_only
    archive = File.expand_path("../../../../fixtures/archive-objects.scf", __dir__)
    device = device_of(BigIP::Profile.archive("archive-objects.scf", File.binread(archive)))
    backend = device.key("ltm/pool", "/Tenant/App/backend")
    observed = device.load(keys: [backend]).fetch(backend)
    assert_equal [:present, "archive"], [observed.presence, observed.source]
    tx = device.transaction
    tx.set(backend, ["description"], "changed")
    refused = assert_raises(BigIP::UnsupportedError) { tx.commit }
    assert_equal "bigip.qualify.read-only", refused.code
  end

  def test_an_ordered_profile_reads_and_writes_through_its_first_driver
    lab = fixture
    driver = Driver.new(lab)
    profile = BigIP::Profile.ordered([BigIP::Profile.tmsh(lab), BigIP::Profile.rest(driver)])
    assert_equal :ordered, profile.kind
    device = device_of(profile)
    pool = device.key("ltm/pool", POOL)
    view = device.load(keys: [pool])
    observed = view.fetch(pool)
    # tmsh answers first and gives each field that it reads.
    assert_equal "tmsh", observed.source
    name = observed.fields.keys.first
    refute_nil name
    assert_equal "tmsh", observed.source_of(name)
    assert_empty observed.sources
    assert observed.sources.frozen?
    view.differences.each do |difference|
      assert_kind_of BigIP::SourceDifference, difference
      assert_equal "tmsh", difference.source
      refute_empty difference.others
      assert_equal difference.others, observed.differences.fetch(difference.field) if difference.key == pool
    end

    tx = device.transaction(request_id: "ordered-1")
    tx.set(pool, ratio_path, 5)
    tx.load
    # tmsh carries the whole change, so it is one switch, not groups.
    assert_empty tx.preview.groups
    assert_same tx, tx.accept_ordered
    outcome = tx.commit
    assert outcome.committed?
    assert_equal 5, lab.ratio(POOL, WEB1)
    assert_same outcome, outcome.accept_ordered
  end

  def test_an_ordered_profile_takes_only_rest_and_tmsh
    profile = BigIP::Profile.ordered([BigIP::Profile.fixture(fixture), BigIP::Profile.archive("a.scf", "")])
    refused = assert_raises(BigIP::InvalidError) { BigIP::Adaptor.open({ "east-a" => profile }) }
    assert_equal "bigip.profile.drivers", refused.code
    assert_raises(TypeError) { BigIP::Profile.ordered([BigIP::Profile.fixture(fixture), "rest"]) }
    assert_raises(TypeError) { BigIP::Profile.tmsh("lab") }
  end

  def test_the_values_are_immutable_and_hide_their_providers
    profile = BigIP::Profile.rest(->(_request) { [200, {}, "dummy-one"] })
    assert profile.frozen?
    refute_includes profile.inspect, "Proc"
    providers = BigIP::Providers.in_memory(secrets: ->(_lookup) { "dummy-one" })
    assert providers.secrets?
    refute_includes providers.inspect, "Proc"
    assert_raises(NoMethodError) { BigIP::View.new("east-a", []) }
    assert_raises(ArgumentError) { BigIP::Profile.rest }
    assert_raises(TypeError) { BigIP::Adaptor.open({ "east-a" => "rest" }) }
  end
end
