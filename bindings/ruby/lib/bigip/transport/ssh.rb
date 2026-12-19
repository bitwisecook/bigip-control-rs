# SPDX-License-Identifier: MIT

require_relative "../adaptor/managed"

module BigIP
  # Connection options for tmsh commands on SSH.
  class SshDriver
    include HoldsCredentials

    # known_hosts is the path of an OpenSSH known-hosts file. The driver records the key
    # of a new host. It refuses a host if the key is different from the recorded key. The
    # secrets are the resolver for ReadAdaptor#write_secret, as in IControlRest.
    def initialize(host:, username:, password:, known_hosts:, port: 22, secrets: nil)
      unless port.is_a?(Integer) && port.between?(1, 65_535)
        raise ArgumentError, "SSH port must be between 1 and 65535"
      end

      trust = known_hosts.to_s
      raise ArgumentError, "provide an OpenSSH known-hosts path" if trust.empty?

      @configuration = {
        kind: "ssh", host: host.dup.freeze, username: username.dup.freeze,
        password: password.dup.freeze, known_hosts: trust.dup.freeze, port: port
      }.freeze
      @secrets = secrets
    end

    # See Client#adaptor.
    def adaptor(client, authority:)
      ReadAdaptor.new(client, @configuration, authority: authority, secrets: @secrets)
    end

    # Omits the credentials and the resolver.
    def inspect
      "#<#{self.class} host=#{@configuration.fetch(:host).inspect} port=#{@configuration.fetch(:port)}>"
    end
  end
end
