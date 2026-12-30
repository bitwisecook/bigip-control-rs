# SPDX-License-Identifier: MIT

require_relative "timing"

module BigIP
  # A window of absolute UTC times. The start is exclusive and the finish inclusive.
  class RrdQuery
    DATASETS = %i[cpu memory throughput connections].freeze

    attr_reader :dataset, :start, :finish, :resolution_seconds

    def initialize(dataset:, start:, finish:, resolution_seconds:)
      raise ArgumentError, "dataset must be one of #{DATASETS.join(', ')}" unless DATASETS.include?(dataset)

      unless [start, finish].all? { |time| time.is_a?(Time) && time.nsec.zero? } &&
             start.to_i.positive? && start < finish && finish.to_i <= (1 << 63) - 1
        raise ArgumentError, "start and finish must be increasing positive whole-second times"
      end
      unless resolution_seconds.is_a?(Integer) && (1..0xffff_ffff).cover?(resolution_seconds)
        raise ArgumentError, "resolution_seconds must be a positive unsigned 32-bit integer"
      end

      @dataset = dataset
      @start = start.getutc.freeze
      @finish = finish.getutc.freeze
      @resolution_seconds = resolution_seconds
      freeze
    end

    def to_h # :nodoc:
      { dataset: dataset, start: start.to_i, end: finish.to_i, resolution: resolution_seconds }
    end
  end

  # One consolidated observation. A nil reading is unknown.
  class RrdRow
    attr_reader :time, :values

    def initialize(fields) # :nodoc:
      @time = Time.at(fields.fetch("unix_seconds")).utc.freeze
      @values = fields.fetch("values").freeze
      freeze
    end
  end

  # RRD history from one appliance, verified before and after the read.
  class RrdSample
    attr_reader :device, :read_started_at, :query, :columns, :observed_step_seconds, :rows

    def initialize(fields, query) # :nodoc:
      history = fields.fetch("history")
      @device = DeviceIdentity.new(fields.fetch("device"))
      @read_started_at = Time.at(Rational(fields.fetch("read_started_at_ms"), 1000)).utc.freeze
      @query = query
      @columns = history.fetch("columns").map(&:freeze).freeze
      @observed_step_seconds = history.fetch("observed_step_seconds")
      @rows = history.fetch("rows").map { |row| RrdRow.new(row) }.freeze
      freeze
    end
  end
end
