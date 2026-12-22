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
  class RestDriver
    attr_reader :connection, :tmui

    def initialize(connection, tmui: nil)
      @connection = DriverSpec.connection(connection)
      @tmui = tmui
      @spec = DriverSpec.make(:rest, connection, tmui: DriverSpec.tmui(tmui))
      freeze
    end

    def to_native # :nodoc:
      @spec
    end

    def inspect
      "#<#{self.class} #{connection.inspect}>"
    end
  end

  # The tmsh driver over a connection, for reads and writes. +asm:+ carries the /mgmt/tm/asm
  # routes, such as Connection.asm_shell(shell). +shell:+ is a shell of the same device, for
  # ZoneRunner. +tmui:+ is as for RestDriver.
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
  # value for each read that needs it.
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
