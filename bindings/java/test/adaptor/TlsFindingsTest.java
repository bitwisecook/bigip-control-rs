// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.SslProfileFinding;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.transport.Connection;

public class TlsFindingsTest {
    private static View load(String path) {
        var driver = new ArchiveDriver(Connection.file(Path.of(path)));
        try (var adaptor = Adaptor.open(Map.of("archive", List.of(driver)))) {
            return adaptor.device("archive").load(LoadOptions.kinds("sys/file/ssl-cert",
                "ltm/profile/client-ssl", "ltm/profile/server-ssl", "ltm/cipher/group", "ltm/cipher/rule"));
        }
    }

    public static void main(String[] args) {
        var certificates = load(args[0]).certificateFindings();
        assert certificates.certificates().size() == 4 && certificates.unread().isEmpty();
        var leaf = certificates.certificates().get(1);
        var issuer = certificates.certificates().get(2);
        assert leaf.path().equals("/Common/www.crt") && leaf.position() == 1;
        assert leaf.expires().seconds() == 1804895999L && leaf.expires().nanoseconds() == 0;
        assert leaf.subject().equals("CN=www.example.test,O=Example,C=AU");
        assert leaf.issuer().contains("Example Issuing CA");
        assert leaf.key().algorithm().equals("ec") && leaf.key().bits() == 256;
        assert leaf.key().curve().orElseThrow().equals("prime256v1");
        assert issuer.path().equals(leaf.path()) && issuer.position() == 2 && issuer.key().curve().isEmpty();

        var saved = load(args[1]);
        var files = saved.certificateFindings();
        assert files.certificates().isEmpty() && files.unread().size() == 3;
        assert files.unread().get(1).path().equals("/Common/www.crt") && !files.unread().get(1).reason().isEmpty();
        var profiles = saved.sslProfileFindings();
        assert profiles.size() == 5 && profiles.get(0).side() == SslProfileFinding.Side.CLIENTSIDE;
        assert profiles.get(0).ciphers().orElseThrow().equals(new SslProfileFinding.CipherSuites("ECDHE:!RC4"));
        var group = new SslProfileFinding.CipherGroup("/Common/pqc");
        assert profiles.get(1).ciphers().orElseThrow().equals(group);
        assert profiles.get(1).postQuantumGroups().orElseThrow().equals(List.of("X25519MLKEM768"));
        assert profiles.get(2).ciphers().orElseThrow().equals(group);
        assert profiles.get(2).postQuantumGroups().orElseThrow().isEmpty();
        assert profiles.get(3).ciphers().isEmpty() && profiles.get(3).postQuantumGroups().isEmpty();
        assert profiles.get(4).side() == SslProfileFinding.Side.SERVERSIDE;
        assert profiles.get(4).ciphers().orElseThrow().equals(new SslProfileFinding.CipherGroup("/Common/f5-default"));
        try {
            profiles.get(1).postQuantumGroups().orElseThrow().clear();
            throw new AssertionError("The profile group list was mutable");
        } catch (UnsupportedOperationException expected) { }
        try {
            new View("synthetic", Map.of(), List.of()).certificateFindings();
            throw new AssertionError("A view without a native load supplied findings");
        } catch (IllegalStateException expected) { }
        System.out.println("Java TLS findings verified");
    }
}
