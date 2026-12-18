# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "error"

module BigIP
  # The JSON request and reply of the bridge and of the native module.
  module Envelope # :nodoc:
    def self.request(operation, input)
      JSON.generate(version: 1, operation: operation, input: input)
    end

    def self.result(reply)
      envelope = JSON.parse(reply)
      unless envelope.is_a?(Hash) && envelope["version"] == 1 &&
             envelope.key?("result") != envelope.key?("error")
        raise IOError, "invalid BIG-IP response envelope"
      end
      raise error(envelope["error"]) if envelope["error"]

      envelope.fetch("result")
    end

    def self.error(fields)
      detail = fields["detail"]
      if detail&.key?("secret")
        return SecretError.new(detail.fetch("secret").fetch("reason").to_sym, fields.fetch("message"))
      end
      if detail&.key?("tmsh")
        return TmshError.new(legacy_code(fields), fields.fetch("message"), detail.fetch("tmsh").fetch("delivery"))
      end
      return DeclaredFailure.error(fields) if detail

      BindingError.new(legacy_code(fields), fields.fetch("message"), fields)
    end
    private_class_method :error

    # The code of the protocol; the record also has the code of the taxonomy.
    def self.legacy_code(fields)
      fields["legacy_code"] || fields.fetch("code")
    end
    private_class_method :legacy_code
  end
  private_constant :Envelope
end
