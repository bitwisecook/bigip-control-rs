# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

module BigIP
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
