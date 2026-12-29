# SPDX-License-Identifier: MIT

module BigIP
  # Counts and CPU cycles for one event and priority. A counter is nil if the response
  # does not contain it.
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

  # The timing counters of one iRule. The generation and the warning can be nil.
  class RuleTiming
    attr_reader :path, :generation, :events, :warning

    # Decodes the original JSON body of a saved rule stats response.
    def self.parse(rule, document)
      new(Protocol.invoke("profile_timing_decode", { rule: rule, document: document }))
    end

    def initialize(fields)
      @path = fields.fetch("path").freeze
      generation = fields.fetch("generation")
      @generation = generation.nil? ? nil : Integer(generation, 10)
      @events = fields.fetch("events").map { |row| EventTiming.new(row) }.freeze
      @warning = fields["warning"]&.freeze
      freeze
    end
  end

  # The software of a device: its version, such as "21.1.0", and its build, such as "0.0.3". A sample
  # also has the member: the appliance that returned it.
  class DeviceIdentity
    attr_reader :member, :version, :build

    def initialize(fields)
      @member = fields["member"]&.freeze
      @version = fields.fetch("version").freeze
      @build = fields.fetch("build").freeze
      freeze
    end

    def to_s
      "#{version} build #{build}"
    end
  end

  # Timing counters and the appliance that returned them.
  class TimingSample
    attr_reader :device, :timing

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @timing = RuleTiming.new(fields.fetch("timing"))
      freeze
    end
  end
end
