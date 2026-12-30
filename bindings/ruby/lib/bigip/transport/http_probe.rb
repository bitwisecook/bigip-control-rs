# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../adaptor/native"

module BigIP
  # Exact-protocol HTTP evidence collected at this process's network vantage.
  module HTTPProbe
    # Owned response metadata. Headers preserve order and repeated fields. An
    # observed status such as 302 or 503 is evidence returned to the caller.
    Evidence = Struct.new(:vantage, :scope_revision, :endpoint, :authority, :resource, :http_host,
                          :peer, :local, :verified_name, :leaf_sha256, :roots_sha256, :started_at,
                          :headers_elapsed, :requested_protocol, :observed_protocol, :method,
                          :trust, :status, :headers, keyword_init: true)

    # Send a single HEAD or GET to a literal endpoint. In TLS mode authority is
    # the verification name. A DNS authority also supplies SNI. An explicit
    # ca_pem replaces the public roots. The optional leaf_sha256 is 32 binary
    # bytes. Timeout is in seconds.
    # Returns as soon as the bounded headers are complete, without reading the
    # response body, following redirects, retrying or changing protocols.
    def self.observe(endpoint, authority:, vantage:, scope_revision:, resource: "/", http_host: nil,
                     protocol: :http11, method: :head, trust: :tls, ca_pem: nil, leaf_sha256: nil, timeout: 5)
      timeout_ms = AdaptorNative.milliseconds(timeout)
      raise ArgumentError, "HTTP probe requires a positive timeout" if timeout_ms.nil?

      AdaptorNative.load_native
      record = AdaptorNative.http_probe(endpoint, {
        authority: authority, vantage: vantage, scope_revision: scope_revision, resource: resource,
        http_host: http_host, protocol: protocol, method: method, trust: trust,
        ca_pem: ca_pem, leaf_sha256: leaf_sha256, timeout_ms: timeout_ms
      })
      seconds, nanos = record.fetch(:started_at)
      record[:started_at] = Time.at(seconds, nanos, :nanosecond).utc.freeze
      seconds, nanos = record.fetch(:headers_elapsed)
      record[:headers_elapsed] = seconds + Rational(nanos, 1_000_000_000)
      Evidence.new(**record).freeze
    end
  end
end
