# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "bigip"
require "minitest/autorun"

class LogReaderTest < Minitest::Test
  Reader = BigIP::Adaptor::LogReader

  def origin(source)
    Reader::Origin.new(source: source, authority: "site", member: "machineId:lab",
                       version: "21.1.0.4", build: "0.0.3")
  end

  def test_audit_chunks_and_close
    scope = origin(:audit)
    at = Time.at(Rational(100_123_456, 1_000_000))
    head = "Dec 28 04:14:30 foreign-host notice tmsh[4]: 01420002:5: AUDIT - pid=4 status=[Command OK] ".b
    tail = "cmd_data=modify ltm pool /Common/backend description never-retained\n".b
    reader = nil
    batch = Reader.open(scope) do |log|
      reader = log
      assert_empty log.push(head, received_at: at).evidence
      assert_raises(ArgumentError) { log.push("\0".b * 16_385, received_at: at) }
      assert_raises(ArgumentError) { log.push(tail, received_at: Time.at(-1)) }
      log.push(tail, received_at: at)
    end
    assert_raises(IOError) { reader.interrupted(received_at: at) }
    assert_nil reader.close
    assert_same scope, batch.origin
    assert_equal Time.at(Rational(100_123, 1000)), batch.received_at
    assert_equal 1, batch.evidence.size
    hint = batch.evidence.fetch(0)
    assert_equal [:modified, "01420002", "/Common/backend", nil], hint.to_a
    refute_includes batch.inspect, "never-retained"
    assert batch.frozen?
    assert batch.evidence.frozen?
    assert hint.frozen?
    assert hint.pool.frozen?
  end

  def test_gaps_and_fresh_ltm_evidence
    at = Time.at(100)
    header = "Dec 24 03:55:37 foreign-host notice mcpd[4]: ".b
    tail = "01070638:5: Pool /Common/backend member 192.0.2.20:443 monitor status down.\n".b
    Reader.open(origin(:ltm)) do |log|
      assert_empty log.push(header, received_at: at).evidence
      assert_equal [[:interrupted, nil, nil, nil]], log.interrupted(received_at: at).evidence.map(&:to_a)
      assert_empty log.push(tail, received_at: at).evidence
      assert_empty log.push("\0".b * 16_384, received_at: at).evidence
      batch = log.push("overflow\n".b + header + tail, received_at: at)
      assert_equal [[:oversize_frame, nil, nil, nil],
                    [:monitor_down, "01070638", "/Common/backend", "192.0.2.20:443"]],
                   batch.evidence.map(&:to_a)
    end
  end
end
