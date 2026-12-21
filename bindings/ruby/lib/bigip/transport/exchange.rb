# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

require "delegate"
require "json"
require "rbconfig"
require_relative "../error"
require_relative "rest"
require_relative "../driver/rest"

module BigIP
  # One iControl REST request for an Exchange.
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

  # An exchange that you write, with your own HTTP client. It sends one RestRequest and returns
  # the answer. Give it to Connection.exchange:
  #
  #   exchange = BigIP::Exchange.new(verifies_tls: true) do |request|
  #     answer = http.send_request(request.method, request.target, request.body, request.headers)
  #     [answer.code, answer.to_hash, answer.body]
  #   end
  #   connection = BigIP::Connection.exchange(exchange)
  #   adaptor = BigIP::Adaptor.open({ "east" => BigIP::RestDriver.new(connection) })
  #
  # Or make a subclass with the method +call+:
  #
  #   class SessionExchange < BigIP::Exchange
  #     def initialize(http)
  #       super(verifies_tls: true)
  #       @http = http
  #     end
  #
  #     def call(request)
  #       answer = @http.send_request(request.method, request.target, request.body, request.headers)
  #       [answer.code, answer.to_hash, answer.body]
  #     end
  #   end
  #
  # The library makes each RestRequest, and decodes and checks each answer. The exchange adds the
  # credentials, sends the request one time, and returns an Array with the status, the headers
  # and the body, for each status. The headers are a Hash or an Array of pairs, and a value can
  # be an Array.
  #
  # Give +verifies_tls: true+ if the exchange verifies the certificate of the appliance. The
  # library sends a secret only through an exchange that does, because another host could read
  # it.
  #
  # If the exchange raises an exception, the library reports that the result is not known. The
  # exception is the +cause+ of the error, and its text is not in its message.
  #
  # The exchange needs the native module of this gem. It runs in the Ruby thread
  # "bigip-callbacks" of the binding.
  class Exchange
    # The sender is an object with the method +call+, or the block. A subclass that has the
    # method +call+ gives neither. The secrets are the legacy connection resolver, as
    # in IControlRest. Raises LoadError if the gem has no native module for this Ruby.
    def initialize(sender = nil, secrets: nil, verifies_tls: false, &block)
      raise ArgumentError, "give an object with the method call, or a block, not both" if sender && block
      if sender.nil? && block.nil? && self.class.instance_method(:call).owner == Exchange
        raise ArgumentError, "give an object with the method call, or a block, or make a subclass with call"
      end

      DriverClient.load_native
      @sender = sender || block
      @secrets = secrets
      @verifies_tls = verifies_tls ? true : false
    end

    # Sends one RestRequest, and returns [status, headers, body].
    def call(request)
      @sender.call(request)
    end

    # True if the exchange verifies the certificate of the appliance.
    def verifies_tls?
      @verifies_tls
    end

    # See Client#adaptor.
    def adaptor(client, authority:)
      ReadAdaptor.new(DriverClient.new(client, self, @verifies_tls), DriverClient::CONFIGURATION,
                      authority: authority, secrets: @secrets)
    end

    # Binds the parameters of a catalogued REST route in template order.
    # Do not escape them. The driver opens no connection until a read.
    def route(client, template, *parameters)
      RestRoute.new(DriverClient.new(client, self, @verifies_tls), DriverClient::CONFIGURATION, template, parameters)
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
      raise LoadError, "an Exchange needs the native module of bigip-control for Ruby " \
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
