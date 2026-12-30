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

    # One endpoint of the verified socket. +scope_id+ is the IPv6 interface scope.
    class SocketEndpoint
      attr_reader :ip, :port, :scope_id

      def initialize(ip, port, scope_id) # :nodoc:
        @ip = ip.freeze
        @port = port
        @scope_id = scope_id
        freeze
      end
    end

    # The verified socket borrowed on the Ruby thread that runs the inspection block.
    # Handshake evidence and addresses can be kept after the socket closes.
    class Connection
      attr_reader :handshake, :local, :peer

      def initialize(token, handshake, local, peer) # :nodoc:
        @token = token
        @handshake = Observation.new(*handshake)
        @local = SocketEndpoint.new(*local)
        @peer = SocketEndpoint.new(*peer)
        freeze
      end

      # Remaining time in seconds, rounded down to whole milliseconds.
      def remaining
        Rational(AdaptorNative.native_tls_inspection_io(@token, :remaining, nil), 1000)
      end

      # Read up to +limit+ bytes once. An empty binary String means end of stream.
      # Limit must be between 1 and 65536.
      def read(limit)
        AdaptorNative.native_tls_inspection_io(@token, :read, limit)
      end

      # Write 1 through 65536 bytes once. The number accepted can be a short count.
      # A write error can occur after some data has reached the peer.
      def write(bytes)
        AdaptorNative.native_tls_inspection_io(@token, :write, bytes)
      end

      # Flush buffered output within the original TLS deadline.
      def flush
        AdaptorNative.native_tls_inspection_io(@token, :flush, nil)
      end
    end

    # The owned verification evidence and the value returned by the inspection block.
    class Inspection
      attr_reader :handshake, :result

      def initialize(handshake, result) # :nodoc:
        @handshake = Observation.new(*handshake)
        @result = result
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

    # Verify the serving TLS handshake, then yield the connection while it is open.
    # The literal socket address and trust options are the same as for probe_handshake.
    # Bound external lookups with Connection#remaining and finish socket I/O before
    # the block returns. The SDK closes the socket, preserves the block's exceptions
    # and nonlocal exits, and refuses a successful inspection after the deadline.
    def self.inspect_handshake(endpoint, verification_name:, sni:, ca_pem:, timeout:)
      raise ArgumentError, "the TLS inspection needs a block" unless block_given?

      timeout_ms = AdaptorNative.milliseconds(timeout)
      raise ArgumentError, "the TLS inspection needs a timeout" if timeout_ms.nil?

      AdaptorNative.load_native
      handshake, result = AdaptorNative.native_inspect_tls_handshake(
        endpoint, verification_name, sni, ca_pem, timeout_ms
      ) do |token, evidence, local, peer|
        yield Connection.new(token, evidence, local, peer)
      end
      Inspection.new(handshake, result)
    end
  end
end
