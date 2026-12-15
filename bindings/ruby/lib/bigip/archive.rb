# SPDX-License-Identifier: MIT

require_relative "managed"

module BigIP
  # Read-only managed objects backed by a saved SCF, UCS or QKView.
  class ArchiveAdaptor < ReadAdaptor
    attr_reader :path, :format

    def initialize(client, path, format:, authority:, passphrase: nil)
      unless [:scf, :ucs, :qkview].include?(format)
        raise ArgumentError, "expected :scf, :ucs or :qkview"
      end

      @path = path.to_s.dup.freeze
      @format = format
      configuration = { kind: "archive", path: @path, format: format, passphrase: passphrase&.dup&.freeze }.freeze
      super(client, configuration, authority: authority)
    end

    # Describe the archive without including its passphrase.
    def inspect
      "#<#{self.class} format=#{format.inspect} path=#{path.inspect} authority=#{authority.inspect}>"
    end
  end
end
