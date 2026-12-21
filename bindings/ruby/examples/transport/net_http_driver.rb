# SPDX-License-Identifier: MIT

require "net/http"

# A driver for one device. The client does not follow a redirect.
class NetHttpDriver
  def initialize(host:, port:, username:, password:, ca_file: nil)
    @http = Net::HTTP.new(host, port)
    @http.use_ssl = true
    @http.verify_mode = OpenSSL::SSL::VERIFY_PEER
    @http.ca_file = ca_file if ca_file
    @http.open_timeout = @http.read_timeout = @http.write_timeout = 30
    @http.max_retries = 0
    @authorization = "Basic #{["#{username}:#{password}"].pack('m0')}"
  end

  def call(request)
    headers = request.headers.merge("Authorization" => @authorization, "User-Agent" => "shop-release/1")
    message = Net::HTTPGenericRequest.new(request.method, !request.body.nil?, true, request.target, headers)
    answer = @http.request(message, request.body)
    [answer.code, answer.to_hash, answer.body]
  end

  # Does not show the credentials.
  def inspect
    "#<#{self.class} #{@http.address}:#{@http.port}>"
  end
end
