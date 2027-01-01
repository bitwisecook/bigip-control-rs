// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed documents of the engines. Run it with -ea and -Xcheck:jni, and give it the path of the
// folder fixtures.

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Instant;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.document.Block;
import io.github.bitwisecook.bigip.document.DeviceLink;
import io.github.bitwisecook.bigip.document.Document;
import io.github.bitwisecook.bigip.document.Finding;
import io.github.bitwisecook.bigip.document.Reference;
import io.github.bitwisecook.bigip.document.UnknownBlock;
import io.github.bitwisecook.bigip.document.as3.Adc;
import io.github.bitwisecook.bigip.document.as3.Application;
import io.github.bitwisecook.bigip.document.as3.As3Documents;
import io.github.bitwisecook.bigip.document.as3.Monitor;
import io.github.bitwisecook.bigip.document.as3.MonitorHttp;
import io.github.bitwisecook.bigip.document.as3.MonitorTcp;
import io.github.bitwisecook.bigip.document.as3.Pool;
import io.github.bitwisecook.bigip.document.as3.ServiceHttps;
import io.github.bitwisecook.bigip.document.as3.Tenant;
import io.github.bitwisecook.bigip.document.as3.TlsServer;
import io.github.bitwisecook.bigip.document.declarativeapi.DeclarativeApiDocuments;
import io.github.bitwisecook.bigip.document.fast.FastDocuments;
import io.github.bitwisecook.bigip.document.iapps.IappsDocuments;
import io.github.bitwisecook.bigip.document.iapps.Service;
import io.github.bitwisecook.bigip.document.iappslx.IappsLxDocuments;
import io.github.bitwisecook.bigip.document.onboarding.Device;
import io.github.bitwisecook.bigip.document.onboarding.OnboardingDocuments;
import io.github.bitwisecook.bigip.document.onboarding.SelfIp;
import io.github.bitwisecook.bigip.document.onboarding.Vlan;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.NotLoadedException;
import io.github.bitwisecook.bigip.model.NumberOrWord;
import io.github.bitwisecook.bigip.model.ValueOrText;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.transport.Connection;

public class DocumentsTest {
    static Path fixtures;

    static String fixture(String name) throws IOException {
        return Files.readString(fixtures.resolve("documents").resolve(name));
    }

    static void same(Object found, Object want) {
        if (!found.equals(want)) throw new AssertionError(found + " is not " + want);
    }

    static <E extends Exception> E refused(Class<E> type, Runnable call) {
        try {
            call.run();
        } catch (Exception error) {
            if (type.isInstance(error)) return type.cast(error);
            throw new AssertionError("not " + type.getSimpleName(), error);
        }
        throw new AssertionError("no " + type.getSimpleName());
    }

    static void aServiceLeadsToItsCertificateAndKey(Document<Adc> as3) {
        assert as3.findings().stream().noneMatch(one -> one.level() == Finding.Level.ERROR) : as3.findings();
        var service = as3.all(ServiceHttps.class).getFirst();
        var entry = ((TlsServer) service.serverTLS().orElseThrow()).certificates().getFirst();
        var certificate = entry.certificate().block();
        same(certificate.privateKey().orElseThrow(), "fixture-hush-key");
        var user = certificate.node().usedBy().getFirst();
        same(user.path(), "/shop/web/tls/certificates/0/certificate");
        assert user.object() == entry;
    }

    static void aLinkGivesTheObjectAndItsPlace(Document<Adc> as3) {
        var web = as3.root().objects().of(Tenant.class).get("shop").objects().of(Application.class).get("web");
        var pool = as3.all(ServiceHttps.class).getFirst().pool().orElseThrow().block();
        assert pool == web.objects().of(Pool.class).get("pool");
        assert as3.at("/shop/web/pool").orElseThrow() == pool;
        assert as3.at("/shop/web/none").isEmpty();
        var health = as3.all(Monitor.class).getFirst();
        assert health.node().parent().orElseThrow() == web;
        same(health.node().name(), "health");
        same(health.node().path(), "/shop/web/health");
        var monitors = pool.monitors().orElseThrow();
        same(monitors.size(), 2);
    }

    static void eachValueHasItsType(Document<Adc> as3) {
        var service = as3.all(ServiceHttps.class).getFirst();
        same(service.virtualPort(), 443L);
        var pool = service.pool().orElseThrow().block();
        same(pool.loadBalancingMode(), ValueOrText.of(Pool.LoadBalancingMode.LEAST_CONNECTIONS_MEMBER));
        same(pool.minimumMembersActive(), 1L);
        same(pool.label(), Optional.empty());
        assert pool.node().isGiven("loadBalancingMode") && !pool.node().isGiven("minimumMembersActive");
        same(as3.root().controls().orElseThrow().archiveTimestamp().orElseThrow(),
            Instant.parse("2026-12-24T18:30:00Z"));
    }

