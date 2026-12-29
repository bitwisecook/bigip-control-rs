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

  # One endpoint selector for a scoped connection lookup. Provide an exact IPAddr,
  # a positive port, or both. A route domain is valid only with an address.
  class EndpointMatch
    attr_reader :ip, :route_domain, :port

    def initialize(ip: nil, route_domain: nil, port: nil)
      unless ip.nil? || (ip.is_a?(IPAddr) && (ip.ipv4? || ip.zone_id.nil?) && ip.prefix == (ip.ipv4? ? 32 : 128))
        raise ArgumentError, "ip must be a single IPAddr without an interface zone"
      end
      unless route_domain.nil? || (ip && route_domain.is_a?(Integer) && (0..0xffff_ffff).cover?(route_domain))
        raise ArgumentError, "route_domain must be an unsigned 32-bit integer used with an IP address"
      end
      unless port.nil? || (port.is_a?(Integer) && (1..65_535).cover?(port))
        raise ArgumentError, "port must be an integer from 1 to 65535"
      end
      raise ArgumentError, "select an IP address or port" if ip.nil? && port.nil?

      @ip = ip&.dup&.freeze
      @route_domain = route_domain
      @port = port
      freeze
    end

    def to_wire # :nodoc:
      if ip.nil?
        { type: "port", port: port }
      else
        fields = { type: port.nil? ? "address" : "socket", ip: ip.to_s }
        fields[:route_domain] = route_domain unless route_domain.nil?
        fields[:port] = port unless port.nil?
        fields
      end
    end
  end

  # A scoped connection-table observation from a physical member.
  class ConnectionLookupSample
    attr_reader :device, :endpoints, :max_rows, :read_started_at, :connections, :warning

    def initialize(fields) # :nodoc:
      query = fields.fetch("query")
      @device = DeviceIdentity.new(fields.fetch("device"))
      @endpoints = query.fetch("endpoints").to_h do |role, match|
        ip = match["ip"] && IPAddr.new(match.fetch("ip"))
        [role.to_sym, EndpointMatch.new(ip: ip, route_domain: match["route_domain"], port: match["port"])]
      end.freeze
      @max_rows = query.fetch("max_rows")
      time = fields.fetch("read_started_at")
      @read_started_at = Time.at(time.fetch("secs_since_epoch"), time.fetch("nanos_since_epoch"), :nanosecond).utc.freeze
      @connections = fields.fetch("connections").map { |row| ConnectionTable::Connection.new(row) }.freeze
      @warning = fields["warning"]&.freeze
      freeze
    end
  end
end
