# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # A class that holds a password or a passphrase. Marshal and YAML cannot write it, so a
  # dump or a log never holds the credential. inspect already omits it.
  module HoldsCredentials # :nodoc:
    def marshal_dump
      raise TypeError, "#{self.class} holds a credential, so it cannot be dumped"
    end

    def _dump(_level)
      raise TypeError, "#{self.class} holds a credential, so it cannot be dumped"
    end

    def encode_with(_coder)
      raise TypeError, "#{self.class} holds a credential, so it cannot be dumped"
    end
  end

  # Warns one time for each old name, as Ruby warns for its own deprecated names: with -w, or
  # with Warning[:deprecated] = true on Ruby 3.0 and later.
  module Deprecation # :nodoc:
    @warned = {}
    @lock = Mutex.new

    # The location is the caller of the method that calls this, plus +depth+ frames.
    def self.warn(old, replacement, depth: 0)
      return unless @lock.synchronize { @warned[old] ? false : (@warned[old] = true) }

      message = "#{old} is deprecated and goes away in the next minor version; use #{replacement}"
      if RUBY_VERSION >= "3.0"
        Kernel.warn(message, uplevel: 2 + depth, category: :deprecated)
      elsif $VERBOSE
        Kernel.warn(message, uplevel: 2 + depth)
      end
    end
  end
  private_constant :Deprecation

  # The bridge rejected an operation. The message has the diagnostic.
  class BindingError < StandardError
    # The code of the protocol as a string, for example "wrong_device". Deprecated: read the
    # "code" and the "class" of +record+, the code and the class of the taxonomy.
    attr_reader :code
    # The whole error as the bridge gave it, as a Hash, or nil.
    attr_reader :record

    def initialize(code, message, record = nil)
      @code = code
      @record = record&.freeze
      super(message)
    end
  end
end
