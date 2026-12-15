# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "json"
require "open3"
require_relative "bigip/types"
require_relative "bigip/estate"
require_relative "bigip/application"
require_relative "bigip/archive"
require_relative "bigip/rest"
require_relative "bigip/profile"
require_relative "bigip/connections"
require_relative "bigip/ssh"

# BIG-IP management operations.
module BigIP
  # A rejection returned by the versioned request protocol.
  class BindingError < StandardError
    # Machine-readable rejection code. The inherited message carries the diagnostic.
    attr_reader :code

    def initialize(code, message)
      @code = code
      super(message)
    end
  end

  # Calls the installed bigip-control-bridge executable.
  class Client
    # Use an explicit executable path or bigip-control-bridge from PATH.
    def initialize(executable: "bigip-control-bridge")
      @executable = executable
    end

    # Parse a BIG-IP host and service into an Endpoint.
    def endpoint(source)
      Endpoint.new(source, invoke("endpoint_parse", source))
    end

    # Parse a list of endpoints in one request, preserving the input order.
    def endpoints(sources)
      sources.zip(invoke("endpoint_parse", sources)).map do |source, fields|
        Endpoint.new(source, fields)
      end
    end

    # Parse a tmsh monitor expression into a MonitorPolicy.
    def monitor_policy(expression)
      MonitorPolicy.from_projection(invoke("monitor_policy", expression))
    end

    # Decode the original JSON body of a saved rule stats response.
    def parse_rule_timing(rule, document)
      RuleTiming.new(invoke("profile_timing_decode", rule: rule, document: document))
    end

    # Bind an on-disk fixture. Set reject_publication to exercise rollback.
    def estate_fixture(path, reject_publication: false)
      EstateFixture.new(self, path, reject_publication: reject_publication)
    end

    # Plan a release with the shared coordinator and return native stages and allocations.
    def plan_release(release)
      ReleasePlan.from_projection(invoke("application_plan", release.to_h))
    end

    # Bind read-only objects to a saved SCF, UCS or QKView.
    def archive(path, format:, authority: "snapshot", passphrase: nil)
      ArchiveAdaptor.new(self, path, format: format, authority: authority, passphrase: passphrase)
    end

    # Bind a driver to read-only managed objects in a configuration authority.
    def adaptor(driver:, authority:)
      driver.adaptor(self, authority: authority)
    end

    # Bind a v21 template to an encoded target without opening a connection.
    def rest_request_target(template, *parameters, query: {})
      invoke("rest_bind", RestInput.bind(template, parameters, query))
    end

    # Bind a read-only iControl REST driver.
    def rest(driver)
      raise ArgumentError, "expected a direct REST driver" unless driver.is_a?(RestDriver)

      RestClient.new(self, driver)
    end

    # Returns the operation result with string keys. Raises BindingError for a
    # rejected operation and IOError for a subprocess failure.
    #
    #   client = BigIP::Client.new
    #   policy = client.invoke("monitor_policy", "/Common/tcp")
    #   puts policy.fetch("mode")
    def invoke(operation, input)
      payload = JSON.generate(version: 1, operation: operation, input: input)
      output, diagnostic, status = Open3.capture3(@executable, "binding", stdin_data: payload)
      raise IOError, diagnostic.strip unless status.success?

      envelope = JSON.parse(output)
      unless envelope.is_a?(Hash) && envelope["version"] == 1 &&
             envelope.key?("result") != envelope.key?("error")
        raise IOError, "invalid BIG-IP response envelope"
      end

      if (error = envelope["error"])
        raise BindingError.new(error.fetch("code"), error.fetch("message"))
      end

      envelope.fetch("result")
    end
  end
end
