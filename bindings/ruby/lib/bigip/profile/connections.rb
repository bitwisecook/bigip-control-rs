# SPDX-License-Identifier: MIT

require "ipaddr"

module BigIP
  # An IPAddr with an optional route domain and port.
  class ConnectionEndpoint
    attr_reader :ip, :route_domain, :port

    def initialize(fields)
      @ip = IPAddr.new(fields.fetch("ip")).freeze
      @route_domain = fields.fetch("route_domain")
      @port = fields.fetch("port")
      freeze
    end
  end

  # Traffic counters of one leg. The direction is relative to the appliance.
  class LegCounters
    attr_reader :bytes_received, :bytes_sent, :packets_received, :packets_sent

    def initialize(fields)
      @bytes_received, @bytes_sent, @packets_received, @packets_sent =
        fields.values_at("bytes_received", "bytes_sent", "packets_received", "packets_sent")
              .map { |value| Integer(value, 10) unless value.nil? }
      freeze
    end
  end

  # Connections to one listener port, with the warning from the appliance or nil.
  class ConnectionTable
    # One connection of the table. The appliance and origin endpoints are on the origin side,
    # and can be nil.
    class Connection
      attr_reader :client, :listener, :appliance, :origin, :client_leg, :origin_leg
      attr_reader :ip_protocol, :idle_seconds, :slot, :tmm

      def initialize(fields)
        @client = ConnectionEndpoint.new(fields.fetch("client"))
        @listener = ConnectionEndpoint.new(fields.fetch("listener"))
        @appliance = ConnectionEndpoint.new(fields["appliance"]) if fields["appliance"]
        @origin = ConnectionEndpoint.new(fields["origin"]) if fields["origin"]
        @client_leg = LegCounters.new(fields.fetch("client_leg"))
        @origin_leg = LegCounters.new(fields.fetch("origin_leg"))
        @ip_protocol = fields.fetch("ip_protocol")
        @slot = fields["slot"]&.freeze
        @idle_seconds, @tmm =
          fields.values_at("idle_seconds", "tmm").map { |value| Integer(value, 10) unless value.nil? }
        freeze
      end
    end

    attr_reader :listener_port, :connections, :warning

    def initialize(fields)
      @listener_port = fields.fetch("query").fetch("listener_port")
      @connections = fields.fetch("connections").map { |row| Connection.new(row) }.freeze
      @warning = fields["warning"]&.freeze
      freeze
    end
  end

  # A connection table and the appliance that returned it. The driver compares the
  # appliance identity before and after the read.
  class ConnectionSample
    attr_reader :device, :table

    def initialize(fields)
      @device = DeviceIdentity.new(fields.fetch("device"))
      @table = ConnectionTable.new(fields.fetch("table"))
      freeze
    end
  end
end
