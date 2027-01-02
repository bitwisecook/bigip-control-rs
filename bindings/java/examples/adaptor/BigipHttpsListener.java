// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.Transaction;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.PoolEdit;
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSsl;
import io.github.bitwisecook.bigip.model.ltm.ProfileClientSslEdit;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import java.util.List;
import java.util.Map;

/**
 * Creates an HTTPS virtual server, changes it and removes it. The program uses a simulated device, so
 * it needs no address and no password. It changes only the objects that it creates.
 */
public final class BigipHttpsListener {
    private static final String SERVER = "/Common/192.0.2.21:8080";
    private static final Ref<Pool> POOL = Ref.to(Pool.class, "/Common/shop");
    private static final Ref<ProfileClientSsl> TLS = Ref.to(ProfileClientSsl.class, "/Common/shop-tls");
    private static final Ref<Virtual> LISTENER = Ref.to(Virtual.class, "/Common/shop-https");

    private static void commit(Transaction tx) {
        if (!tx.commit().committed()) throw new IllegalStateException("The device did not commit the change");
    }

    private static void create(Device device) {
        // Put all the objects in one transaction. The device creates all of them, or none.
        try (var tx = device.transaction("shop-create")) {
            // The pool sends the traffic to one web server.
            tx.add(POOL, Map.of("load-balancing-mode", Value.of("round-robin")));
            tx.add(POOL.ref().part("ltm/pool/members", SERVER),
                Map.of("address", Value.of("192.0.2.21"), "ratio", Value.of(1)));

            // The client SSL profile has the site name that a browser asks for.
            // It uses the certificate and key of its parent profile, which each device has.
            tx.add(TLS, Map.of("server-name", Value.of("shop.example.test")));

            // The virtual server receives the HTTPS traffic and sends it to the pool.
            tx.add(LISTENER, Map.of(
                "destination", Value.of("/Common/192.0.2.10:443"),
                "ip-protocol", Value.of("tcp"),
                "default-pool", Value.of(POOL.ref().name())));
            // The profile is for the connections from the clients.
            tx.add(LISTENER.ref().part("ltm/virtual/profiles", TLS.ref().name()),
                Map.of("context", Value.of("clientside")));

            // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
            tx.load();
            var preview = tx.preview();
            if (!preview.ready()) throw new IllegalStateException("Not ready: " + preview.blockerCodes());
            // Write the change.
            commit(tx);
        }
    }

    private static void show(Device device) {
        // Read the virtual server again, and follow its link to the pool.
        var view = device.load(LoadOptions.keys(LISTENER.ref()).follow("default-pool"));
        var listener = view.get(Virtual.class, LISTENER.ref().name());
        // Read the client SSL profile.
        var tls = device.load(LoadOptions.keys(TLS.ref())).get(ProfileClientSsl.class, TLS.ref().name());
        // Each line has the address, the site name, and the web server with its ratio.
        listener.defaultPool().orElseThrow().members().forEach((name, member) ->
            System.out.println(listener.destination().orElseThrow() + " " + tls.serverName().orElseThrow()
                + " -> " + name + " ratio " + member.ratio().orElseThrow()));
    }

    private static void change(Device device) {
        // Change the site name of the profile and the ratio of the member, in one transaction.
        try (var tx = device.transaction("shop-change")) {
            new ProfileClientSslEdit(tx, TLS).setServerName("store.example.test");
            new PoolEdit(tx, POOL).members().get(SERVER).setRatio(3);
            commit(tx);
        }
    }

    private static void remove(Device device) {
        // Delete the virtual server first, because it uses the profile and the pool.
        try (var tx = device.transaction("shop-remove")) {
            tx.delete(LISTENER);
            tx.delete(TLS);
            tx.delete(POOL);
            commit(tx);
        }
    }

    public static void main(String[] args) {
        // The simulated device has one pool, which belongs to another application.
        try (var simulator = FixtureDevice.pool("/Common/other", Map.of("/Common/web9:80", 1L));
             var adaptor = Adaptor.open(Map.of("edge", new RestDriver(Connection.fixture(simulator))))) {
            var device = adaptor.device("edge");
            create(device);
            show(device);
            change(device);
            show(device);
            remove(device);
            // Read the names again. Only the pool of the other application stays.
            var left = new StringBuilder("After the removal:");
            for (var kind : List.of("ltm/virtual", "ltm/pool")) {
                device.names(kind).forEach(key -> left.append(' ').append(key.name()));
            }
            System.out.println(left);
        }
    }
}
