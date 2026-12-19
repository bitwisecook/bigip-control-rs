# SPDX-License-Identifier: MIT

module BigIP
  # The driver cannot establish the value of a property.
  class ProjectionUnavailable < KeyError
    attr_reader :object, :property, :state

    def initialize(object, property, state)
      @object = object
      @property = property
      @state = state
      super("#{object.name}.#{property}: #{state}")
    end
  end

  # Gives handles for the objects of one device or archive. Each property access is a
  # new read.
  class ReadAdaptor
    include HoldsCredentials

    attr_reader :authority

    def initialize(client, configuration, authority:, secrets: nil)
      @client = client
      @configuration = configuration
      @authority = authority.dup.freeze
      @secrets = secrets
    end

    # Returns a handle for a virtual server. The call reads nothing.
    def virtual_server(path)
      ManagedVirtualServer.new(self, path, "ltm/virtual")
    end

    # Returns a handle for an LTM pool.
    def pool(path)
      ManagedPool.new(self, path, "ltm/pool")
    end

    # Returns a handle for an iRule.
    def rule(path)
      ManagedRule.new(self, path, "ltm/rule")
    end

    # Returns a handle for an LTM monitor.
    def monitor(path)
      ManagedMonitor.new(self, path, "ltm/monitor/tcp")
    end

    # Returns a handle for a BIG-IP DNS pool.
    def dns_pool(path)
      ManagedDnsPool.new(self, path, "gtm/pool/*")
    end

    # Returns a handle for a wide IP.
    def wide_ip(path)
      ManagedWideIp.new(self, path, "gtm/wideip/*")
    end

    # Reads some fields of an object into an EstateObservation. If the driver does not
    # support the projection, the state is :unknown.
    def observe(object, *fields)
      data = @client.invoke("managed_observe", driver: @configuration, id: object.to_h,
                            fields: fields.map(&:to_s)).fetch("observation")
      EstateObservation.new(
        object: object, state: data.fetch("state").to_sym, revision: data["revision"],
        owner: data["owner"], value: data["value"], restorable: data["restorable"]
      )
    end

    # Writes a secret to one field of an object that exists.
    #
    # The component is for example "ltm monitor http". Only the driver gets the value of the
    # SecretToken, from its +secrets+. This then reads the field again, and makes sure that
    # the device encrypted the value. It does not save the configuration.
    #
    # Returns how the device shows the field after the write:
    #
    # [:encrypted] As text that it encrypted with its master key.
    # [:not_shown] It accepted the change, but it does not show the field. REST also ignores
    #              a field that the object does not have, so examine the name of the field.
    #
    # Raises SecretError if the value is not available or is not on the device. Raises
    # ArgumentError if the driver cannot write a secret, and BindingError if the connection
    # fails.
    def write_secret(component, path, field, token)
      raise TypeError, "expected a SecretToken, not #{token.class}" unless token.is_a?(SecretToken)
      if @configuration.fetch(:kind) == "archive" || @configuration[:tmsh]
        raise ArgumentError, "an archive and tmsh over REST cannot write a secret"
      end

      value = SecretRequest.resolve(@secrets, token)
      begin
        @client.invoke(
          "secret_write", driver: @configuration, token: token, value: value.reveal,
                          target: { component: component, object: path.to_s, field: field.to_s }
        ).fetch("state").to_sym
      ensure
        value.clear
      end
    end

    # Reads the connections to a listener port through iControl REST. Raises
    # BindingError if the device rejects the read or if the device changes during it.
    def sample_connections(listener_port)
      unless listener_port.is_a?(Integer) && (0..65_535).cover?(listener_port)
        raise ArgumentError, "listener_port must be an integer from 0 to 65535"
      end

      ConnectionSample.new(@client.invoke("connection_sample", driver: @configuration, listener_port: listener_port))
    end

    # Reads the path of each application of the Declarative API into DeclaredApplications.
    # The driver must be an IControlRest. This method and the other declared methods raise
    # BindingError if a request fails or the device changes during it.
    def declared_applications
      DeclaredApplications.new(@client.invoke("declared_applications", driver: @configuration))
    end

    # Reads an application, for example "/Common/shop", as it is now. Returns a
    # DeclaredApplicationRead.
    def declared_application(application)
      DeclaredApplicationRead.new(
        @client.invoke("declared_application", driver: @configuration, application: application.to_s)
      )
    end

    # Finds what prevents a DeclaredPlan on this device. Changes nothing. Returns a
    # DeclaredCheck.
    def check_declared(plan)
      DeclaredCheck.new(@client.invoke("declared_check", declared_change(plan)))
    end

    # Checks a DeclaredPlan, sends its request, and compares the result with the
    # declaration. Returns an AppliedDeclaration.
    #
    # Set only_writer to true only if nothing else changes the application or its objects
    # until this method returns. No device is qualified for a write yet.
    # Thus a plan that needs a request always raises BindingError with the code
    # "deployment_blocked", and sends nothing.
    def apply_declared(plan, only_writer: false)
      AppliedDeclaration.new(
        @client.invoke("declared_apply", declared_change(plan).merge(only_writer: only_writer))
      )
    end

    # Reads the timing counters of an iRule. Raises ArgumentError if the driver is not a
    # IControlRest, and BindingError if the device changes during the read.
    def sample_rule_timing(path)
      unless @configuration.fetch(:kind) == "rest" && !@configuration[:tmsh]
        raise ArgumentError, "rule timing requires direct REST"
      end

      TimingSample.new(@client.invoke("profile_timing_sample", driver: @configuration, rule: path.to_s))
    end

    # Parses endpoints. The order does not change.
    def endpoints(sources)
      return [] if sources.empty?

      @client.endpoints(sources)
    end

    # Omits the credentials.
    def inspect
      "#<#{self.class} authority=#{authority.inspect}>"
    end

    private

    def declared_change(plan)
      { driver: @configuration, previous: plan.previous&.to_h, desired: plan.desired&.to_h }
    end
  end

  # A handle: an object identity on an adaptor. If the driver cannot establish the
  # value of a property, its method raises ProjectionUnavailable.
  #
  # Deprecated: each property reads the device for each access. Use Device#load, and read the
  # fields of the loaded View. The properties go away in the next minor version.
  class ManagedObject
    attr_reader :id, :path, :adaptor
    alias archive adaptor

    def initialize(adaptor, path, kind)
      @adaptor = adaptor
      @path = path.is_a?(ObjectPath) ? path : ObjectPath.new(path)
      @id = ObjectIdentity.new(authority: adaptor.authority, kind: kind, name: @path.to_s.freeze).freeze
    end

    # Reads some fields in one observation. See ReadAdaptor#observe.
    def observe(*fields)
      adaptor.observe(id, *fields)
    end

    private

    def property(field)
      name = "#{self.class}##{caller_locations(1, 1).first.label}"
      Deprecation.warn(name, "BigIP::Device#load and the fields of the loaded BigIP::View", depth: 1)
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

  # The listener and the linked objects from one read of a virtual server.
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

  # A handle for a virtual server.
  class ManagedVirtualServer < ManagedObject
    # Reads the destination, the default pool and the iRules with one revision. Raises
    # ProjectionUnavailable if the driver cannot establish all the fields.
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

  # A pool member. The endpoint is nil if the address is unresolved.
  ManagedPoolMember = Struct.new(:pool, :name, :endpoint, keyword_init: true)

  # The members and the monitor policy from one read of a pool.
  class PoolReadback
    attr_reader :revision, :members, :monitor_policy

    def initialize(revision:, members:, monitor_policy:)
      @revision = revision.freeze
      @members = members.freeze
      @monitor_policy = monitor_policy
      freeze
    end
  end

  # A handle for an LTM pool.
  class ManagedPool < ManagedObject
    # The member names, as endpoints.
    def configured_endpoints
      adaptor.endpoints(property("members"))
    end

    # The members as ManagedPoolMember values. With a REST driver, raises BindingError
    # if the page data does not prove that the collection is complete.
    def members
      members_from(property("member_endpoints"))
    end

    # Reads the members and the monitor policy with one revision. The REST driver reads
    # members in pages. Thus it reads the policy and the pool generation before and after
    # the pages, and rejects a change. Raises ProjectionUnavailable if the driver cannot
    # establish a field.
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
      endpoints = adaptor.endpoints(rows.map { |row| row.fetch("endpoint") }.compact).each
      rows.map do |row|
        endpoint = row.fetch("endpoint") && endpoints.next
        ManagedPoolMember.new(pool: self, name: row.fetch("name"), endpoint: endpoint).freeze
      end
    end
  end

  # A handle for an iRule.
  class ManagedRule < ManagedObject
    def source
      property("source")
    end

    # Reads the timing counters into a TimingSample. See ReadAdaptor#sample_rule_timing.
    def sample_timing
      adaptor.sample_rule_timing(path)
    end
  end

  # The interval and the timeout of a monitor in seconds, from one read.
  class MonitorTiming
    attr_reader :revision, :interval, :timeout

    def initialize(revision:, interval:, timeout:)
      @revision = revision.freeze
      @interval = interval
      @timeout = timeout
      freeze
    end
  end

  # A handle for an LTM monitor. The interval and the timeout are in seconds.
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

    # Reads the interval and the timeout with one revision.
    def read_timing
      revision, fields = observe_fields("timing", "interval", "timeout")
      MonitorTiming.new(revision: revision, interval: fields.fetch("interval"), timeout: fields.fetch("timeout"))
    end
  end

  # A handle for a BIG-IP DNS pool. Each member name includes its server.
  class ManagedDnsPool < ManagedObject
    def record_type
      property("record_type")
    end

    def member_names
      property("members")
    end
  end

  # A handle for a wide IP.
  class ManagedWideIp < ManagedObject
    def record_type
      property("record_type")
    end

    def pools
      property("pools").map { |pool| link(:dns_pool, pool) }
    end
  end
end
