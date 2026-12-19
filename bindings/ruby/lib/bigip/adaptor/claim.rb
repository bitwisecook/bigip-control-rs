# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # An ownership claim of one object, in the journal of the adaptor. Device#adopt, Device#claims
  # and Device#relinquish give it. Two claims with the same values are equal.
  class Claim
    # The authority of the device.
    attr_reader :authority
    # The Key of the object.
    attr_reader :key
    # The owner, such as an application.
    attr_reader :owner
    # A frozen Array of the fields that the owner manages. Empty for the full object.
    attr_reader :managed
    # The revision of the object at the adoption, or nil.
    attr_reader :revision
    # The digest of the object at the adoption.
    attr_reader :digest
    # Who adopted it.
    attr_reader :actor
    # The approval of the adoption, such as a change ticket.
    attr_reader :approval
    # Seconds since 1970 of the adoption.
    attr_reader :at

    def initialize(authority, key, owner, managed, revision, digest, actor, approval, at)
      @authority = authority
      @key = key
      @owner = owner
      @managed = managed
      @revision = revision
      @digest = digest
      @actor = actor
      @approval = approval
      @at = at
      freeze
    end
    private_class_method :new

    def to_a
      [authority, key, owner, managed, revision, digest, actor, approval, at]
    end

    def ==(other)
      other.is_a?(Claim) && to_a == other.to_a
    end
    alias eql? ==

    def hash
      to_a.hash
    end

    def inspect
      "#<#{self.class} #{key} owner=#{owner}>"
    end
  end
end
