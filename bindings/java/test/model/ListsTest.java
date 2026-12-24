// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold a list, and words that the catalogue does not have. Run it with -ea and
// -Xcheck:jni, and give it the path of fixtures/lists.scf.

import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.model.Network;
import io.github.bitwisecook.bigip.model.NumberOrWord;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ValueOrText;
import io.github.bitwisecook.bigip.model.ltm.MessageRoutingDiameterProfileSession;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.PoolEdit;
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp;
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp2;
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp2.ActivationModes;
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp2Edit;
import io.github.bitwisecook.bigip.model.sys.Sshd;
import io.github.bitwisecook.bigip.transport.Connection;

public class ListsTest {
    public static void main(String[] args) {
        var driver = new ArchiveDriver(Connection.file(Path.of(args[0]))).withFormat(ArchiveFormat.SCF);
        try (var adaptor = Adaptor.open(Map.of("backup", driver)); var tx = adaptor.device("backup").transaction()) {
            var view = adaptor.device("backup").load(LoadOptions.of(
                ProfileHttp.class, ProfileHttp2.class, MessageRoutingDiameterProfileSession.class, Sshd.class));
            var words = Map.of("two-words", List.of("session", "basket"), "one-word", List.of("session"), "no-word", List.of());
            words.forEach((name, want) -> {
                var found = view.get(ProfileHttp.class, "/Common/" + name).encryptCookies();
                assert found.orElseThrow().equals(want) : name + " " + found;
            });

            var modes = view.get(ProfileHttp2.class, "/Common/modes").activationModes().orElseThrow();
            assert modes.equals(List.of(ValueOrText.of(ActivationModes.ALPN), ValueOrText.text("h3"))) : modes;
            var peer = view.get(MessageRoutingDiameterProfileSession.class, "/Common/peer");
            assert peer.arrayAcctApplicationId().orElseThrow().equals(List.of(NumberOrWord.of(3), NumberOrWord.of(4)));
            var allow = view.all(Sshd.class).getFirst().allow().orElseThrow();
            assert allow.equals(List.of(ValueOrText.of(Network.parse("10.0.0.0/8")),
                ValueOrText.of(Network.parse("192.0.2.5/32")), ValueOrText.text("ALL"))) : allow;

            new ProfileHttp2Edit(tx, Ref.to(ProfileHttp2.class, "/Common/modes"))
                .setActivationModes(List.of(ValueOrText.of(ActivationModes.NPN), ValueOrText.text("h3")));
            try {
                new PoolEdit(tx, Ref.to(Pool.class, "/Common/web")).setServiceDownAction(Pool.ServiceDownAction.UNRECOGNISED);
                throw new AssertionError("a closed set takes a new word");
            } catch (IllegalArgumentException refused) {
                assert refused.getMessage().contains("service-down-action") : refused;
            }
        }
        System.out.println("lists: ok");
    }
}
