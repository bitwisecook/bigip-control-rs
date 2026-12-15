# SPDX-License-Identifier: MIT

module BigIP
  # The snapshot could not establish a requested object property.
  class ProjectionUnavailable < KeyError
    attr_reader :object, :property, :state

    def initialize(object, property, state)
      @object = object
      @property = property
      @state = state
      super("#{object.name}.#{property}: #{state}")
    end
  end

  # Read-only managed objects backed by a saved SCF, UCS or QKView.
  class ArchiveAdaptor
    attr_reader :path, :format, :authority

    def initialize(client, path, format:, authority:, passphrase: nil)
      unless [:scf, :ucs, :qkview].include?(format)
        raise ArgumentError, "expected :scf, :ucs or :qkview"
      end

      @client = client
      @path = path.to_s.dup.freeze
      @format = format
      @authority = authority.dup.freeze
      @driver = { kind: "archive", path: @path, format: format, passphrase: passphrase&.dup&.freeze }.freeze
    end

    # Bind an LTM virtual server.
    def virtual_server(path)
      ManagedVirtualServer.new(self, path, :virtual)
    end

    # Bind an LTM pool.
    def pool(path)
      ManagedPool.new(self, path, :pool)
    end

    # Bind an iRule.
    def rule(path)
      ManagedRule.new(self, path, :rule)
    end

    # Bind an LTM monitor.
    def monitor(path)
      ManagedMonitor.new(self, path, :monitor)
    end

    # Bind a BIG-IP DNS pool.
    def dns_pool(path)
      ManagedDnsPool.new(self, path, :dns_pool)
    end

    # Bind a BIG-IP DNS Wide IP.
    def wide_ip(path)
      ManagedWideIp.new(self, path, :wide_ip)
    end

    # Preserve the snapshot's availability, revision and read-only state.
    def observe(object, *fields)
      data = @client.invoke("managed_observe", driver: @driver, id: object.to_h,
                            fields: fields.map(&:to_s)).fetch("observation")
      EstateObservation.new(
        object: object, state: data.fetch("state").to_sym, revision: data["revision"],
        owner: data["owner"], value: data["value"], restorable: data["restorable"]
      )
    end

    # Parse snapshot endpoints in their original order.
    def endpoints(sources)
      return [] if sources.empty?

      @client.endpoints(sources)
    end

    # Describe the archive without including its passphrase.
    def inspect
      "#<#{self.class} format=#{format.inspect} path=#{path.inspect} authority=#{authority.inspect}>"
    end
  end

  # An object identity bound to a read-only archive.
  class ManagedObject
    attr_reader :id, :path
    attr_reader :archive

    def initialize(archive, path, kind)
      @archive = archive
      @path = path.is_a?(ObjectPath) ? path : ObjectPath.new(path)
      @id = ObjectIdentity.new(authority: archive.authority, partition: @path.partition,
                               kind: kind, name: @path.to_s.freeze).freeze
    end

    # Read selected properties and retain an explicit availability state.
    def observe(*fields)
      archive.observe(id, *fields)
    end

    private

    def property(field)
      snapshot = observe(field)
      unless snapshot.state == :present && snapshot.value.key?(field)
        raise ProjectionUnavailable.new(id, field, snapshot.state)
      end

      snapshot.value.fetch(field)
    end

    def link(factory, reference)
      return unless reference

      qualified = reference.start_with?("/") ? reference : "#{path.folder}/#{reference}"
      archive.public_send(factory, qualified)
    end
  end

  # A bound virtual server and its outgoing LTM references.
  class ManagedVirtualServer < ManagedObject
    def destination
      archive.endpoints([property("destination")]).first
    end

    def pool
      link(:pool, property("pool"))
    end

    def rules
      property("rule_paths").map { |rule| link(:rule, rule) }
    end
  end

  # A named pool member with an optional resolved endpoint.
  ManagedPoolMember = Struct.new(:pool, :name, :endpoint, keyword_init: true)

  # A bound LTM pool with named members and native monitor policy.
  class ManagedPool < ManagedObject
    # Endpoint-shaped member names as written in the configuration.
    def configured_endpoints
      archive.endpoints(property("members"))
    end

    # Member names and any resolvable endpoints.
    def members
      rows = property("member_endpoints")
      endpoints = archive.endpoints(rows.filter_map { |row| row.fetch("endpoint") }).each
      rows.map do |row|
        endpoint = row.fetch("endpoint") && endpoints.next
        ManagedPoolMember.new(pool: self, name: row.fetch("name"), endpoint: endpoint).freeze
      end
    end

    def monitor_policy
      MonitorPolicy.from_projection(property("monitor_policy"))
    end

    def monitors
      monitor_policy.monitors.map { |monitor| link(:monitor, monitor.to_s) }
    end
  end

  # A bound iRule and its Tcl source.
  class ManagedRule < ManagedObject
    def source
      property("source")
    end
  end

  # A bound LTM monitor with timing values in seconds.
  class ManagedMonitor < ManagedObject
    def type
      property("type")
    end

    def interval
      property("interval")
    end

    def timeout
      property("timeout")
    end
  end

  # A bound BIG-IP DNS pool with server-qualified member names.
  class ManagedDnsPool < ManagedObject
    def record_type
      property("record_type")
    end

    def member_names
      property("members")
    end
  end

  # A bound Wide IP with outgoing BIG-IP DNS pool references.
  class ManagedWideIp < ManagedObject
    def record_type
      property("record_type")
    end

    def pools
      property("pools").map { |pool| link(:dns_pool, pool) }
    end
  end
end
