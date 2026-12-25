# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # Keeps the answers of a driver, in memory only. A load can then give data that is not new, which is
  # your choice. It gives no kept answer to a transaction, a readback, an adoption or a recovery, and it
  # keeps no secret and no archive. A write of the adaptor empties it.
  #
  #   driver = BigIP::CachedDriver.new(BigIP::DriverList.new(rest, tmsh), max_age: 300)
  class CachedDriver
    # The limit of the memory if you do not give one: 64 MiB.
    DEFAULT_MAX_BYTES = 64 * 1024 * 1024

    # The driver behind the cache.
    attr_reader :driver
    # The longest time to keep an answer, in seconds.
    attr_reader :max_age
    # The approximate limit of the memory.
    attr_reader :max_bytes

    # The +driver+ is any driver, also a DriverList or another cache. The oldest answers go first if
    # they need more than +max_bytes+.
    def initialize(driver, max_age:, max_bytes: DEFAULT_MAX_BYTES)
      raise ArgumentError, "max_bytes must be a positive integer" unless max_bytes.is_a?(Integer) && max_bytes.positive?

      @driver = driver
      @max_age = max_age
      @max_bytes = max_bytes
      @spec = DriverSpec.check([:cached, DriverSpec.driver(driver), AdaptorNative.age(max_age), max_bytes].freeze)
      freeze
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{max_age} s #{driver.inspect}>"
    end
  end

  # Makes one driver from drivers that reach the same device, in order. A read uses the first driver that
  # answers, and the next one gives the fields that the first does not give. A write goes through the first
  # driver that can carry it. The list makes sure that all of them reach one device.
  #
  #   both = BigIP::DriverList.new(rest, tmsh)
  class DriverList
    # The drivers in order, in a frozen Array.
    attr_reader :drivers

    # The +drivers+ can also be caches or other lists. An Array is also correct.
    def initialize(*drivers)
      @drivers = drivers.flatten.freeze
      raise ArgumentError, "a list of drivers needs a driver" if @drivers.empty?

      @spec = DriverSpec.check([:list, @drivers.map { |driver| DriverSpec.driver(driver) }.freeze].freeze)
      freeze
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{drivers.inspect}>"
    end
  end
end
