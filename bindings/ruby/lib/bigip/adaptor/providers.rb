# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # The providers of an adaptor: the journal and the resolver of secrets.
  #
  # A resolver is an object with the method +resolve+, a Proc, or the block. It gets a
  # SecretLookup and returns a String, a SecretValue, or nil if it does not have the secret.
  class Providers
    # The directory of a durable journal, or nil for a journal in memory.
    attr_reader :journal

    # A journal in memory, which ends with the process.
    def self.in_memory(secrets: nil, &block)
      new(nil, resolver(secrets, block))
    end

    # A durable journal in a directory. A run continues from it in another process.
    def self.journal(directory, secrets: nil, &block)
      new(directory.to_s.dup.freeze, resolver(secrets, block))
    end

    def self.resolver(secrets, block)
      return nil if secrets.nil? && block.nil?

      target = AdaptorNative.callable(secrets, block, "a resolver")
      unless target.respond_to?(:resolve) || target.respond_to?(:call)
        raise TypeError, "a resolver has the method resolve or call"
      end

      target
    end
    private_class_method :resolver

    def initialize(journal, secrets)
      @journal = journal
      @secrets = secrets
      freeze
    end
    private_class_method :new

    # The same providers with this resolver.
    def with_secrets(resolver = nil, &block)
      self.class.__send__(:new, journal, self.class.__send__(:resolver, resolver, block))
    end

    # True if a resolver gives secrets.
    def secrets?
      !@secrets.nil?
    end

    def to_native # :nodoc:
      [journal, @secrets]
    end

    # Omits the resolver.
    def inspect
      "#<#{self.class} journal=#{journal.inspect} secrets=#{secrets?}>"
    end
  end
end
