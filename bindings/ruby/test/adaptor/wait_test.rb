# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Waits: a limit, an interrupt or an exception ends the wait and not the run.

require_relative "adaptor_case"

class WaitTest < AdaptorCase
  def test_a_limit_ends_the_wait_and_not_the_run
    lab = fixture
    exchange = Forward.new(lab, pause: 0.15)
    device = device_of(rest_over(exchange))
    pool = device.key("ltm/pool", POOL)
    tx = device.transaction(request_id: "late")
    tx.set(pool, ratio_path, 6)

    # The limit passes after the admission, while the exchange holds the write.
    tx.load
    limit = assert_raises(BigIP::WaitTimeoutError) { tx.commit(timeout: 0.3) }
    assert_kind_of Timeout::Error, limit
    assert_kind_of BigIP::Error, limit
    refute_kind_of BigIP::DeadlineError, limit
    assert_equal ["cancelled", "bigip.wait.timeout"], [limit.error_class, limit.code]

    run = nil
    500.times do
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
    refute exchange.threads.all? { |thread| thread.equal?(Thread.main) }

    assert_raises(ArgumentError) { tx.commit(timeout: 0) }
    assert_raises(TypeError) { tx.commit(timeout: "1") }
  end

  # An exchange that holds each write until the gate closes, and tells when a write starts.
  def held_exchange(lab, started, gate)
    Forward.new(lab) do |request|
      if request.method != "GET"
        started << request
        gate.pop
      end
    end
  end

  # The run of the transaction, once the library gives it.
  def run_of(tx)
    500.times do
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
    exchange = held_exchange(lab, started, gate)
    device = device_of(rest_over(exchange))
    tx = device.transaction(request_id: "interrupted")
    tx.set(device.key("ltm/pool", POOL), ratio_path, 8)
    stop = Class.new(StandardError)

    # The wait has no limit, and the exchange holds the write: only the interrupt ends the wait.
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
    refute exchange.threads.any? { |thread| thread.equal?(waiter) }
  end

  def test_timeout_timeout_ends_a_held_wait_and_not_the_run
    lab = fixture
    started = Queue.new
    gate = Queue.new
    device = device_of(rest_over(held_exchange(lab, started, gate)))
    tx = device.transaction(request_id: "timed-out")
    tx.set(device.key("ltm/pool", POOL), ratio_path, 9)
    tx.load

    before = Process.clock_gettime(Process::CLOCK_MONOTONIC)
    ended = assert_raises(Timeout::Error) { Timeout.timeout(1) { tx.commit } }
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
    device = device_of(rest_over(held_exchange(lab, started, gate)))
    tx = device.transaction(request_id: "held")
    tx.set(device.key("ltm/pool", POOL), ratio_path, 3)
    tx.load

    limit = assert_raises(BigIP::WaitTimeoutError) { tx.commit(timeout: 1) }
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
    exchange = Forward.new(lab, pause: 0.05) { |_request| seen << ticks }
    device = device_of(rest_over(exchange))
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

  def test_an_exception_of_the_exchange_is_the_cause
    lab = fixture
    offline = IOError.new("offline")
    failing = true
    device = device_of(rest_over(Forward.new(lab) { |_request| raise offline if failing }))
    pool = device.key("ltm/pool", POOL)
    error = assert_raises(BigIP::Error) { device.load(keys: [pool]) }
    assert_same offline, error.cause
    refute_includes error.message, "offline"

    stopped = catch(:stop) do
      device_of(rest_over { |_request| throw :stop, :stopped }).load(keys: [pool])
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

  def test_an_exchange_can_load_from_the_device_that_calls_it
    lab = fixture
    hook = nil
    exchange = Forward.new(lab) do |_request|
      now = hook
      hook = nil
      now&.call
    end
    device = device_of(rest_over(exchange))
    keys = [device.key("ltm/pool", POOL)]
    nested = 0
    hook = -> { nested = device.load(keys: keys).size }
    assert_equal 1, device.load(keys: keys, timeout: 20).size
    assert_equal 1, nested
  end
end
