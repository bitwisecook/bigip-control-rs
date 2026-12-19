# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "delegate"
require "json"
require "rbconfig"
require_relative "../error"
require_relative "rest"
require_relative "../driver/rest"

module BigIP
  # One iControl REST request for a CustomRestDriver.
  #
  # The body can contain the value of a secret, so +inspect+ does not show it. Do not log it.
  # It is nil for a read. The library overwrites it after the call.
  class RestRequest
    # The target is the path and the query, without the host. The headers are a Hash, and have
    # no credentials.
    attr_reader :method, :target, :headers, :body

    def initialize(method, target, headers, body)
      @method = method.freeze
      @target = target.freeze
      @headers = headers.freeze
      @body = body
    end

    def inspect
      "#<#{self.class} method=#{method.inspect} target=#{target.inspect}>"
    end
  end

  # A driver that you write, with your own HTTP client:
  #
  #   driver = BigIP::CustomRestDriver.new(secrets: BigIP::EnvSecretResolver.new, verifies_tls: true) do |request|
  #     answer = http.send_request(request.method, request.target, request.body, request.headers)
  #     [answer.code, answer.to_hash, answer.body]
  #   end
  #   adaptor = BigIP::Client.new.adaptor(driver: driver, authority: "east")
  #
  # The library makes each RestRequest, and decodes and checks each answer. The driver adds the
  # credentials, sends the request one time, and returns an Array with the status, the headers
  # and the body, for each status. The headers are a Hash or an Array of pairs, and a value can
  # be an Array.
  #
  # Give +verifies_tls: true+ if the driver verifies the certificate of the appliance. The library
  # sends a secret only through a driver that does, because another host could read it.
  #
  # If the driver raises an exception, the library reports that the result is not known. The
  # exception is the +cause+ of the BindingError or the SecretError, and its text is not in
  # their message.
  #
  # The driver needs the native module of this gem. The library calls it in the thread that
  # uses the adaptor. ReadAdaptor#apply_declared needs a driver of the library.
  class CustomRestDriver
    # The driver is an object with the method +call+, or the block. The secrets are the resolver
    # for ReadAdaptor#write_secret, as in RestDriver. Raises LoadError if the gem has no native
    # module for this Ruby.
    def initialize(sender = nil, secrets: nil, verifies_tls: false, &block)
      raise ArgumentError, "give an object with the method call, or a block" if sender.nil? == block.nil?

      DriverClient.load_native
      @sender = sender || block
      @secrets = secrets
      @verifies_tls = verifies_tls ? true : false
    end

    # See Client#adaptor.
    def adaptor(client, authority:)
      ReadAdaptor.new(DriverClient.new(client, @sender, @verifies_tls), DriverClient::CONFIGURATION,
                      authority: authority, secrets: @secrets)
    end

    # See RestClient#[].
    def route(client, template, parameters)
      RestRoute.new(DriverClient.new(client, @sender, @verifies_tls), DriverClient::CONFIGURATION, template, parameters)
    end

    # The sender and whether it verifies the device, for Profile.rest.
    def profile_sender # :nodoc:
      [@sender, @verifies_tls]
    end

    # Omits the sender and the resolver.
    def inspect
      "#<#{self.class}>"
    end
  end

  # A Client that runs the operations on a device over a sender, in this process.
  class DriverClient < SimpleDelegator # :nodoc:
    CONFIGURATION = { kind: "rest" }.freeze

    # The folder has the version of the Ruby interface for extensions.
    def self.load_native
      require_relative "../native/#{RbConfig::CONFIG.fetch('ruby_version')}/bigip_native"
    rescue LoadError => error
      raise LoadError, "a CustomRestDriver needs the native module of bigip-control for Ruby " \
                       "#{RUBY_VERSION} on #{RUBY_PLATFORM}. See docs/build-bindings.md (#{error.message})"
    end

    def initialize(client, sender, verifies_tls)
      super(client)
      @sender = sender
      @verifies_tls = verifies_tls
    end

    def invoke(operation, input)
      return super unless input.is_a?(Hash) && input.key?(:driver)

      fields = input.reject { |name, _| name == :driver }
      reply, cause = Native.invoke(Envelope.request(operation, fields), method(:exchange), @verifies_tls)
      begin
        Envelope.result(reply)
      rescue BindingError, SecretError, DeclaredApplyError => error
        raise error, cause: cause
      end
    end

    # Omits the sender.
    def inspect
      "#<#{self.class}>"
    end

    private

    def exchange(method, target, headers, body)
      status, headers, body = @sender.call(RestRequest.new(method, target, headers, body))
      pairs = headers.to_a.flat_map do |name, values|
        Array(values).map { |value| [name.to_s, value.to_s] }
      end
      [Integer(status), pairs, body.to_s]
    end
  end
  private_constant :DriverClient
end
