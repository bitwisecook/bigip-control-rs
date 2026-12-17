# Sends WAF requests to the local config server, and writes one reply for
# each request. The requests are JSON lines on the standard input. The script
# stops at the first request that fails, so the replies show how far it went.
use strict;
use warnings;
use JSON::PP;
use MIME::Base64;
use F5::ASMConfig::EasyClient;

my $user = $ARGV[0];
my $json = JSON::PP->new->canonical;
my $client = F5::ASMConfig::EasyClient->new(username => $user);
binmode STDOUT;
$| = 1;
while (my $line = <STDIN>) {
    chomp $line;
    next unless length $line;
    my $request = $json->decode($line);
    my %fields = (rest_method => $request->{method}, rest_path => $request->{path});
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
    if (!$reply) {
        my $error = $@ || "no reply";
        $error =~ s/\s+/ /g;
        print $json->encode({ error => substr($error, 0, 512) }), "\n";
        last;
    }
    my $body = defined $reply->{response_body} ? $reply->{response_body} : "";
    print $json->encode({
        status => 0 + ($reply->{response_code} || 0),
        body   => encode_base64($body, ""),
    }), "\n";
}
