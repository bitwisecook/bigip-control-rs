# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../adaptor/managed"

module BigIP
  # Options for iControl REST through bigip-control-bridge, for Client#adaptor and Client#rest.
  # It holds the password. For Adaptor.open, use RestDriver with a Connection.
  #
  # A driver that can write a secret has a resolver, which gets the value of a SecretToken
  # immediately before the driver sends it:
  #
  #   driver = BigIP::IControlRest.new(host: host, username: user, password: password,
  #                                    secrets: BigIP::EnvSecretResolver.new)
  #   adaptor = BigIP::Client.new.adaptor(driver: driver, authority: "east")
  #   # The value is in the environment variable CHECKOUT_PROBE.
  #   adaptor.write_secret("ltm monitor http", "/Common/probe", "password",
  #                        BigIP::SecretToken.new("checkout-probe"))
  #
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

    # See RestClient#[].
    def route(client, template, parameters)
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
