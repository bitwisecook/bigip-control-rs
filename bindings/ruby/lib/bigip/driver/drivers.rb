# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../transport/connection"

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

    def self.make(kind, connection, tmui: nil, asm: nil, shell: nil, archive: nil)
      spec = [kind, connection.to_native, tmui, asm, shell, archive].freeze
      AdaptorNative.native_check(:driver, spec)
      spec
    end
  end
  private_constant :DriverSpec

  # The iControl REST driver over a connection, for reads and writes. +tmui:+ is the TmuiDriver of
  # the same device, for the items that only the Configuration utility writes.
  #
  # A program can also use the driver alone, without an Adaptor:
  #
  #   driver = BigIP::RestDriver.new(BigIP::Connection.https("bigip.example:443", "admin"))
  #   providers = BigIP::Providers.in_memory(credentials: ->(_authority, _account) { ENV.fetch("BIGIP_PASSWORD") })
  #   response = driver.route("/mgmt/tm/sys/version", providers: providers).get
  #
  # Each such method takes the Providers whose credentials function gives the password of the
  # account, and +timeout:+, the limit of the wait in seconds. It raises BindingError if a request
  # fails or the device changes during the read. After the limit it raises WaitTimeoutError.
  class RestDriver
    attr_reader :connection, :tmui

    def initialize(connection, tmui: nil)
      @connection = DriverSpec.connection(connection)
      @tmui = tmui
      @spec = DriverSpec.make(:rest, connection, tmui: DriverSpec.tmui(tmui))
      freeze
    end

    # Returns the RestRoute of a catalogued route. The parameters are in the order of the template.
    # Do not escape them. The route sends nothing until a read.
    def route(template, *parameters, providers: nil, timeout: nil)
      RestRoute.new(self, template, parameters, providers, timeout)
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
  # ZoneRunner. +tmui:+ is as for RestDriver.
  #
  # A program can also use the driver alone, over a Connection.ssh or a Connection.shell_over_rest:
  # #read reads any component, and #writer changes the device. The Providers are as for RestDriver.
  class TmshDriver
    attr_reader :connection, :tmui, :asm, :shell

    def initialize(connection, tmui: nil, asm: nil, shell: nil)
      @connection = DriverSpec.connection(connection)
      @tmui = tmui
      @asm = asm
      @shell = shell
      @spec = DriverSpec.make(:tmsh, connection, tmui: DriverSpec.tmui(tmui),
                                                 asm: DriverSpec.optional(asm, "asm"),
                                                 shell: DriverSpec.optional(shell, "shell"))
      freeze
    end

    # Reads a TmshQuery into a TmshOutput. Raises BindingError if the query is not valid or tmsh
    # refuses it. +timeout:+ is the limit of the wait in seconds.
    def read(query, providers: nil, timeout: nil)
      raise TypeError, "expected a TmshQuery, not #{query.class}" unless query.is_a?(TmshQuery)

      TmshOutput.new(Protocol.invoke("tmsh_read", { query: query.to_h }, driver: self, providers: providers,
                                                                         timeout: timeout))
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
  end

  # The tmctl statistics driver over a shell connection. Use with a REST or tmsh configuration driver.
  class TmctlDriver
    attr_reader :connection

    def initialize(connection)
      @connection = DriverSpec.connection(connection)
      @spec = DriverSpec.make(:tmctl, connection)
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
  # value when the first read opens the file.
  class ArchiveDriver
    attr_reader :connection, :format, :passphrase

    def initialize(connection, format: nil, passphrase: nil)
      unless passphrase.nil? || passphrase.is_a?(SecretToken)
        raise TypeError, "the passphrase is a BigIP::SecretToken, not #{passphrase.class}"
      end

      @connection = DriverSpec.connection(connection)
      @format = format
      @passphrase = passphrase
      token = passphrase && [passphrase.secret, passphrase.source, passphrase.version].freeze
      @spec = DriverSpec.make(:archive, connection, archive: [format, token].freeze)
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
