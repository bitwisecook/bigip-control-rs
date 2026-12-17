# SPDX-License-Identifier: MIT

# Reads a pool and writes a secret through a driver that uses the HTTP client of Ruby.

require "bigip"
require "net/http"

# A driver for one device. The client does not follow a redirect.
class NetHttpDriver
  def initialize(host:, port:, username:, password:, verify_tls: true)
    @http = Net::HTTP.new(host, port)
    @http.use_ssl = true
    @http.verify_mode = verify_tls ? OpenSSL::SSL::VERIFY_PEER : OpenSSL::SSL::VERIFY_NONE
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

abort "usage: driver.rb POOL HTTP_MONITOR SECRET" unless ARGV.size == 3

pool, monitor, secret = ARGV
host = ENV.fetch("BIGIP_HOST")
http = NetHttpDriver.new(
  host: host, port: Integer(ENV.fetch("BIGIP_REST_PORT", "443"), 10),
  username: ENV.fetch("BIGIP_USERNAME"), password: ENV.fetch("BIGIP_PASSWORD"),
  verify_tls: !(host == "127.0.0.1" && ENV["BIGIP_REST_TEST_INSECURE"] == "1")
)
# The secret checkout-probe is in SHOP_CHECKOUT_PROBE. NetHttpDriver verifies the certificate,
# except for a test fixture on this host.
driver = BigIP::CustomRestDriver.new(http, secrets: BigIP::EnvSecretResolver.new(prefix: "SHOP_"),
                                           verifies_tls: true)
adaptor = BigIP::Client.new.adaptor(driver: driver, authority: "site")
begin
  puts "#{pool} has #{adaptor.pool(pool).members.size} members"
  state = adaptor.write_secret("ltm monitor http", monitor, "password", BigIP::SecretToken.new(secret))
  puts "password of ltm monitor http #{monitor}: #{state}"
rescue BigIP::SecretError => error
  abort "#{error.reason}: #{error.message}"
rescue BigIP::BindingError => error
  abort "#{error.code}: #{error.message}"
end
