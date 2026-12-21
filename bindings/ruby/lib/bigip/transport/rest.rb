# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../adaptor/managed"

module BigIP
  # Options for iControl REST through bigip-control-bridge, for Client#adaptor and catalogued REST reads.
  # It holds the password. For Adaptor.open, use RestDriver with a Connection.
  #
  # Supply the resolver to Providers.journal and stage a SecretToken with Transaction#secret.

  # For a store such as Vault, write a class with the method +resolve+. It gets a
  # SecretLookup. It returns the value as a String or a SecretValue, or nil if the store does
  # not have the secret. An exception says that the store cannot answer:
  #
  #   class VaultSecretResolver
  #     def initialize(client)
  #       @client = client # a Vault::Client from the gem vault
  #     end
  #
  #     def resolve(lookup)
  #       path, field = lookup.location.split("#", 2)
  #       mount, path = path.split("/", 2)
  #       @client.kv(mount).read(path, lookup.version)&.data&.fetch(field.to_sym, nil)
  #     end
  #   end
  #
  # A Proc or a Method that gets the lookup is also a resolver. The driver calls the resolver
  # one time for each token in a change. The call can block, so give it a timeout.
  class IControlRest
    include HoldsCredentials

    # The timeout is in seconds.
    def initialize(host:, username:, password:, port: 443, verify_tls: true, timeout: 30, secrets: nil)
      @configuration = {
        kind: "rest", host: host.dup.freeze, username: username.dup.freeze, password: password.dup.freeze,
        port: port, verify_tls: verify_tls, timeout_seconds: timeout
      }.freeze
      @secrets = secrets
    end

    # Returns a driver that reads through tmsh commands on the same HTTPS connection
    # options.
    def tmsh
      TmshRestDriver.new(@configuration)
    end

    # See Client#adaptor.
    def adaptor(client, authority:)
      ReadAdaptor.new(client, @configuration, authority: authority, secrets: @secrets)
    end

    # Binds the parameters of a catalogued REST route in template order.
    # Do not escape them. The driver opens no connection until a read.
    def route(client, template, *parameters)
      RestRoute.new(client, @configuration, template, parameters)
    end

    # Omits the credentials and the resolver.
    def inspect
      "#<#{self.class} host=#{@configuration.fetch(:host).inspect} port=#{@configuration.fetch(:port)}>"
    end
  end

  # Reads managed objects through tmsh commands on HTTPS. IControlRest#tmsh returns it.
  class TmshRestDriver
    include HoldsCredentials

    def initialize(connection)
      @configuration = connection.merge(tmsh: true).freeze
    end

    # See Client#adaptor.
    def adaptor(client, authority:)
      ReadAdaptor.new(client, @configuration, authority: authority)
    end

    # Omits the credentials.
    def inspect
      "#<#{self.class} host=#{@configuration.fetch(:host).inspect} port=#{@configuration.fetch(:port)}>"
    end
  end
end
