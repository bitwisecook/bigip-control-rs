# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "adaptor"

module BigIP
  class Adaptor
    # Decodes one provisioned BIG-IP audit or LTM log in process. Supply
    # ordered bytes from the verified member and the host's receipt time.
    class LogReader
      SOURCES = {audit: 1, ltm: 2}.freeze
      KINDS = [nil, :created, :modified, :deleted, :renamed,
               :monitor_up, :monitor_down, :monitor_checking, :monitor_unknown,
               :session_enabled, :session_disabled, :session_unknown,
               :interrupted, :oversize_frame].freeze
      private_constant :SOURCES, :KINDS

      # The verified member and native log file supplying a stream.
      class Origin
        attr_reader :source, :authority, :member, :version, :build

        def initialize(source:, authority:, member:, version:, build:)
          raise ArgumentError, "log source must be :audit or :ltm" unless SOURCES.key?(source)

          @source = source
          @authority, @member, @version, @build = [authority, member, version, build].map do |value|
            String.new(value).freeze
          end
          freeze
        end
      end

      # A hint or gap. Code, pool and member are nil when the record has no such value.
      Evidence = Struct.new(:kind, :code, :pool, :member)
      # Independent evidence and its host receipt time at millisecond precision.
      Batch = Struct.new(:origin, :received_at, :evidence)

      attr_reader :origin

      # Starts at a fresh record boundary. A block closes the reader on exit
      # and returns the block's value.
      def self.open(origin)
        raise TypeError, "expected a LogReader::Origin" unless origin.is_a?(Origin)

        AdaptorNative.load_native
        reader = native_open(SOURCES.fetch(origin.source), origin.authority, origin.member, origin.version, origin.build)
        reader.instance_variable_set(:@origin, origin)
        return reader unless block_given?

        begin
          yield reader
        ensure
          reader.close
        end
      end

      # Supplies up to 16 KiB, producing evidence for complete records.
      # A rejected chunk consumes no bytes.
      def push(bytes, received_at:)
        millis = receipt_millis(received_at)
        batch(millis, native_push(bytes, millis))
      end

      # Discards a partial record and returns a gap. Resume at a fresh record boundary.
      def interrupted(received_at:)
        millis = receipt_millis(received_at)
        batch(millis, native_interrupted(millis))
      end

      # Releases the native reader. Earlier batches remain usable.
      def close
        native_close
      end

      private

      def receipt_millis(time)
        raise TypeError, "expected a Time for log receipt" unless time.is_a?(Time)

        millis = (time.to_r * 1000).floor
        unless millis.between?(0, AdaptorNative::MAXIMUM_CACHE_VALUE)
          raise ArgumentError, "log receipt time must be a representable Unix timestamp"
        end

        millis
      end

      def batch(millis, rows)
        evidence = rows.map do |kind, code, pool, member|
          Evidence.new(KINDS.fetch(kind), code, pool, member).freeze
        end
        Batch.new(@origin, Time.at(Rational(millis, 1000)).utc.freeze, evidence.freeze).freeze
      end
    end
  end
end
