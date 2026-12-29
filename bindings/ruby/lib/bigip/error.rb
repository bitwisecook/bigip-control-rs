# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
  # A failure of a direct binding operation. Its code and record describe the
  # invocation. Use a Transaction for a checked change with a journal and recovery.
  #
  # {Inspect the error record}[link:../bindings/ruby/docs/binding-error.html#record] ·
  # {Read a canned REST reply}[link:../bindings/ruby/docs/drivers.html#read-a-canned-rest-reply]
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
