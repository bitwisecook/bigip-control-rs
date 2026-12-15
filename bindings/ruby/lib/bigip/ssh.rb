# SPDX-License-Identifier: MIT

require_relative "managed"

module BigIP
  # Managed tmsh reads through the native SSH carrier.
  class SshDriver
    # Use an OpenSSH known-hosts file to verify the management host.
    def initialize(host:, username:, password:, known_hosts:, port: 22)
      unless port.is_a?(Integer) && port.between?(1, 65_535)
        raise ArgumentError, "SSH port must be between 1 and 65535"
      end

      trust = known_hosts.to_s
      raise ArgumentError, "provide an OpenSSH known-hosts path" if trust.empty?

      @configuration = {
        kind: "ssh", host: host.dup.freeze, username: username.dup.freeze,
        password: password.dup.freeze, known_hosts: trust.dup.freeze, port: port
      }.freeze
    end

    # Bind read-only objects over tmsh.
    def adaptor(client, authority:)
      ReadAdaptor.new(client, @configuration, authority: authority)
    end

    # Keep credentials out of the default object representation.
    def inspect
      "#<#{self.class} host=#{@configuration.fetch(:host).inspect} port=#{@configuration.fetch(:port)}>"
    end
  end
end
