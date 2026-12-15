# SPDX-License-Identifier: MIT

module BigIP
  # Optional counts and CPU cycles for one event and priority.
  class EventTiming
    attr_reader :event, :priority, :executions, :failures, :aborts
    attr_reader :min_cycles, :avg_cycles, :max_cycles

    def initialize(fields)
      @event = fields.fetch("event").freeze
      @priority, @executions, @failures, @aborts, @min_cycles, @avg_cycles, @max_cycles =
        fields.values_at("priority", "executions", "failures", "aborts", "min_cycles", "avg_cycles", "max_cycles")
              .map { |value| Integer(value, 10) unless value.nil? }
      freeze
    end
  end

  # Event timing rows and the optional generation and warning from rule stats.
  class RuleTiming
    attr_reader :path, :generation, :events, :warning

    def initialize(fields)
      @path = fields.fetch("path").freeze
      generation = fields.fetch("generation")
      @generation = generation.nil? ? nil : Integer(generation, 10)
      @events = fields.fetch("events").map { |row| EventTiming.new(row) }.freeze
      @warning = fields["warning"]&.freeze
      freeze
    end
  end

  # Local appliance identity verified during a read.
  class DeviceIdentity
    attr_reader :member, :version, :build

    def initialize(fields)
      @member = fields.fetch("member").freeze
      @version = fields.fetch("version").freeze
      @build = fields.fetch("build").freeze
      freeze
    end
  end

  # Verified device and counters from a connected timing read.
  class TimingSample
    attr_reader :device, :timing

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @timing = RuleTiming.new(fields.fetch("timing"))
      freeze
    end
  end
end