    static void aLinkToTheDeviceFindsItsObjectInAView(Document<Adc> as3) {
        var link = (DeviceLink) as3.all(ServiceHttps.class).getFirst().profileHTTP();
        same(link, new DeviceLink("/Common/http", "ltm/profile/http"));
        var driver = new ArchiveDriver(Connection.file(fixtures.resolve("checkout.scf"))).withFormat(ArchiveFormat.SCF);
        try (var adaptor = Adaptor.open(Map.of("east-a", driver))) {
            var kind = io.github.bitwisecook.bigip.model.ltm.Pool.class;
            var view = adaptor.device("east-a").load(LoadOptions.of(kind));
            var pool = view.all(kind).getFirst();
            same(new DeviceLink(pool.name(), "ltm/pool").find(view), pool);
            refused(NotLoadedException.class, () -> link.find(view));
            refused(NotLoadedException.class, () -> new DeviceLink("/Common/none").find(view));
        }
    }

    static void parseTakesTheClassOfOneBlock() {
        var monitor = "{\"class\": \"Monitor\", \"monitorType\": \"http\"}";
        assert As3Documents.parse(monitor, MonitorHttp.class).root() != null;
        assert As3Documents.parse(monitor, Monitor.class).root() instanceof MonitorHttp;
        refused(BigipException.class, () -> As3Documents.parse(monitor, MonitorTcp.class));
        refused(IllegalArgumentException.class, () -> As3Documents.parse(monitor, Vlan.class));
    }

    static void aBlockGivesItsNativeObject() throws IOException {
        var own = OnboardingDocuments.parse(fixture("do.json")).all(SelfIp.class).getFirst();
        same(own.object().name(), "/Common/internal-self");
        var vlan = (Vlan) own.vlan().block();
        same(own.object().vlan().orElseThrow(), vlan.object());
        same(vlan.object().tag().orElseThrow(), NumberOrWord.of(4094));
        var part = OnboardingDocuments.parse(fixture("do.json"), Device.class).all(Vlan.class).getFirst();
        refused(BigipException.class, part::object);
    }

    static void aFaultIsAnErrorAtTheRead() throws IOException {
        var document = OnboardingDocuments.parse(fixture("do-faults.json"));
        same(document.findings().stream().filter(one -> one.level() == Finding.Level.ERROR).count(), 2L);
        var wrong = (Vlan) document.at("/Common/wrong-type").orElseThrow();
        same(refused(BigipException.class, wrong::tag).code(), "bigip.document.type");
        var lost = (SelfIp) document.at("/Common/no-vlan").orElseThrow();
        same(refused(BigipException.class, lost::vlan).code(), "bigip.document.missing");
        assert document.at("/Common/later-class").orElseThrow() instanceof UnknownBlock;
    }

    static void noTextForAPersonShowsASecret() throws IOException {
        for (var name : List.of("do.json", "do-faults.json")) {
            var document = OnboardingDocuments.parse(fixture(name));
            var shown = document + " " + document.findings() + " " + document.all(Block.class);
            assert !shown.contains("hush") : name;
        }
        var fault = refused(BigipException.class, () -> As3Documents.parse("{\"passphrase\": \"hush"));
        assert !fault.toString().contains("hush") && fault.getCause() == null;
    }

    static void theResourcesOfTheDeclarativeApiAreNativeObjects() throws IOException {
        var resources = DeclarativeApiDocuments.parse(fixture("declared.json")).root().resources();
        var server = (Virtual) resources.get(0).object();
        same(server.defaultPool().orElseThrow(), resources.get(2).object());
        same(refused(BigipException.class, () -> resources.get(1).object()).code(), "bigip.declared.kind");
    }

    static void eachEngineBuildsItsClasses() {
        assert FastDocuments.parse("{\"name\": \"mine/other\", \"parameters\": {\"size\": 5}}").root() != null;
        var iapp = (Service) IappsDocuments.parse("{\"name\": \"shop\", \"template\": \"/Common/f5.http\"}").root();
        var template = (Reference.Device<?>) iapp.template();
        same(template.link().kinds(), List.of("sys/application/template"));
        assert IappsLxDocuments.parse("{\"name\": \"shop\"}").root() != null;
    }

    public static void main(String[] args) throws IOException {
        fixtures = Path.of(args[0]);
        var as3 = As3Documents.parse(fixture("as3.json"), Adc.class);
        aServiceLeadsToItsCertificateAndKey(as3);
        aLinkGivesTheObjectAndItsPlace(as3);
        eachValueHasItsType(as3);
        aLinkToTheDeviceFindsItsObjectInAView(as3);
        parseTakesTheClassOfOneBlock();
        aBlockGivesItsNativeObject();
        aFaultIsAnErrorAtTheRead();
        noTextForAPersonShowsASecret();
        theResourcesOfTheDeclarativeApiAreNativeObjects();
        eachEngineBuildsItsClasses();
        System.out.println("documents: ok");
    }
}
