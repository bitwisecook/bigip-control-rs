// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Path;
import java.util.List;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.driver.Tmsh;
import io.github.bitwisecook.bigip.driver.Tmsh.Command;
import io.github.bitwisecook.bigip.driver.Tmsh.Mode;
import io.github.bitwisecook.bigip.driver.Tmsh.Query;
import io.github.bitwisecook.bigip.driver.Tmsh.Verb;
import io.github.bitwisecook.bigip.driver.TmshWriter;

/** Reads the description of a pool through tmsh, and changes it. */
public class BigipTmshChange {
    private static final String HOST = required("BIGIP_HOST");
    private static final String USERNAME = required("BIGIP_USERNAME");
    private static final String PASSWORD = required("BIGIP_PASSWORD");
    private static final boolean REST = "rest".equals(System.getenv("BIGIP_TMSH_TRANSPORT"));
    private static final int PORT = Integer.parseInt(REST
        ? System.getenv().getOrDefault("BIGIP_REST_PORT", "443") : System.getenv().getOrDefault("BIGIP_SSH_PORT", "22"));
    private static final boolean VERIFY =
        !(HOST.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));

    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    private static ReadSession openSession() throws IOException {
        return REST ? ReadSession.openTmshOverRest(HOST, USERNAME, PASSWORD, PORT, VERIFY)
            : ReadSession.openSsh(HOST, USERNAME, PASSWORD, Path.of(required("BIGIP_KNOWN_HOSTS")), PORT);
    }

    private static TmshWriter openWriter() throws IOException {
        return REST ? TmshWriter.openRest(HOST, USERNAME, PASSWORD, PORT, VERIFY)
            : TmshWriter.openSsh(HOST, USERNAME, PASSWORD, Path.of(required("BIGIP_KNOWN_HOSTS")), PORT);
    }

    private static void print(String pool, Tmsh.Output output) {
        for (var entry : output.entries().orElseThrow()) {
            for (var setting : entry.settings()) {
                if (setting.name().equals("description")) System.out.println(pool + " has description " + setting.value());
            }
        }
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 2) {
            System.err.println("usage: BigipTmshChange POOL DESCRIPTION");
            System.exit(2);
        }
        var query = Query.list("ltm pool").named(args[0]);
        try (var session = openSession()) {
            print(args[0], session.tmsh(query));
        }
        var change = Command.of(Verb.MODIFY, "ltm pool").named(args[0]).arguments("description", args[1]);
        try (var writer = openWriter()) {
            writer.transaction(List.of(change), Mode.VALIDATE); // the device finds the errors, and changes nothing
            writer.run(change);
            print(args[0], writer.read(query));
        } catch (Tmsh.ChangeException error) {
            System.err.println(error.delivery().name().toLowerCase(Locale.ROOT) + ": " + error.getMessage());
            System.exit(1);
        }
    }
}
