// SPDX-License-Identifier: MIT

import java.io.IOException;
import io.github.bitwisecook.bigip.adaptor.Archive;
import io.github.bitwisecook.bigip.adaptor.ReadSession;

final class TmshTest {
    public static void main(String[] args) throws IOException {
        var path = args[0];
        var session = BigipTmsh.openSession();
        ReadSession.Observation known;
        try (session) {
            known = session.observe(Archive.Kind.VIRTUAL_SERVER, path, "destination");
            var unknown = session.observe(Archive.Kind.VIRTUAL_SERVER, path, "unsupported_field");
            if (known.state() != ReadSession.State.PRESENT || known.revision().isEmpty() ||
                unknown.state() != ReadSession.State.UNKNOWN || unknown.value().isPresent() ||
                unknown.revision().isPresent()) {
                throw new AssertionError("incorrect tmsh observation state");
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
            // A closed session must refuse the read.
        }
        BigipTmsh.main(args);
    }
}
