# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require_relative "native"

module BigIP
  # The providers of an adaptor: the journal, the resolver of secrets and the credentials
  # function.
  #
  # A resolver is an object with the method +resolve+, a Proc, or the block. It gets a
  # SecretLookup and returns a String, a SecretValue, or nil if it does not have the secret.
  #
  # A credentials function is an object with the method +call+. It gets the authority and the
  # account, and returns the password as a String or a SecretValue, or nil if it does not have it.
  # A connection asks it at each login, and keeps no password. With nil, or an exception, the login
  # fails with UnauthenticatedError, code bigip.credentials.failed. The error does not keep the
  # exception, because its text can contain the password.
  class Providers
    # The directory of a durable journal, or nil for a journal in memory.
    attr_reader :journal

    # A journal in memory, which ends with the process.
    def self.in_memory(secrets: nil, credentials: nil, &block)
      new(nil, resolver(secrets, block), function(credentials))
    end

    # A durable journal in a directory. A run continues from it in another process.
    def self.journal(directory, secrets: nil, credentials: nil, &block)
      new(directory.to_s.dup.freeze, resolver(secrets, block), function(credentials))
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

    def self.function(credentials)
      return nil if credentials.nil?
      raise TypeError, "a credentials function has the method call" unless credentials.respond_to?(:call)

      credentials
    end
    private_class_method :function

    def initialize(journal, secrets, credentials)
      @journal = journal
      @secrets = secrets
      @credentials = credentials
      freeze
    end
    private_class_method :new

    # The same providers with this resolver.
    def with_secrets(resolver = nil, &block)
      self.class.__send__(:new, journal, self.class.__send__(:resolver, resolver, block), @credentials)
    end

    # The same providers with this credentials function: an object with the method +call+, or the
    # block, that gets the authority and the account.
    def with_credentials(function = nil, &block)
      target = AdaptorNative.callable(function, block, "a credentials function")
      self.class.__send__(:new, journal, @secrets, self.class.__send__(:function, target))
    end

    # True if a resolver gives secrets.
    def secrets?
      !@secrets.nil?
    end

    # True if a credentials function gives passwords.
    def credentials?
      !@credentials.nil?
    end

    def resolver # :nodoc:
      @secrets
    end

    def to_native # :nodoc:
      [journal, @secrets, @credentials]
    end

    # Omits the resolver and the credentials function.
    def inspect
      "#<#{self.class} journal=#{journal.inspect} secrets=#{secrets?} credentials=#{credentials?}>"
    end
  end
end
