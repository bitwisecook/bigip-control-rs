// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.Virtual;

final class TmshTest {
    public static void main(String[] args) {
        View view;
        try (var adaptor = BigipConnect.open(BigipConnect.tmsh(BigipConnect.setting("BIGIP_TMSH_TRANSPORT", "ssh")))) {
            var device = adaptor.device("site");
            view = device.load(Ref.to(Virtual.class, args[0]));
        }
        var virtual = view.get(Virtual.class, args[0]);
        if (!virtual.destination().orElseThrow().toString().contains("2001:db8::10")) {
            throw new AssertionError("the view did not survive the close of the adaptor");
        }
        BigipTmsh.main(args);
    }
}
