# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The base of the adaptor tests in Ruby: the fixture device, and an exchange and a resolver of the
# program. The tests have the same cases as the adaptor tests of the C binding, in
# bindings/c/tests/adaptor.

require "minitest/autorun"
require "json"
require "pathname"
require "tmpdir"
require "bigip"

class AdaptorCase < Minitest::Test
  POOL = "/P/checkout"
  WEB1 = "/P/web1:8443"
  WEB2 = "/P/web2:8443"
  PROBE = "/P/probe"

  # An exchange of the program: it gives each request to the fixture, and can wait before a write.
  class Forward < BigIP::Exchange
    attr_reader :calls, :threads

    def initialize(fixture, pause: 0, &before)
      super(&nil)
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

  def device_of(drivers, providers: nil)
    BigIP::Adaptor.open({ "east-a" => drivers }, providers: providers).device("east-a")
  end

  # The REST driver over an exchange of the program.
  def rest_over(exchange = nil, verifies_tls: nil, &block)
    BigIP::RestDriver.new(BigIP::Connection.exchange(exchange, verifies_tls: verifies_tls, &block))
  end

  def ratio_path(member = WEB1)
    ["members", member, "ratio"]
  end
end
