# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require_relative "error"

module BigIP
  # The JSON requests and replies of the binding protocol, in the native module.
  module Protocol # :nodoc:
    # Runs one operation on the connection of a driver, or with no device. The last exception of a
    # callback, such as an exchange, is the cause of the error.
    def self.invoke(operation, input, driver: nil, drivers: nil, providers: nil, timeout: nil)
      unless providers.nil? || providers.is_a?(Providers)
        raise TypeError, "expected BigIP::Providers, not #{providers.class}"
      end

      AdaptorNative.load_native
      prepared = request(operation, input)
      limit = AdaptorNative.milliseconds(timeout)
      provider_spec = providers&.to_native
      reply, cause = if drivers
                       # A reader preview uses credential and secret callbacks without opening a journal.
                       provider_spec[0] = nil if provider_spec
                       AdaptorNative.native_invoke_drivers(drivers, provider_spec, prepared, limit)
                     else
                       AdaptorNative.native_invoke(driver&.to_native, provider_spec, prepared, limit)
                     end
      begin
        result(reply)
      rescue BindingError => error
        raise error, cause: cause
      end
    end

    def self.request(operation, input)
      JSON.generate(version: 1, operation: operation, input: input)
    end

    def self.result(reply)
      envelope = JSON.parse(reply)
      unless envelope.is_a?(Hash) && envelope["version"] == 1 &&
             envelope.key?("result") != envelope.key?("error")
        raise IOError, "invalid BIG-IP reply"
      end
      raise error(envelope["error"]) if envelope["error"]

      envelope.fetch("result")
    end

    def self.error(fields)
      detail = fields["detail"]
      if detail&.key?("tmsh")
        return TmshError.new(fields.fetch("code"), fields.fetch("message"), detail.fetch("tmsh").fetch("delivery"), fields)
      end
      return DeclaredFailure.error(fields) if detail

      BindingError.new(fields.fetch("code"), fields.fetch("message"), fields)
    end
    private_class_method :request, :result, :error
  end
  private_constant :Protocol
end
