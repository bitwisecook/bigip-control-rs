# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "../transport/tls"

module BigIP
  # Reconciles configured certificate identity and independent handshake evidence for a fleet.
  module TLSRollout
    # The physical member, qualified listener and selection route. Set +selector+ to
    # +:sni+, +:default_profile+, +:irule+ or +:ltm_policy+. A default-profile path
    # has no +server_name+. iRule and LTM policy paths require a qualified +selector_object+.
    Path = Struct.new(:member, :listener, :selector, :selector_object, :server_name, keyword_init: true)
    # The normalized leaf serial and SHA-256 digest, both in hexadecimal.
    Leaf = Struct.new(:serial, :sha256, keyword_init: true)
    # The approved selector and trust revisions and verification name for one path.
    Required = Struct.new(:path, :selector_digest, :verification_name, :trust_revision, keyword_init: true)
    # The approved scope and generation. Times and evidence age are integers in seconds.
    Request = Struct.new(:generation, :scope_revision, :expected_leaf, :evidence_not_before, :leaf_expires_at,
                         :max_evidence_age, :required, keyword_init: true)
    # Configuration readback on one path. Omit the digest or leaf when unknown.
    Configured = Struct.new(:path, :observed_at, :selector_digest, :leaf, keyword_init: true)
    # The observed scope, whether its inventory is complete, and the readback selections.
    Inventory = Struct.new(:scope_revision, :complete, :selections, keyword_init: true)
    # One independent handshake. Record the actual serving member, whether the handshake was
    # fresh, the observed leaf and selector digest, and the verified chain, trust and name.
    Handshake = Struct.new(:generation, :scope_revision, :path, :serving_member, :observed_at,
                           :fresh_handshake, :leaf, :selector_digest, :chain_verified, :trust_revision,
                           :verified_name, keyword_init: true)
    # Independent attribution read while the verified socket is still open.
    # Either field can remain nil when the read cannot establish it.
    Attribution = Struct.new(:member, :selector_digest, keyword_init: true)
    # An approved path and its evidence status.
    Selection = Struct.new(:path, :status)
    # An owned, frozen result in approved path order.
    class Verification
      attr_reader :generation, :reviewed_scope_revision, :observed_scope_revision, :evaluated_at,
                  :scope_holds, :selections

      def initialize(generation, reviewed, observed, evaluated_at, complete, holds, selections) # :nodoc:
        @generation = generation
        @reviewed_scope_revision = reviewed
        @observed_scope_revision = observed
        @evaluated_at = evaluated_at
        @complete = complete
        @scope_holds = holds.freeze
        @selections = selections.map do |path, status|
          member, listener, selector, object, name = path
          selected = Path.new(member: member, listener: listener, selector: selector,
                              selector_object: object, server_name: name).freeze
          Selection.new(selected, status).freeze
        end.freeze
        freeze
      end

      # True when all reviewed paths have matching, current configuration and handshake evidence.
      def complete?
        @complete
      end
    end

    # Fingerprint the CA roots for the reviewed Required#trust_revision.
    def self.serving_trust_revision(ca_pem)
      AdaptorNative.load_native
      AdaptorNative.native_tls_serving_trust_revision(ca_pem)
    end

    # Collect an owned Handshake for a reviewed path on a literal socket address with port.
    # The reviewed path supplies the verification name and SNI. The block receives
    # a BigIP::TLS::Connection and returns an Attribution based on appliance evidence.
    # Use the connection's remaining seconds to bound those reads before the socket closes.
    def self.observe_serving(request, path:, endpoint:, ca_pem:, timeout:)
      raise ArgumentError, "TLS serving attribution needs a block" unless block_given?

      timeout_ms = AdaptorNative.milliseconds(timeout)
      raise ArgumentError, "the TLS serving observation needs a timeout" if timeout_ms.nil?

      AdaptorNative.load_native
      generation, scope, native_path, member, time, fresh, native_leaf, digest, verified, trust, name =
        AdaptorNative.native_observe_tls_serving(request, path, endpoint, ca_pem, timeout_ms) do |token, evidence, local, peer|
          attribution = yield TLS::Connection.new(token, evidence, local, peer)
          raise TypeError, "expected TLSRollout::Attribution" unless attribution.is_a?(Attribution)

          [attribution.member, attribution.selector_digest]
        end
      owner, listener, selector, object, server_name = native_path
      observed_path = Path.new(member: owner, listener: listener, selector: selector,
                               selector_object: object, server_name: server_name).freeze
      leaf = Leaf.new(serial: native_leaf[0], sha256: native_leaf[1]).freeze if native_leaf
      Handshake.new(generation: generation, scope_revision: scope, path: observed_path, serving_member: member,
                    observed_at: time, fresh_handshake: fresh, leaf: leaf, selector_digest: digest,
                    chain_verified: verified, trust_revision: trust, verified_name: name).freeze
    end

    # Verify an approved Request against observed Inventory and Handshake records.
    # Supply +now:+ as whole Unix seconds. A held rollout returns a Verification
    # with +complete?+ false. No device requests are made.
    def self.verify(request, inventory:, handshakes:, now:)
      AdaptorNative.load_native
      Verification.new(*AdaptorNative.native_verify_tls_rollout(request, inventory, handshakes, now))
    end
  end
end
