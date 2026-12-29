// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The links between the objects of a view, over fixtures/tls-path/backup.ucs. Run it with -ea and
// -Xcheck:jni, and give it the path of the archive.

import java.nio.file.Path;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.errors.NotLoadedException;
import io.github.bitwisecook.bigip.errors.UnsupportedException;
import io.github.bitwisecook.bigip.model.Address;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.model.MonitorRule;
import io.github.bitwisecook.bigip.model.Network;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.PoolEdit;
import io.github.bitwisecook.bigip.model.ltm.PoolMember;
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.model.ltm.VirtualEdit;
import io.github.bitwisecook.bigip.model.sys.FileSslCert;
import io.github.bitwisecook.bigip.model.sys.FileSslKey;
import io.github.bitwisecook.bigip.transport.Connection;

public class LinksTest {
    record Pair(FileSslCert certificate, FileSslKey key) {}

    static Path archive;

    public static void main(String[] args) {
        archive = Path.of(args[0]);
        var shop = load(LoadOptions.of(Virtual.class)
            .follow("profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"));
        aVirtualServerLeadsToItsCertificateAndKey(shop);
        aKeyWithAPassphraseIsAnError(shop);
        aCertificateKnowsItsUsers(shop);
        aPartKnowsItsObject(shop);
        aMissingObjectIsNotFound(shop);
        aFieldThatIsNotSetIsEmpty(shop);
        aLinkShowsWhyItLeadsNowhere();
        anArchiveHasNoAccountAndNoIdentity();
        valuesHaveTheSyntaxOfTheDevice();
        anEditTakesTypedValues();
        System.out.println("links: ok");
    }

    static <T extends Throwable> T expect(Class<T> type, Runnable call) {
        try {
            call.run();
        } catch (Throwable thrown) {
            if (type.isInstance(thrown)) return type.cast(thrown);
            throw new AssertionError("Expected " + type.getSimpleName() + ", got " + thrown, thrown);
        }
        throw new AssertionError("Expected " + type.getSimpleName());
    }

    static Adaptor open() {
        return Adaptor.open(Map.of("backup",
            new ArchiveDriver(Connection.file(archive)).withFormat(ArchiveFormat.UCS)));
    }

    static View load(LoadOptions options) {
        try (var adaptor = open()) {
            return adaptor.device("backup").load(options);
        }
    }

    static List<Pair> pairs(Virtual server) {
        var found = new ArrayList<Pair>();
        for (var profile : server.profiles().ofType(ProfileClientSsl.class)) {
            for (var entry : profile.certKeyChain().values()) {
                found.add(new Pair(entry.cert().orElseThrow(), entry.key().orElseThrow()));
            }
        }
        return found;
    }

    static void aVirtualServerLeadsToItsCertificateAndKey(View view) {
        record Case(String name, String serial, boolean match) {}
        for (var want : List.of(new Case("/Shop/checkout", "4A0FC301", true), new Case("/Shop/mismatch", "9B21", false))) {
            var pairs = pairs(view.get(Virtual.class, want.name));
            assert pairs.size() == 1 : pairs;
            var certificate = pairs.get(0).certificate;
            assert certificate.serialNumber().orElseThrow().equals(want.serial) : certificate.serialNumber();
            assert certificate.matches(pairs.get(0).key) == want.match : want.name;
            assert certificate.notAfter().orElseThrow().isAfter(Instant.now());
        }
    }

    static void aKeyWithAPassphraseIsAnError(View view) {
        var pair = pairs(view.get(Virtual.class, "/Shop/locked")).get(0);
        var error = expect(BigipException.class, () -> pair.certificate.matches(pair.key));
        assert error.code().equals("bigip.view.not-readable") : error;
    }

    static void aCertificateKnowsItsUsers(View view) {
        var certificate = pairs(view.get(Virtual.class, "/Shop/checkout")).get(0).certificate;
        var users = certificate.usedBy().users();
        assert !users.isEmpty();
        for (var user : users) {
            assert user.field().equals("cert") : user;
            assert user.owner() instanceof ProfileClientSsl : user.owner();
        }
    }

    static void aPartKnowsItsObject(View view) {
        var server = view.get(Virtual.class, "/Shop/checkout");
        assert view.all(Virtual.class).size() == 3 && view.all(Virtual.class).contains(server);
        assert view.object(server.ref()).equals(server);
        var profile = server.profiles().ofType(ProfileClientSsl.class).get(0);
        for (var entry : profile.certKeyChain().values()) {
            assert entry.parent().orElseThrow().equals(profile);
            assert view.object(entry.ref()).equals(entry);
        }
        // The profiles with their settings, and the same profiles as objects.
        assert server.profilesEntries().size() == server.profiles().size();
    }

