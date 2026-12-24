# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Runs: a durable journal and a stop.

require_relative "adaptor_case"

class RunTest < AdaptorCase
  def test_a_durable_journal_finds_the_run_in_a_second_adaptor
    lab = fixture
    Dir.mktmpdir do |journal|
      first = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(BigIP::Connection.fixture(lab)) },
                                  providers: BigIP::Providers.journal(journal))
      tx = first.device("east-a").transaction(request_id: "durable")
      tx.set(first.device("east-a").key("ltm/pool", POOL), ratio_path, 3)
      run = tx.submit
      assert run.outcome.committed?
      second = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(BigIP::Connection.fixture(lab)) },
                                   providers: BigIP::Providers.journal(journal))
      assert_equal "committed", second.run(run.id).status.state
      assert_kind_of Array, second.recover
    end
  end

  def test_a_stop_ends_a_run_before_its_change
    lab = fixture
    device = device_of(BigIP::RestDriver.new(BigIP::Connection.fixture(lab)))
    tx = device.transaction.set(device.key("ltm/pool", POOL), ratio_path, 4)
    run = tx.submit
    assert_equal "admitted", run.status.state
    assert_nil run.status.cause
    stopped = run.stop
    assert_equal ["stopped", "cancelled"], [stopped.state, stopped.cause.error_class]
    assert_equal 2, lab.ratio(POOL, WEB1)
  end
end
