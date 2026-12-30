# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../transport/tls"
require_relative "tcp"

module BigIP
  module TLS
    # The reviewed TLS target, trust roots, and handshake start window.
    # Fingerprints are 32 binary bytes. The timeout is in seconds.
    class ListenerReview
      def initialize(endpoint:, verification_name:, sni:, vantage:, scope_revision:, trust_roots_sha256:,
                     not_before:, not_after:, timeout:, leaf_sha256: nil)
        unless not_before.is_a?(Time) && not_after.is_a?(Time)
          raise TypeError, "the TLS observation window needs two Time values"
        end
        unless sni == :send || sni == :omit
          raise ArgumentError, "use :send or :omit for TLS SNI"
        end

        limit = AdaptorNative.milliseconds(timeout)
        raise ArgumentError, "the TLS listener probe needs a timeout" if limit.nil?

        @wire = {
          target: {
            endpoint: String(endpoint).dup.freeze, verificationName: String(verification_name).dup.freeze,
            sni: sni.to_s.freeze, vantage: String(vantage).dup.freeze,
            scopeRevision: String(scope_revision).dup.freeze, timeoutMs: limit
          }.freeze,
          trustRootsSHA256: trust_roots_sha256.unpack1("H*").freeze,
          leafSHA256: leaf_sha256&.unpack1("H*")&.freeze,
          notBeforeUnixNs: unix_ns(not_before), notAfterUnixNs: unix_ns(not_after)
        }.freeze
        freeze
      end

      def to_wire # :nodoc:
        @wire
      end

      private

      def unix_ns(value)
        (value.to_r * 1_000_000_000).floor.to_s.freeze
      end
    end

    # Owned evidence of the TLS handshake and unique TCP row captured on the same socket.
    class ListenerObservation
      attr_reader :handshake, :local, :peer, :sample, :listener, :vantage, :scope_revision

      def initialize(receipt, listener) # :nodoc:
        observed = receipt.fetch("handshake")
        target = observed.fetch("target")
        seconds, nanos = Integer(observed.fetch("startedAtUnixNs"), 10).divmod(1_000_000_000)
        @handshake = Observation.new(target.fetch("endpoint").freeze, target.fetch("verificationName").freeze,
                                       target.fetch("sni").to_sym, seconds, nanos,
                                       [observed.fetch("trustRootsSHA256")].pack("H*").freeze,
                                       [observed.fetch("leafDER")].pack("H*").freeze)
        @local = socket_endpoint(observed.fetch("local"))
        @peer = socket_endpoint(observed.fetch("peer"))
        @sample = TcpSample.new(receipt.fetch("sample"))
        @listener = listener
        @vantage = target.fetch("vantage").freeze
        @scope_revision = target.fetch("scopeRevision").freeze
        freeze
      end

      private

      def socket_endpoint(value)
        endpoint = Endpoint.parse(value)
        SocketEndpoint.new(endpoint.ip.to_s, endpoint.port, endpoint.route_domain || 0)
      end
    end
  end
end
