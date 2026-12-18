# Sends WAF requests to the local config server, and writes one reply for
# each request. The requests are JSON lines on the standard input. The script
# stops at the first request that fails, so the replies show how far it went.
use strict;
use warnings;
use JSON::PP;
use MIME::Base64;
use URI;
use F5::ASMConfig::EasyClient;

my $user = $ARGV[0];
my $json = JSON::PP->new->canonical;
# A session sees one partition, `Common` unless it says otherwise. Only an
# administrator has a shell, and the web server shows an administrator
# every partition, so the session does too.
my $client = F5::ASMConfig::EasyClient->new(username => $user, partition => '[All]');
binmode STDOUT;
$| = 1;
while (my $line = <STDIN>) {
    chomp $line;
    next unless length $line;
    my $request = $json->decode($line);
    # The service takes the query apart from the path, decoded.
    my $uri = URI->new("http://localhost" . $request->{path});
    my %parameters = $uri->query_form;
    my %fields = (
        rest_method     => $request->{method},
        rest_path       => $uri->path,
        rest_parameters => \%parameters,
    );
    $fields{rest_body} = $request->{body} if defined $request->{body};
    for my $option (@{ $request->{options} || [] }) {
        $fields{ $option->[0] } = $option->[1];
    }
    my $reply = eval {
        $client->rest_request(
            $client->{session},
            F5::ASMConfig::CallFlags->new({}),
            F5::ASMConfig::RestRequest->new(\%fields),
        );
    };
    my $error = $@;
    # The service refuses a request with an error that has a REST status:
    # that is a reply, as the web server gives it.
    if (!$reply && ref $error && eval { $error->{rest_code} }) {
        my $body = $json->encode({
            code    => 0 + $error->{rest_code},
            message => "" . ($error->{error_message} // ""),
        });
        print $json->encode({
            status => 0 + $error->{rest_code},
            body   => encode_base64($body, ""),
        }), "\n";
        next;
    }
    if (!$reply) {
        $error = ref $error ? ($error->{error_message} // ref $error) : ($error || "no reply");
        $error =~ s/\s+/ /g;
        print $json->encode({ error => substr($error, 0, 512) }), "\n";
        last;
    }
    my $body = defined $reply->{response_body} ? $reply->{response_body} : "";
    print $json->encode({
        status => 0 + ($reply->{response_code} || 200),
        body   => encode_base64($body, ""),
    }), "\n";
}
