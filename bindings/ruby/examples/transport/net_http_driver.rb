# SPDX-License-Identifier: MIT

require "net/http"

# An HTTP client for one device, for BigIP::Connection.exchange. The other examples use it.
#
# The library gives each request to the method call, and gets the status, the headers and the body.
class NetHttpDriver
  def initialize(host:, port:, username:, password:, ca_file: nil)
    # Verify the certificate of the device. The file has the certificate authority of your company.
    @http = Net::HTTP.new(host, port)
    @http.use_ssl = true
    @http.verify_mode = OpenSSL::SSL::VERIFY_PEER
    @http.ca_file = ca_file if ca_file
    @http.open_timeout = @http.read_timeout = @http.write_timeout = 30
    # Send each request one time. The library decides if a second try is safe.
    @http.max_retries = 0
    # This client adds the password to each request, so the library does not get it.
    @authorization = "Basic #{["#{username}:#{password}"].pack('m0')}"
  end

  def call(request)
    headers = request.headers.merge("Authorization" => @authorization, "User-Agent" => "shop-release/1")
    message = Net::HTTPGenericRequest.new(request.method, !request.body.nil?, true, request.target, headers)
    # Do not follow a redirect, and do not write the body to a log. It can have a secret.
    answer = @http.request(message, request.body)
    [answer.code, answer.to_hash, answer.body]
  end

  # Does not show the credentials.
  def inspect
    "#<#{self.class} #{@http.address}:#{@http.port}>"
  end
end
