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

  # The bridge rejected an operation. The message has the diagnostic.
  class BindingError < StandardError
    # The rejection code as a string, for example "wrong_device".
    attr_reader :code

    def initialize(code, message)
      @code = code
      super(message)
    end
  end
end
