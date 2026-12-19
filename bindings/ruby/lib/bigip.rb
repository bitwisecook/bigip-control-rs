# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "open3"
require_relative "bigip/envelope"
require_relative "bigip/error"
require_relative "bigip/transport/rest"
require_relative "bigip/transport/exchange"
require_relative "bigip/transport/ssh"
require_relative "bigip/driver/rest"
require_relative "bigip/driver/declared"
require_relative "bigip/driver/tmsh"
require_relative "bigip/model/types"
require_relative "bigip/adaptor/managed"
require_relative "bigip/adaptor/archive"
require_relative "bigip/adaptor/tmsh"
require_relative "bigip/adaptor/adaptor"
require_relative "bigip/application/release"
require_relative "bigip/estate/deployment"
require_relative "bigip/secret/secrets"
require_relative "bigip/profile/timing"
require_relative "bigip/profile/connections"

# Reads BIG-IP configurations and plans changes through bigip-control-bridge.
module BigIP
  # Runs each operation in a new bigip-control-bridge process.
  class Client
    # The executable is a path, or a name on PATH.
    def initialize(executable: "bigip-control-bridge")
      @executable = executable
    end

    # Parses one BIG-IP endpoint into an Endpoint.
    def endpoint(source)
      Endpoint.new(source, invoke("endpoint_parse", source))
    end

    # Parses a list of endpoints in one bridge process. The order does not change.
    def endpoints(sources)
      sources.zip(invoke("endpoint_parse", sources)).map do |source, fields|
        Endpoint.new(source, fields)
      end
    end

    # Parses a tmsh monitor expression into a MonitorPolicy.
    def monitor_policy(expression)
      MonitorPolicy.from_projection(invoke("monitor_policy", expression))
    end

    # Decodes the original JSON body of a saved rule stats response into a RuleTiming.
    def parse_rule_timing(rule, document)
      RuleTiming.new(invoke("profile_timing_decode", rule: rule, document: document))
    end

    # Opens an EstateFixture from a JSON file. With reject_publication, the fixture
    # refuses the publication and the transaction rolls back. The agents are a Hash from
    # each authority to the SecretMap of its agent. With them, the fixture refuses a secret
    # that its agent does not supply. Without them, it accepts each secret.
    def estate_fixture(path, reject_publication: false, agents: nil)
      EstateFixture.new(self, path, reject_publication: reject_publication, agents: agents)
    end

    # Reads the SecretMap of an agent from TOML text, or from a Hash with the same fields.
    def secret_map(source)
      SecretMap.new(self, invoke("secret_map", source))
    end

    # Returns the secrets that the agent of each authority must supply, as a Hash from the
    # authority to an Array of SecretToken. The manifest is a Hash. Opens no connection.
    def estate_secrets(manifest)
      invoke("estate_secrets", manifest: manifest).transform_values do |tokens|
        tokens.map { |token| SecretToken.from_projection(token) }
      end
    end

    # Plans a Release and returns a ReleasePlan.
    def plan_release(release)
      ReleasePlan.from_projection(invoke("application_plan", release.to_h))
    end

    # Plans a creation (no previous Declaration), a replacement, or a deletion (no desired
    # Declaration) and returns a DeclaredPlan. Opens no connection. The previous one must be
    # the declaration that made the application. The two must have the same application and
    # settings. Raises DeclarationError if they do not make a plan.
    def plan_declared(previous: nil, desired: nil)
      fields = invoke("declared_plan", previous: previous&.to_h, desired: desired&.to_h)
      DeclaredPlan.new(fields, previous, desired)
    end

    # Compares a Declaration with a response for its application that you saved, and returns
    # a ComparedApplication. The response is a Hash. Opens no connection.
    def compare_declared(declaration, response)
      ComparedApplication.new(invoke("declared_compare", declaration: declaration.to_h, response: response))
    end

    # Runs a DeclaredPlan on a device in memory, with the requests and checks of a real one,
    # and returns an AppliedDeclaration. Opens no connection. The device has the current
    # Declaration, or the previous one of the plan. It accepts every declaration, so this
    # does not prove that a BIG-IP device does the same. With the fault :refuse the device
    # refuses the change. With :lose_response it makes the change and its response is lost.
    # Raises DeclaredApplyError as ReadAdaptor#apply_declared does.
    def rehearse_declared(plan, current: nil, fault: nil)
      AppliedDeclaration.new(
        invoke("declared_rehearse", previous: plan.previous&.to_h, desired: plan.desired&.to_h,
                                    current: current&.to_h, fault: fault)
      )
    end

    # Opens a saved SCF, UCS or QKView as an ArchiveAdaptor. The passphrase is for an
    # encrypted UCS.
    def archive(path, format:, authority: "default", passphrase: nil)
      ArchiveAdaptor.new(self, path, format: format, authority: authority, passphrase: passphrase)
    end

    # Returns a ReadAdaptor for a driver. The authority is the name of the configuration
    # source in each ObjectIdentity.
    #
    # Deprecated: use BigIP::Adaptor.open with a RestDriver, a TmshDriver or an ArchiveDriver,
    # then Adaptor#device and Device#load. This goes away in the next minor version.
    def adaptor(driver:, authority:)
      Deprecation.warn("BigIP::Client#adaptor", "BigIP::Adaptor.open(drivers)")
      driver.adaptor(self, authority: authority)
    end

    # Encodes a v21 route template, its parameters and a query. Opens no connection.
    def rest_request_target(template, *parameters, query: {})
      invoke("rest_bind", RestInput.bind(template, parameters, query))
    end

    # Returns a RestClient for an IControlRest or an Exchange. It accepts only read methods.
    def rest(driver)
      unless [IControlRest, Exchange].any? { |type| driver.is_a?(type) }
        raise ArgumentError, "expected a direct REST driver"
      end

      RestClient.new(self, driver)
    end

    # Returns the result of an operation. Its hashes have string keys. Raises
    # BindingError if the bridge rejects the operation, and IOError if the subprocess
    # fails.
    #
    #   client = BigIP::Client.new
    #   policy = client.invoke("monitor_policy", "/Common/tcp")
    #   puts policy.fetch("mode")
    def invoke(operation, input)
      payload = Envelope.request(operation, input)
      output, diagnostic, status = Open3.capture3(@executable, "binding", stdin_data: payload)
      raise IOError, diagnostic.strip unless status.success?

      Envelope.result(output)
    end
  end
end
