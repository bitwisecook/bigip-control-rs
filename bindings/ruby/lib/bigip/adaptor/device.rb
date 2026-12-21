# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "native"

module BigIP
  # One device of an adaptor. Adaptor#device gives it.
  class Device
    attr_reader :authority

    # The Key of an object of a catalogue kind, such as "ltm/pool". No I/O. Raises InvalidError
    # for a kind that the catalogue does not have.
    def key(kind, path)
      native_key(kind, path)
    end

    # Loads objects into a View: every object of the kind, or the keys, or both, and each object
    # that a link path of +follow+ reaches. With +whole+, the account sees every partition, so a
    # missing object is absent.
    def load(kind: nil, keys: [], follow: [], whole: false, timeout: nil)
      authority, observations, differences, handle = native_load(kind, Array(keys), Array(follow),
                                                                 whole ? true : false, AdaptorNative.milliseconds(timeout))
      View.__send__(:new, authority, observations, differences, handle)
    end

    # Reads statistics joined to a View from this device. Returns a Hash with samples and diagnostics.
    def statistics(view, kind, timeout: nil)
      raise TypeError, "expected a BigIP::View, not #{view.class}" unless view.is_a?(View)

      JSON.parse(native_statistics(view.native_handle, kind, AdaptorNative.milliseconds(timeout)))
    end

    # A Transaction on this device. No I/O. The request ID finds the same run again. With an
    # +owner+, it changes objects for that owner: a claim of another owner is a blocker. Without
    # one, it changes only unclaimed objects.
    def transaction(request_id: nil, owner: nil)
      tx = native_transaction(request_id&.to_s)
      tx.__send__(:native_set_owner, owner.to_s) unless owner.nil?
      tx
    end

    # Records ownership claims of existing objects, with no change to their fields: the live
    # revision, the +managed+ fields (none is the full object), the +actor+ and the +approval+.
    # With +expected+, a View of the review, each object must be as that view read it. All claims
    # are written, or none. Returns a Claim for each key.
    #
    # Raises NotFoundError (bigip.adopt.absent) for an object that is not present, StaleError
    # (bigip.adopt.changed) for an object that changed since +expected+, and ConflictError
    # (bigip.ownership.other) for an object of another owner.
    def adopt(keys, owner:, actor:, approval:, managed: [], expected: nil, timeout: nil)
      unless expected.nil? || expected.is_a?(View)
        raise TypeError, "expected a BigIP::View, not #{expected.class}"
      end

      native_adopt(Array(keys), owner, Array(managed), actor, approval, expected&.native_handle,
                   AdaptorNative.milliseconds(timeout))
    end

    # The Claim of each key, or nil. Reads the journal only.
    def claims(keys)
      native_claims(Array(keys))
    end

    # Ends the management of objects by their owner, and leaves the objects in place. Returns the
    # Claim that ended for each key. Raises NotFoundError (bigip.ownership.none) for an object
    # with no claim. Reads and writes the journal only.
    def relinquish(keys, owner:, actor:, approval:)
      native_relinquish(Array(keys), owner, actor, approval)
    end

    # Drafts a Declarative API workload from JSON. No I/O.
    def declared_workload(document, owner:, request_id: nil)
      native_declared_workload(document, owner, request_id)
    end

    # A Transaction from the stored form of a preview: a Hash, or its JSON text. Qualify reads
    # again.
    def restore(stored)
      native_restore(stored.is_a?(String) ? stored : JSON.generate(stored))
    end

    def inspect
      "#<#{self.class} #{authority}>"
    end
  end
end
