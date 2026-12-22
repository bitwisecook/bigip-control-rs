# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # The library refused an operation of the binding protocol. The message has the diagnostic.
  class BindingError < StandardError
    # The namespaced code of the taxonomy, for example "bigip.device.identity-changed".
    attr_reader :code
    # The whole error as the library gave it, as a Hash, or nil.
    attr_reader :record

    def initialize(code, message, record = nil)
      @code = code
      @record = record&.freeze
      super(message)
    end
  end
end
