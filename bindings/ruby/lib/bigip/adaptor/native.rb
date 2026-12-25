# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "rbconfig"
require_relative "../error"
require_relative "../secret/secrets"
require_relative "../transport/exchange"
require_relative "errors"

module BigIP
  # The Ruby side of the native adaptor. It loads the native module, and the native code calls it
  # for each exchange, resolver, credentials function and error.
  module AdaptorNative # :nodoc:
    MAXIMUM_MS = 0xFFFF_FFFF
    MAXIMUM_AGE = 0xFFFF_FFFF_FFFF
    # The version of the ABI in bindings/c/bigip/call.h.
    ABI_VERSION = 1
    @loaded = false

    # Loads the native module. Its folder has the version of the Ruby interface for extensions.
    # Raises LoadError if the gem has none for this Ruby.
    def self.load_native
      return if @loaded

      begin
        require_relative "../native/#{RbConfig::CONFIG.fetch('ruby_version')}/bigip_native"
      rescue LoadError => error
        raise LoadError, "bigip-control has no native module for Ruby #{RUBY_VERSION} on #{RUBY_PLATFORM}. " \
                         "See docs/build-bindings.md (#{error.message})"
      end
      check_abi(Native.const_defined?(:ABI_VERSION) ? Native::ABI_VERSION : "none")
      Native.init_adaptor
      @loaded = true
    end

    def self.check_abi(version)
      return if version == ABI_VERSION

      raise LoadError, "bigip.abi.version: the native module of bigip-control has version #{version} of the ABI, " \
                       "and the gem needs version #{ABI_VERSION}: install both from the same release"
    end
    private_class_method :check_abi

    # Seconds to the milliseconds of the limit of a call, rounded up. nil has no limit.
    def self.milliseconds(timeout)
      return nil if timeout.nil?
      unless timeout.is_a?(Numeric) && timeout.real? && timeout.to_f.finite?
        raise TypeError, "timeout is a number of seconds"
      end
      raise ArgumentError, "timeout must be more than 0 seconds" unless timeout.positive?

      milliseconds = (timeout * 1000).ceil
      raise ArgumentError, "timeout is too long" if milliseconds > MAXIMUM_MS

      milliseconds
    end

    # The seconds of an age of a cache to milliseconds, rounded up, so that only 0 is 0. nil is no age.
    def self.age(seconds)
      return nil if seconds.nil?
      unless seconds.is_a?(Numeric) && seconds.real? && !seconds.to_f.nan?
        raise TypeError, "an age is a number of seconds"
      end
      raise ArgumentError, "an age must not be negative" if seconds.negative?

      seconds >= MAXIMUM_AGE ? MAXIMUM_AGE * 1000 : (seconds * 1000).ceil
    end

    # The answer of an exchange as [status, pairs of headers, body].
    def self.driver_answer(found)
      unless found.is_a?(Array) && found.size == 3
        raise TypeError, "an exchange returns [status, headers, body], not #{found.class}"
      end

      status, headers, body = found
      pairs = headers.to_a.flat_map do |name, values|
        Array(values).map { |value| [name.to_s, value.to_s] }
      end
      [Integer(status), pairs, body.to_s]
    end

    # Asks a resolver of the program. Returns a copy of the value that the native code overwrites.
    def self.resolve_secret(resolver, location, source, version, kind, settings, application)
      lookup = SecretLookup.new(location.freeze, source: source.freeze, version: version&.freeze,
                                                 kind: kind.freeze, settings: settings.freeze,
                                                 application: application.freeze)
      found = resolver.respond_to?(:resolve) ? resolver.resolve(lookup) : resolver.call(lookup)
      case found
      when nil then nil
      when SecretValue
        revealed = found.reveal
        begin
          copy(revealed)
        ensure
          revealed.bytesize.times { |index| revealed.setbyte(index, 0) }
          found.clear
        end
      when String then copy(found)
      else raise TypeError, "a resolver returns a String, a SecretValue or nil, not #{found.class}"
      end
    end

    # Asks the credentials function of the program for the password of an account. Returns a
    # copy that the native code overwrites, or nil.
    def self.credential(function, authority, account)
      found = function.call(authority.freeze, account.freeze)
      case found
      when nil then nil
      when SecretValue
        revealed = found.reveal
        begin
          copy(revealed)
        ensure
          revealed.bytesize.times { |index| revealed.setbyte(index, 0) }
          found.clear
        end
      when String then copy(found)
      else raise TypeError, "a credentials function returns a String, a SecretValue or nil, not #{found.class}"
      end
    end

    def self.copy(text)
      (String.new(capacity: text.bytesize) << text).force_encoding(Encoding::BINARY)
    end

    def self.error(fields, adaptor)
      ErrorRecord.value_of_fields(fields, adaptor)
    end

    # The error of one record of the library, as bigip_error_record gives it, with its cause. Nil
    # if the text is not a record.
    def self.error_from_record(json)
      load_native
      fields = native_error_fields(json.to_s)
      fields && ErrorRecord.value_of_fields(fields, nil)
    end

    # Raises the error of a call. With a cause from an exchange or a resolver, that is the cause.
    # Else the error of the layer below in the record is the cause. Without either, Ruby sets the
    # cause when the call was in a rescue.
    def self.raise_error(fields, adaptor, cause)
      error = ErrorRecord.from_fields(fields, adaptor)
      cause ||= ErrorRecord.cause_of(fields, adaptor)
      raise error if cause.nil?

      raise error, cause: cause
    end

    def self.deep_freeze(value)
      case value
      when Hash then value.each_value { |item| deep_freeze(item) }
      when Array then value.each { |item| deep_freeze(item) }
      when String then value.freeze
      end
      value.freeze
    end

    def self.callable(target, block, what)
      raise ArgumentError, "give #{what} or a block, not both" if target && block

      target ||= block
      raise ArgumentError, "give #{what} or a block" if target.nil?

      target
    end
  end
end
