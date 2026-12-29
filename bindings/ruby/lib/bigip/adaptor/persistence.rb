# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../model/values"
require_relative "../profile/timing"

module BigIP
  # Matches persistence records by client, node or exact pool member.
  class PersistenceQuery
    attr_reader :by, :address, :pool, :port

    # Scope is :client, :node, or :pool_member. A pool member also needs its
    # fully qualified pool and a port from 1 through 65535.
    def initialize(address, by:, pool: nil, port: nil)
      raise TypeError, "expected a BigIP::Address" unless address.is_a?(Address)
      raise ArgumentError, "unknown persistence scope" unless [:client, :node, :pool_member].include?(by)
      raise ArgumentError, "give the route domain separately from an IPv6 interface zone" if address.ip.to_s.include?("%")

      domain = address.route_domain
      unless domain.nil? || (domain.is_a?(Integer) && domain.between?(0, 0xffff_ffff))
        raise ArgumentError, "route_domain must be an unsigned 32-bit integer"
      end
      if by == :pool_member
        unless pool.is_a?(String) && !pool.empty? && port.is_a?(Integer) && port.between?(1, 65535)
          raise ArgumentError, "a persistence member query needs a pool path and a nonzero port"
        end
      elsif !pool.nil? || !port.nil?
        raise ArgumentError, "only a pool-member query takes a pool and port"
      end
      @by, @address, @pool, @port = by, address, pool&.dup&.freeze, port
      freeze
    end

    def native # :nodoc:
      endpoint = { ip: address.ip.to_s }
      endpoint[:route_domain] = address.route_domain unless address.route_domain.nil?
      scope = { by: by, address: endpoint }
      scope.merge!(pool: pool, port: port) if by == :pool_member
      scope
    end
  end

  # A complete observation from a verified physical member and running build.
  class PersistenceCount
    attr_reader :device, :records, :query, :read_started_at

    def initialize(fields) # :nodoc:
      @device = DeviceIdentity.new(fields.fetch("device"))
      @records = fields.fetch("records")
      scope = fields.fetch("query")
      address = scope.fetch("address")
      @query = PersistenceQuery.new(Address.new(address.fetch("ip"), address["route_domain"]),
                                    by: scope.fetch("by").to_sym, pool: scope["pool"], port: scope["port"])
      time = fields.fetch("read_started_at")
      @read_started_at = Time.at(time.fetch("secs_since_epoch"), time.fetch("nanos_since_epoch"), :nanosecond).utc.freeze
      freeze
    end
  end
end
