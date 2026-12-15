// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Path;
import org.tcllsp.bigip.Archive;
import org.tcllsp.bigip.ReadSession;

final class TmshTest {
    public static void main(String[] args) throws IOException {
        var path = args[0];
        var session = ReadSession.openSsh(System.getenv("BIGIP_HOST"), System.getenv("BIGIP_USERNAME"),
            System.getenv("BIGIP_PASSWORD"), Path.of(System.getenv("BIGIP_KNOWN_HOSTS")),
            Integer.parseInt(System.getenv("BIGIP_SSH_PORT")));
        ReadSession.Observation known;
        try (session) {
            known = session.observe(Archive.Kind.VIRTUAL_SERVER, path, "destination");
            var unknown = session.observe(Archive.Kind.VIRTUAL_SERVER, path, "unsupported_field");
            if (known.state() != ReadSession.State.PRESENT || known.revision().isEmpty() ||
                unknown.state() != ReadSession.State.UNKNOWN || unknown.value().isPresent() ||
                unknown.revision().isPresent()) {
                throw new AssertionError("incorrect SSH observation state");
            }
        }
        session.close();
        var destination = known.value().orElseThrow().field("destination").text();
        if (!destination.contains("2001:db8::10")) {
            throw new AssertionError("projection did not survive session close");
        }
        try {
            session.observe(Archive.Kind.VIRTUAL_SERVER, path, "destination");
            throw new AssertionError("secondary read after close");
        } catch (IllegalStateException expected) {
            // Expected from the closed session.
        }
        BigipTmsh.main(args);
    }
}
