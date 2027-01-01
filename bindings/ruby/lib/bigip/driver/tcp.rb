# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../model/types"
require_relative "../profile/timing"

module BigIP
  # The exact source and destination on the client side of a TCP connection.
  class TcpTuple
    attr_reader :client, :listener

    def initialize(client:, listener:)
      unless client.is_a?(Endpoint) && listener.is_a?(Endpoint)
        raise TypeError, "both TCP endpoints must be BigIP::Endpoint values"
      end

      @client = client
      @listener = listener
      freeze
    end

    def self.from_wire(fields) # :nodoc:
      client, listener = Endpoint.parse_all(fields.values_at("client", "listener"))
      new(client: client, listener: listener)
    end

    def to_wire # :nodoc:
      { client: wire_endpoint(client), listener: wire_endpoint(listener) }
    end

    private

    def wire_endpoint(endpoint)
      unless endpoint.ip && !endpoint.folder && !endpoint.route_domain.nil? && endpoint.port&.positive?
        raise ArgumentError, "the TCP endpoint requires a literal unqualified IP address, port and explicit route domain"
      end

      { ip: endpoint.ip.to_s, route_domain: endpoint.route_domain, port: endpoint.port }
    end
  end

  # The reviewed traffic group and its complete CM member set. Local identifies the appliance
  # that must own the group throughout the read.
  class TcpOwnerScope
    attr_reader :group, :local, :members

    def initialize(group:, local:, members:)
      @group = group.to_s.dup.freeze
      @local = local.to_s.dup.freeze
      @members = members.map { |member| member.to_s.dup.freeze }.freeze
      freeze
    end

    def to_wire # :nodoc:
      { group: group, local: local, members: members }
    end
  end

  # The exact virtual server and virtual address paths. Omit owner for a local-only address.
  class TcpListenerScope
    attr_reader :virtual_server, :virtual_address, :owner

    def initialize(virtual_server:, virtual_address:, owner: nil)
      unless owner.nil? || owner.is_a?(TcpOwnerScope)
        raise TypeError, "the owner must be a BigIP::TcpOwnerScope"
      end

      @virtual_server = virtual_server.to_s.dup.freeze
      @virtual_address = virtual_address.to_s.dup.freeze
      @owner = owner
      freeze
    end

    def to_wire # :nodoc:
      { kind: "listener", virtual_server: virtual_server, virtual_address: virtual_address, owner: owner&.to_wire }
    end
  end

  # The one matching row, with separately optional server-side source and origin endpoints.
  class TcpConnection
    attr_reader :client_side, :translated_source, :origin

    def initialize(fields) # :nodoc:
      @client_side = TcpTuple.from_wire(fields.fetch("client_side"))
      @translated_source = fields["translated_source"] && Endpoint.parse(fields.fetch("translated_source"))
      @origin = fields["origin"] && Endpoint.parse(fields.fetch("origin"))
      freeze
    end
  end

  # Owned evidence from one appliance. The match is :absent, :unique or :ambiguous.
  # Only a unique match returns a connection. observed_at is an exact UTC Time.
  class TcpSample
    attr_reader :device, :query, :observed_at, :match, :count, :connection

    def initialize(fields) # :nodoc:
      @device = DeviceIdentity.new(fields.fetch("device"))
      @query = TcpTuple.from_wire(fields.fetch("query"))
      seconds, nanos = Integer(fields.fetch("observed_at_unix_ns"), 10).divmod(1_000_000_000)
      @observed_at = Time.at(seconds, nanos, :nanosecond).utc.freeze
      result = fields.fetch("result")
      @match = result.fetch("match").to_sym
      @count = result.fetch("count")
      @connection = match == :unique ? TcpConnection.new(result.fetch("connection")) : nil
      freeze
    end
  end
end
