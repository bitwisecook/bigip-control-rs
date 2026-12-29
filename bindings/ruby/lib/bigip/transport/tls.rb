# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../adaptor/native"

module BigIP
  # Live TLS evidence for a serving listener.
  module TLS
    # Owned evidence from one fresh, verified handshake.
    class Observation
      attr_reader :endpoint, :verified_name, :sni, :started_at, :trust_roots_sha256, :leaf_der

      def initialize(endpoint, verified_name, sni, seconds, nanoseconds, trust_roots_sha256, leaf_der) # :nodoc:
        @endpoint = endpoint
        @verified_name = verified_name
        @sni = sni
        @started_at = Time.at(seconds, nanoseconds, :nanosecond).utc.freeze
        @trust_roots_sha256 = trust_roots_sha256
        @leaf_der = leaf_der
        freeze
      end
    end

    # Verify a fresh TLS connection to a literal IPv4 or bracketed IPv6 address with port.
    # Choose +:send+ or +:omit+ for SNI. Both modes verify the DNS name against
    # the explicit PEM trust roots. Pass a positive timeout in seconds. The probe sends no application data.
    # Independently attribute the physical member when the socket address is shared.
    def self.probe_handshake(endpoint, verification_name:, sni:, ca_pem:, timeout:)
      timeout_ms = AdaptorNative.milliseconds(timeout)
      raise ArgumentError, "the TLS probe needs a timeout" if timeout_ms.nil?

      AdaptorNative.load_native
      Observation.new(*AdaptorNative.native_probe_tls_handshake(endpoint, verification_name, sni, ca_pem, timeout_ms))
    end
  end
end
