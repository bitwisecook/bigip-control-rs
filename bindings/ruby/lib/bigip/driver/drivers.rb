# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../transport/connection"
require_relative "tcp"
require_relative "tls_listener"

module BigIP
  # The drivers over a Connection, for Adaptor.open. Each driver is frozen, and raises InvalidError
  # or UnsupportedError when it cannot use its connection.
  module DriverSpec # :nodoc:
    def self.connection(value, what = "the connection")
      raise TypeError, "#{what} is a BigIP::Connection, not #{value.class}" unless value.is_a?(Connection)

      value
    end

    def self.optional(value, what)
      value.nil? ? nil : connection(value, what).to_native
    end

    def self.tmui(value)
      return nil if value.nil?
      raise TypeError, "tmui is a BigIP::TmuiDriver, not #{value.class}" unless value.is_a?(TmuiDriver)

      value.to_native
    end

    def self.adaptor(driver)
      case driver
      when RestDriver, TmshDriver, TmctlDriver, ArchiveDriver, ListDriver, CachedDriver then driver.to_native
      when TmuiDriver
        raise TypeError, "a TmuiDriver goes to the tmui: option of RestDriver or TmshDriver"
      else
        raise TypeError, "expected a configuration, statistics, archive or composed driver, not #{driver.class}"
      end
    end

    def self.name(value)
      value.nil? ? nil : value.to_s.dup.freeze
    end

    def self.entries(drivers)
      seen = {}
      drivers.map do |authority, driver|
        name = authority.to_s
        if seen[name]
          raise ErrorRecord.build({ "class" => "invalid", "code" => "bigip.adaptor.duplicate",
                                    "message" => "#{name} has drivers twice" }, nil)
        end

        seen[name] = true
        [name, yield(driver, name)]
      end
    end

    def self.estate_reader(driver)
      case driver
      when RestDriver
        raise ArgumentError, "an estate preview takes a primary REST driver without TMUI" if driver.tmui
      when TmshDriver
        if driver.tmui || driver.asm || driver.shell
          raise ArgumentError, "an estate preview takes a primary tmsh driver without extra routes"
        end
      when ArchiveDriver
        # The archive reader preserves the selected format and passphrase token.
      else
        raise TypeError, "expected one REST, tmsh or archive driver for an estate authority"
      end
      driver.to_native
    end

    def self.make(kind, connection, tmui: nil, asm: nil, shell: nil, archive: nil, name: nil)
      spec = [kind, connection.to_native, tmui, asm, shell, archive, name].freeze
      AdaptorNative.native_check(:driver, spec)
      spec
    end
  end
  private_constant :DriverSpec

  # Composes drivers of one authority in the supplied order. Use +rule: :ordered+.
  # A primary read tries the next driver after a failure that proves the request
  # did not send. A later driver can supply fields missing from the first answer.
  # The adaptor first checks whether one route can carry the full change.
  # If it proposes ordered groups, review Preview#groups before calling
  # Transaction#accept_ordered. A list retains its children. Register the list
  # with Adaptor.open or wrap it with CachedDriver.
  #
  #   driver = BigIP::ListDriver.new([rest, tmsh], rule: :ordered)
  #   adaptor = BigIP::Adaptor.open({ "east" => driver })
  #
  # {rdoc-image:../../docs/design/diagrams/driver-composition.svg:One authority has a driver tree and optional cache}[link:../docs/design/api/adaptor.html#driver-composition-diagram]
  #
  # {Driver routing contract}[link:../docs/design/layers.html#connections-and-drivers] ·
  # {Compose drivers on a fixture}[link:../bindings/ruby/docs/adaptor.html#compose-drivers-and-choose-read-freshness]
  class ListDriver
    attr_reader :children, :rule

    def initialize(children, rule:)
      raise TypeError, "children must be an Array" unless children.is_a?(Array)
      raise ArgumentError, "a driver list needs one or more children" if children.empty?
      raise ArgumentError, "the driver list rule is :ordered" unless rule == :ordered

      @children = children.dup.freeze
      @rule = rule
      @spec = [:list, rule, @children.map { |child| DriverSpec.adaptor(child) }.freeze].freeze
      freeze
    end

    def to_native # :nodoc:
      @spec
    end
  end

  # Keeps configuration observations for a query that can use older evidence.
  # Wrap a driver or a list. Device#load_kept applies the shorter of the
  # cache age limit and the per-read limit. Device#load, qualification and
  # checked recovery use fresh evidence.
  #
  #   driver = BigIP::CachedDriver.new(rest, max_age: 60)
  #   device = BigIP::Adaptor.open({ "east" => driver }).device("east")
  #   view = device.load_kept("ltm/pool", max_age: 10)
  #
  # {Runnable cache example}[link:../bindings/ruby/docs/adaptor.html#compose-drivers-and-choose-read-freshness]
  class CachedDriver
    attr_reader :driver, :max_age, :max_bytes

    # +max_age:+ is in seconds. +max_bytes:+ limits approximate memory use.
    def initialize(driver, max_age:, max_bytes: 64 * 1024 * 1024)
      child = DriverSpec.adaptor(driver)
      milliseconds = AdaptorNative.cache_age_ms(max_age)
      unless max_bytes.is_a?(Integer) && (0..AdaptorNative::MAXIMUM_CACHE_VALUE).cover?(max_bytes)
        raise ArgumentError, "max_bytes must be a non-negative integer that fits in 64 bits"
      end

      @driver = driver
      @max_age = max_age
      @max_bytes = max_bytes
      @spec = [:cached, child, milliseconds, max_bytes].freeze
      freeze
    end

    def to_native # :nodoc:
      @spec
    end
  end

  # The iControl REST driver over a connection, for reads and writes. +tmui:+ is the TmuiDriver of
  # the same device, for the items that only the Configuration utility writes. +name:+ replaces the
  # name "rest". An authority cannot have two drivers with one name. The name is the source of each
  # fact, and the journal keeps it for a recovery.
  #
  # A program can also use the driver alone, without an Adaptor:
  #
  #   driver = BigIP::RestDriver.new(BigIP::Connection.https("bigip.example:443", "admin"))
  #   providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
  #   response = driver.route("/mgmt/tm/sys/version", providers: providers).get
  #
  # A route read returns the HTTP status, headers and body in RestResponse.
  # This is evidence for one invocation. A checked change and its run use Adaptor and Transaction.
  #
  # Use +providers:+ for a credential callback and +timeout:+ for the wait in
  # seconds. Protocol failures can raise BindingError. A wait limit can raise WaitTimeoutError.
  #
  # {Read a canned REST reply}[link:../bindings/ruby/docs/drivers.html#read-a-canned-rest-reply] ·
  # {Check and recover a change}[link:../bindings/ruby/docs/checked-execution.html#read-the-preview-before-admission]
  class RestDriver
    attr_reader :connection, :tmui, :name

    def initialize(connection, tmui: nil, name: nil)
      @connection = DriverSpec.connection(connection)
      @tmui = tmui
      @name = DriverSpec.name(name)
      @spec = DriverSpec.make(:rest, connection, tmui: DriverSpec.tmui(tmui), name: @name)
      freeze
    end

    # Returns the RestRoute of a catalogued route. The parameters are in the order of the template.
    # Do not escape them. The route sends nothing until a read.
    def route(template, *parameters, providers: nil, timeout: nil)
      RestRoute.new(self, template, parameters, providers, timeout)
    end

    # Reads selected fields and object generations from one running partition.
    # An empty field selection reads identity and generation. An over-budget collection raises BindingError.
    def inventory(authority:, kind:, partition:, fields: [], page_size: 100, max_rows: 1000,
                  providers: nil, timeout: nil)
      unless page_size.is_a?(Integer) && (1..500).cover?(page_size)
        raise ArgumentError, "page_size must be an integer from 1 through 500"
      end
      unless max_rows.is_a?(Integer) && max_rows.positive?
        raise ArgumentError, "max_rows must be a positive integer"
      end
      unless fields.is_a?(Array) && fields.all? { |field| field.is_a?(String) }
        raise TypeError, "fields must be an array of catalogue field names"
      end

      RestInventory.new(raw("rest_inventory", {
        authority: authority, kind: kind, partition: partition,
        fields: fields, page_size: page_size, max_rows: max_rows
      }, providers, timeout))
    end

    # Reads the timing counters of an iRule into a TimingSample.
    def sample_rule_timing(path, providers: nil, timeout: nil)
      TimingSample.new(raw("profile_timing_sample", { rule: path.to_s }, providers, timeout))
    end

    # Reads the connections to a listener port into a ConnectionSample.
    def sample_connections(listener_port, providers: nil, timeout: nil)
      unless listener_port.is_a?(Integer) && (0..65_535).cover?(listener_port)
        raise ArgumentError, "listener_port must be an integer from 0 to 65535"
      end

      ConnectionSample.new(raw("connection_sample", { listener_port: listener_port }, providers, timeout))
    end

    # Finds live connections that match every endpoint selector within a row budget.
    # An out-of-scope reply raises IntegrityError. A limit on the wait is in seconds.
    def lookup_connections(endpoints, max_rows:, providers: nil, timeout: nil)
      raise ArgumentError, "max_rows must be a positive integer" unless max_rows.is_a?(Integer) && max_rows.positive?
      unless endpoints.is_a?(Hash) && !endpoints.empty?
        raise ArgumentError, "endpoints must map at least one role to an EndpointMatch"
      end

      selectors = endpoints.to_h do |role, match|
        unless %i[client listener translated_source origin].include?(role) && match.is_a?(EndpointMatch)
          raise ArgumentError, "each connection role must map to an EndpointMatch"
        end
        [role, match.to_wire]
      end
      sample = raw("connection_lookup", { endpoints: selectors, max_rows: max_rows }, providers, timeout)
      ConnectionLookupSample.new(sample)
    rescue BindingError => error
      failure = ErrorRecord.value(error.record, nil)
      raise failure, cause: error.cause || failure.cause
    end

    # Reads one bounded RrdQuery and returns a RrdSample. The device account needs
    # access to the REST shell utility. A member or build change invalidates the sample.
    def rrd_history(query, providers: nil, timeout: nil)
      raise TypeError, "query must be a BigIP::RrdQuery" unless query.is_a?(RrdQuery)

      RrdSample.new(raw("rrd_history", query.to_h, providers, timeout), query)
    end

    # Reads the path of each application of the Declarative API into DeclaredApplications.
    def declared_applications(providers: nil, timeout: nil)
      DeclaredApplications.new(raw("declared_applications", {}, providers, timeout))
    end

    # Reads an application, for example "/Common/shop", as it is now. Returns a
    # DeclaredApplicationRead.
    def declared_application(application, providers: nil, timeout: nil)
      DeclaredApplicationRead.new(raw("declared_application", { application: application.to_s }, providers, timeout))
    end

    # Finds what prevents a DeclaredPlan on this device. Changes nothing. Returns a DeclaredCheck.
    def check_declared(plan, providers: nil, timeout: nil)
      input = { previous: plan.previous&.to_h, desired: plan.desired&.to_h }
      DeclaredCheck.new(raw("declared_check", input, providers, timeout))
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{connection.inspect}>"
    end

    private

    def raw(operation, input, providers, timeout)
      Protocol.invoke(operation, input, driver: self, providers: providers, timeout: timeout)
    end
  end

  # The tmsh driver over a connection, for reads and writes. +asm:+ carries the /mgmt/tm/asm
  # routes, such as Connection.asm_shell(shell). +shell:+ is a shell of the same device, for
  # ZoneRunner. +tmui:+ and +name:+ are as for RestDriver.
  #
  # A program can also use the driver alone, over a Connection.ssh or a Connection.shell_over_rest:
  # #read reads any component, and #writer changes the device. The Providers are as for RestDriver.
  class TmshDriver
    attr_reader :connection, :tmui, :asm, :shell, :name

    def initialize(connection, tmui: nil, asm: nil, shell: nil, name: nil)
      @connection = DriverSpec.connection(connection)
      @tmui = tmui
      @asm = asm
      @shell = shell
      @name = DriverSpec.name(name)
      @spec = DriverSpec.make(:tmsh, connection, tmui: DriverSpec.tmui(tmui),
                                                 asm: DriverSpec.optional(asm, "asm"),
                                                 shell: DriverSpec.optional(shell, "shell"), name: @name)
      freeze
    end

    # Reads a TmshQuery into a TmshOutput. Raises BindingError if the query is not valid or tmsh
    # refuses it. +timeout:+ is the limit of the wait in seconds.
    def read(query, providers: nil, timeout: nil)
      raise TypeError, "expected a TmshQuery, not #{query.class}" unless query.is_a?(TmshQuery)

      TmshOutput.new(Protocol.invoke("tmsh_read", { query: query.to_h }, driver: self, providers: providers,
                                                                         timeout: timeout))
    end

    # Reads a complete exact TCP tuple bracketed with the reviewed physical member and build.
    def exact_tcp_connection(expected, query, providers: nil, timeout: nil)
      read_tcp(expected, query, { kind: "exact" }, providers, timeout)
    end

    # Also verifies that the local appliance owns the reviewed floating traffic group.
    def owned_tcp_connection(expected, query, owner, providers: nil, timeout: nil)
      raise TypeError, "expected a BigIP::TcpOwnerScope" unless owner.is_a?(TcpOwnerScope)

      read_tcp(expected, query, { kind: "owner", owner: owner.to_wire }, providers, timeout)
    end

    # Also verifies the named virtual and virtual address before and after the read.
    def listener_tcp_connection(expected, query, listener, providers: nil, timeout: nil)
      raise TypeError, "expected a BigIP::TcpListenerScope" unless listener.is_a?(TcpListenerScope)

      read_tcp(expected, query, listener.to_wire, providers, timeout)
    end

    # Verify the reviewed handshake and bracket the exact TCP row with native listener and
    # identity checks while the same socket stays open. Use a protected carrier.
    def observe_tls_listener(expected, listener, review:, ca_pem:, route_domain:, providers: nil)
      raise TypeError, "expected a BigIP::DeviceIdentity" unless expected.is_a?(DeviceIdentity)
      raise TypeError, "expected a BigIP::TcpListenerScope" unless listener.is_a?(TcpListenerScope)
      raise TypeError, "expected a BigIP::TLS::ListenerReview" unless review.is_a?(TLS::ListenerReview)

      identity = { member: expected.member, version: expected.version, build: expected.build }
      binding = { virtualServer: listener.virtual_server, virtualAddress: listener.virtual_address,
                  owner: listener.owner&.to_wire }
      input = { review: { handshake: review.to_wire, expected: identity, listener: binding, routeDomain: route_domain },
                caPem: ca_pem }
      TLS::ListenerObservation.new(Protocol.invoke("tmsh_tls_listener_receipt", input,
                                                    driver: self, providers: providers), listener)
    rescue BindingError => error
      raise ErrorRecord.build(error.record, nil), cause: error.cause
    end

    # Returns a TmshWriter for this device. The limit is the longest time for one change, in
    # seconds. The resolver of the providers gives the value of each SecretToken. Opens no
    # connection.
    def writer(limit: 30, providers: nil)
      TmshWriter.new(self, providers, limit)
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{connection.inspect}>"
    end

    private

    def read_tcp(expected, query, scope, providers, timeout)
      raise TypeError, "expected a BigIP::DeviceIdentity" unless expected.is_a?(DeviceIdentity)
      raise TypeError, "expected a BigIP::TcpTuple" unless query.is_a?(TcpTuple)

      identity = { member: expected.member, version: expected.version, build: expected.build }
      input = query.to_wire.merge(expected: identity, scope: scope)
      TcpSample.new(Protocol.invoke("tmsh_tcp_connection", input, driver: self, providers: providers, timeout: timeout))
    rescue BindingError => error
      raise ErrorRecord.build(error.record, nil), cause: error.cause
    end
  end

  # The tmctl statistics driver over a shell connection. Use with a REST or tmsh configuration driver.
  # +name:+ is as for RestDriver.
  class TmctlDriver
    attr_reader :connection, :name

    def initialize(connection, name: nil)
      @connection = DriverSpec.connection(connection)
      @name = DriverSpec.name(name)
      @spec = DriverSpec.make(:tmctl, connection, name: @name)
      freeze
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{connection.inspect}>"
    end
  end

  # The archive driver over a connection, such as Connection.file(path): UCS, SCF or QKView. It is
  # read-only. +format:+ is :scf, :ucs or :qkview, and without one the driver infers the format.
  # +passphrase:+ is the SecretToken of an encrypted UCS. The resolver of the Providers gives its
  # value when the first read opens the file. +name:+ is as for RestDriver.
  class ArchiveDriver
    attr_reader :connection, :format, :passphrase, :name

    def initialize(connection, format: nil, passphrase: nil, name: nil)
      unless passphrase.nil? || passphrase.is_a?(SecretToken)
        raise TypeError, "the passphrase is a BigIP::SecretToken, not #{passphrase.class}"
      end

      @connection = DriverSpec.connection(connection)
      @format = format
      @passphrase = passphrase
      @name = DriverSpec.name(name)
      token = passphrase && [passphrase.secret, passphrase.source, passphrase.version].freeze
      @spec = DriverSpec.make(:archive, connection, archive: [format, token].freeze, name: @name)
      freeze
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{connection.inspect}>"
    end
  end

  # The tmui driver over an HTTPS connection. It logs in to the Configuration utility with the
  # account of the connection. Give it to the +tmui:+ option of RestDriver or TmshDriver.
  class TmuiDriver
    attr_reader :connection

    def initialize(connection)
      @connection = DriverSpec.connection(connection)
      @spec = DriverSpec.make(:tmui, connection)
      freeze
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{connection.inspect}>"
    end
  end
end
