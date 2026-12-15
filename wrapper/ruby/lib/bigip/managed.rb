# SPDX-License-Identifier: MIT

module BigIP
  # The driver could not establish a requested object property.
  class ProjectionUnavailable < KeyError
    attr_reader :object, :property, :state

    def initialize(object, property, state)
      @object = object
      @property = property
      @state = state
      super("#{object.name}.#{property}: #{state}")
    end
  end

  # Read-only objects bound to a driver and configuration authority.
  class ReadAdaptor
    attr_reader :authority

    def initialize(client, configuration, authority:)
      @client = client
      @configuration = configuration
      @authority = authority.dup.freeze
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

    # Preserve the read state, revision and availability.
    def observe(object, *fields)
      data = @client.invoke("managed_observe", driver: @configuration, id: object.to_h,
                            fields: fields.map(&:to_s)).fetch("observation")
      EstateObservation.new(
        object: object, state: data.fetch("state").to_sym, revision: data["revision"],
        owner: data["owner"], value: data["value"], restorable: data["restorable"]
      )
    end

    # Sample both legs of connections to a listener port over native REST.
    # A rejected read or change of device raises BindingError.
    def sample_connections(listener_port)
      unless listener_port.is_a?(Integer) && (0..65_535).cover?(listener_port)
        raise ArgumentError, "listener_port must be an integer from 0 to 65535"
      end

      ConnectionSample.new(@client.invoke("connection_sample", driver: @configuration, listener_port: listener_port))
    end

    # Read a rule's timing while verifying the bound REST appliance.
    def sample_rule_timing(path)
      unless @configuration.fetch(:kind) == "rest" && !@configuration[:tmsh]
        raise ArgumentError, "rule timing requires direct REST"
      end

      TimingSample.new(@client.invoke("profile_timing_sample", driver: @configuration, rule: path.to_s))
    end

    # Parse endpoints in their original order.
    def endpoints(sources)
      return [] if sources.empty?

      @client.endpoints(sources)
    end

    # Describe the authority without exposing the driver credentials.
    def inspect
      "#<#{self.class} authority=#{authority.inspect}>"
    end
  end

  # An object identity bound to a read-only adaptor.
  class ManagedObject
    attr_reader :id, :path, :adaptor
    alias archive adaptor

    def initialize(adaptor, path, kind)
      @adaptor = adaptor
      @path = path.is_a?(ObjectPath) ? path : ObjectPath.new(path)
      @id = ObjectIdentity.new(authority: adaptor.authority, partition: @path.partition,
                               kind: kind, name: @path.to_s.freeze).freeze
    end

    # Read selected properties and retain an explicit availability state.
    def observe(*fields)
      adaptor.observe(id, *fields)
    end

    private

    def property(field)
      observation = observe(field)
      unless observation.state == :present && observation.value.key?(field)
        raise ProjectionUnavailable.new(id, field, observation.state)
      end

      observation.value.fetch(field)
    end

    def observe_fields(property_name, *fields)
      observation = observe(*fields)
      values = observation.value
      unless observation.state == :present && observation.revision &&
             values && fields.all? { |field| values.key?(field) }
        raise ProjectionUnavailable.new(id, property_name, observation.state)
      end

      [observation.revision, values]
    end

    def link(factory, reference)
      return unless reference

      qualified = reference.start_with?("/") ? reference : "#{path.folder}/#{reference}"
      adaptor.public_send(factory, qualified)
    end
  end

  # Listener and linked objects from one managed read of a virtual server.
  class VirtualReadback
    attr_reader :revision, :destination, :pool, :rules

    def initialize(revision:, destination:, pool:, rules:)
      @revision = revision.freeze
      @destination = destination
      @pool = pool
      @rules = rules.freeze
      freeze
    end
  end

  # A bound virtual server and its outgoing LTM references.
  class ManagedVirtualServer < ManagedObject
    # Read the listener, default pool and ordered iRules with one revision.
    def read_configuration
      revision, fields = observe_fields("configuration", "destination", "pool", "rule_paths")
      VirtualReadback.new(
        revision: revision,
        destination: adaptor.endpoints([fields.fetch("destination")]).first,
        pool: link(:pool, fields.fetch("pool")),
        rules: fields.fetch("rule_paths").map { |rule| link(:rule, rule) }
      )
    end

    def destination
      adaptor.endpoints([property("destination")]).first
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

  # Configured members and monitor policy from one read-only observation.
  class PoolReadback
    attr_reader :revision, :members, :monitor_policy

    def initialize(revision:, members:, monitor_policy:)
      @revision = revision.freeze
      @members = members.freeze
      @monitor_policy = monitor_policy
      freeze
    end
  end

  # A bound LTM pool with named members and native monitor policy.
  class ManagedPool < ManagedObject
    # Endpoint-shaped member names as written in the configuration.
    def configured_endpoints
      adaptor.endpoints(property("members"))
    end

    # Member names and any resolvable endpoints. A REST read raises
    # BindingError if the collection pages cannot be verified.
    def members
      members_from(property("member_endpoints"))
    end

    # Read members and monitor policy together. REST rechecks the pool
    # generation and policy around the paged member read. Raises
    # ProjectionUnavailable if either field cannot be established.
    def read_configuration
      revision, fields = observe_fields("configuration", "member_endpoints", "monitor_policy")
      PoolReadback.new(
        revision: revision, members: members_from(fields.fetch("member_endpoints")),
        monitor_policy: MonitorPolicy.from_projection(fields.fetch("monitor_policy"))
      )
    end

    def monitor_policy
      MonitorPolicy.from_projection(property("monitor_policy"))
    end

    def monitors
      monitor_policy.monitors.map { |monitor| link(:monitor, monitor.to_s) }
    end

    private

    def members_from(rows)
      endpoints = adaptor.endpoints(rows.filter_map { |row| row.fetch("endpoint") }).each
      rows.map do |row|
        endpoint = row.fetch("endpoint") && endpoints.next
        ManagedPoolMember.new(pool: self, name: row.fetch("name"), endpoint: endpoint).freeze
      end
    end
  end

  # A bound iRule and its Tcl source.
  class ManagedRule < ManagedObject
    def source
      property("source")
    end

    # Read event timing and retain the appliance identity and any warning.
    def sample_timing
      adaptor.sample_rule_timing(path)
    end
  end

  # Configured probe interval and failure timeout in seconds.
  class MonitorTiming
    attr_reader :revision, :interval, :timeout

    def initialize(revision:, interval:, timeout:)
      @revision = revision.freeze
      @interval = interval
      @timeout = timeout
      freeze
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

    # Read the interval, timeout and observation revision together.
    def read_timing
      revision, fields = observe_fields("timing", "interval", "timeout")
      MonitorTiming.new(revision: revision, interval: fields.fetch("interval"), timeout: fields.fetch("timeout"))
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