    static void aMissingObjectIsNotFound(View view) {
        var error = expect(NotFoundException.class, () -> view.get(Virtual.class, "/Shop/nothing"));
        assert error.target().orElseThrow().contains("/Shop/nothing") : error.target();
        assert view.find(Virtual.class, "/Shop/nothing").isEmpty();
        // An archive gives every object, so it also shows that there is no pool.
        assert view.all(Pool.class).isEmpty() && view.find(Pool.class, "/Shop/web").isEmpty();
        var part = expect(BigipException.class, () -> view.all(PoolMember.class));
        assert part.code().equals("bigip.view.part") : part;
    }

    static void aFieldThatIsNotSetIsEmpty(View view) {
        var server = view.get(Virtual.class, "/Shop/checkout");
        assert server.description().isEmpty() && server.defaultPool().isEmpty() && server.defaultPoolLink().isEmpty();
        assert server.destination().orElseThrow().port().orElseThrow().number() == 443 : server.destination();
    }

    static void aLinkShowsWhyItLeadsNowhere() {
        var server = load(LoadOptions.of(Virtual.class)).get(Virtual.class, "/Shop/checkout");
        var profiles = server.profiles();
        assert !profiles.isEmpty() && profiles.names().size() == profiles.links().size();
        var link = profiles.links().get(0);
        assert !link.isLoaded() && link.name().startsWith("/") : link;
        assert link.toString().endsWith("(not-loaded)") : link;
        expect(NotLoadedException.class, () -> profiles.get(0));
        assert profiles.toString().contains(link.name());
    }

    static void anArchiveHasNoAccountAndNoIdentity() {
        try (var adaptor = open()) {
            var device = adaptor.device("backup");
            assert device.access().isEmpty();
            expect(UnsupportedException.class, device::identity);
        }
    }

    static void valuesHaveTheSyntaxOfTheDevice() {
        for (var text : List.of("10.0.0.1:443", "/Common/10.0.0.1%5:443", "2001:db8::1.443", "::.0", "::1", "1::",
                "2001:db8:0:1:0:0:0:1%2.80", "/Common/web.example.test:443")) {
            var endpoint = Endpoint.parse(text);
            assert Endpoint.parse(endpoint.toString()).equals(endpoint) : text + " " + endpoint;
        }
        assert Endpoint.parse("2001:db8:0:0:0:0:0:1.443").toString().equals("2001:db8::1.443");
        for (var text : List.of("10.0.0.1", "10.0.0.1%5", "2001:db8::1", "::", "::1%7")) {
            assert Address.parse(text).toString().equals(text) : text + " " + Address.parse(text);
        }
        assert Address.parse("any%5").toString().equals("0.0.0.0%5");
        assert Address.parse("any6").toString().equals("::");
        expect(IllegalArgumentException.class, () -> Address.parse("10.0.0.1:80"));
        assert Network.parse("10.1.2.3%5/8").contains(Address.parse("10.200.0.1").address());
        assert !Network.parse("10.0.0.0/9").contains(Address.parse("10.200.0.1").address());
        assert !Network.parse("10.0.0.0/8").contains(Address.parse("::1").address());
        for (var text : List.of("10.0.0.1", "10.0.0.1/32", "10.1.2.3%5/8", "::1%2", "any", "any6%2", "::/0")) {
            assert Network.parse(text).toString().equals(text) : text;
        }
        assert !Network.parse("10.0.0.1").equals(Network.parse("10.0.0.1/32"));
        assert Network.parse("any").prefix() == 0 && Network.parse("::1").prefix() == 128;
        expect(IllegalArgumentException.class, () -> Network.parse("10.0.0.0/33"));
    }

    static void anEditTakesTypedValues() {
        var pool = Ref.to(Pool.class, "/Shop/web");
        assert pool.equals(Ref.to(Pool.class, "/Shop/web")) && pool.ref().equals(new Key("ltm/pool", "/Shop/web"));
        assert MonitorRule.atLeast(1, pool, pool).minimum().getAsInt() == 1;
        assert MonitorRule.all(pool).minimum().isEmpty() && MonitorRule.inherited().isInherited();
        try (var adaptor = open(); var tx = adaptor.device("backup").transaction()) {
            var edit = new PoolEdit(tx, pool);
            assert edit.setLoadBalancingMode("round-robin").setMonitor(MonitorRule.inherited()) == edit;
            edit.members().get("web1:80").setRatio(3);
            edit.members().remove("web2:80");
            new VirtualEdit(tx, Ref.to(Virtual.class, "/Shop/checkout")).setDefaultPool(pool)
                .setDestination(Endpoint.parse("/Shop/192.0.2.1:443")).setSource(Network.parse("10.0.0.0/8"));
        }
    }
}
