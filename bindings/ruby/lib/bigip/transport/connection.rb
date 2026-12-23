# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "exchange"
require_relative "../adaptor/native"
require_relative "../adaptor/fixture"

module BigIP
  # The transport to one authority. Give it to a driver, such as RestDriver.new(connection):
  #
  #   https = BigIP::Connection.https("bigip.example:443", "admin")
  #   providers = BigIP::Providers.in_memory(credentials: ->(authority, account) { vault.password(account) })
  #   adaptor = BigIP::Adaptor.open({ "east-a" => BigIP::RestDriver.new(https) }, providers: providers)
  #
  # A connection holds no password: at each login it asks the credentials function of the
  # Providers. A connection is frozen. It needs the native module of the gem: without it, each
  # constructor raises LoadError. A constructor raises InvalidError for an authority or an account
  # that is not correct.
  class Connection
    # :https, :ssh, :shell_over_rest, :asm_shell, :file, :bytes, :fixture or :exchange.
    attr_reader :kind

    # The authority, or nil for a file, bytes, the fixture device or an exchange.
    attr_reader :authority

    # The account, or nil if the connection has none.
    attr_reader :account

    # HTTPS to a management authority, such as "bigip.example:443", for one account. The
    # certificate of the device must come from a public certificate authority.
    #
    # +ca_file:+ or +ca_pem:+ gives your own authorities, such as that of your company, as the path
    # of a PEM file or as PEM text. Then only those are trusted. It raises InvalidError with the code
    # "bigip.connection.ca" if you give both, or one of them with <tt>verify_tls: false</tt>, or if
    # there is no certificate.
    #
    # The first call raises IntegrityError with the code "bigip.transport.certificate" if the
    # certificate is not trusted, or does not have the name or the address that you connect to in its
    # subject alternative name. The certificate that a new BIG-IP makes for itself normally does not
    # have it, so it fails also as its own authority.
    #
    # Turn +verify_tls:+ off only for a lab. The connection then carries no secret.
    def self.https(authority, account, verify_tls: true, ca_file: nil, ca_pem: nil)
      tls = [verify_tls ? true : false, ca_file && text(ca_file.to_s, "the certificate authority file"),
             ca_pem && text(ca_pem, "the PEM text")].freeze
      make(:https, text(authority, "the authority"), text(account, "the account"), tls,
           authority: authority, account: account)
    end

    # SSH to an authority, such as "bigip.example" or "bigip.example:2222", for one account, with
    # an OpenSSH known-hosts file. The first connection to a new host records its key. A changed
    # key fails.
    def self.ssh(authority, account, known_hosts)
      make(:ssh, text(authority, "the authority"), text(account, "the account"),
           text(known_hosts.to_s, "the known-hosts file"), authority: authority, account: account)
    end

    # The device shell and tmsh through the iControl REST driver of an HTTPS connection.
    def self.shell_over_rest(https)
      of(:shell_over_rest, https)
    end

    # The /mgmt/tm/asm routes through the device shell of a connection, for the +asm:+ option of
    # TmshDriver.
    def self.asm_shell(shell)
      of(:asm_shell, shell)
    end

    # A local file, such as a UCS or an SCF. It is read when a driver asks.
    def self.file(path)
      make(:file, text(path.to_s, "the path"))
    end

    # Bytes in memory, such as an archive, with a name for provenance.
    def self.bytes(name, content)
      raise TypeError, "the content is a String of bytes" unless content.is_a?(String)

      make(:bytes, text(name, "the name"), content.b.freeze)
    end

    # The fixture device in memory, for tests: iControl REST and tmsh.
    def self.fixture(device)
      raise TypeError, "expected a BigIP::FixtureDevice, not #{device.class}" unless device.is_a?(FixtureDevice)

      make(:fixture, device)
    end

    # iControl REST through an exchange of the program: an Exchange, an object with the method
    # +call+, or the block. It gets a RestRequest, adds the credentials itself, and returns
    # [status, headers, body]. Give +verifies_tls: true+ only if it verifies the certificate of
    # the device: only such an exchange gets a secret. An Exchange gives its own unless you give
    # one here.
    def self.exchange(mine = nil, verifies_tls: nil, &block)
      if mine.is_a?(Exchange)
        raise ArgumentError, "give an Exchange or a block, not both" if block

        return make(:exchange, mine, verifies_tls.nil? ? mine.verifies_tls? : (verifies_tls ? true : false))
      end
      target = AdaptorNative.callable(mine, block, "an exchange")
      unless target.respond_to?(:call)
        raise TypeError, "an exchange has the method call. Give a BigIP::FixtureDevice to Connection.fixture"
      end

      make(:exchange, target, verifies_tls ? true : false)
    end

    def self.text(value, what)
      raise TypeError, "#{what} is a String, not #{value.class}" unless value.is_a?(String)

      value.dup.freeze
    end
    private_class_method :text

    def self.of(kind, inner)
      raise TypeError, "expected a BigIP::Connection, not #{inner.class}" unless inner.is_a?(Connection)

      make(kind, inner.to_native, authority: inner.authority, account: inner.account)
    end
    private_class_method :of

    def self.make(kind, first, second = nil, third = nil, authority: nil, account: nil, renamed: nil)
      AdaptorNative.load_native
      # Each text is frozen already. The exchange of the program stays as it is.
      spec = [kind, first, second, third, renamed].freeze
      AdaptorNative.native_check(:connection, spec)
      new(kind, spec, authority&.dup&.freeze, account&.dup&.freeze)
    end
    private_class_method :make

    def initialize(kind, spec, authority, account)
      @kind = kind
      @spec = spec
      @authority = authority
      @account = account
      freeze
    end
    private_class_method :new

    # A copy for another account. A driver reads the roles of the account at the first qualify,
    # and refuses what they do not permit. HTTPS and SSH log in as it.
    def with_account(account)
      kind, first, second, third, = @spec
      renamed = self.class.__send__(:text, account, "the account")
      self.class.__send__(:make, kind, first, second, third, authority: authority, account: renamed, renamed: renamed)
    end

    def to_native # :nodoc:
      @spec
    end

    # Omits the exchange and the content.
    def inspect
      "#<#{self.class} #{kind} authority=#{authority.inspect} account=#{account.inspect}>"
    end
  end
end
