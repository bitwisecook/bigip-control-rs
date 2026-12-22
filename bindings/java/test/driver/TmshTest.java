// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.model.ltm.Virtual;

final class TmshTest {
    public static void main(String[] args) {
        View view;
        try (var adaptor = BigipConnect.open(BigipConnect.tmsh(BigipConnect.setting("BIGIP_TMSH_TRANSPORT", "ssh")))) {
            var device = adaptor.device("site");
            view = device.load(device.key(Virtual.KIND, args[0]));
        }
        var virtual = Virtual.allIn(view).get(args[0]);
        if (!virtual.observation().value("destination").orElseThrow().toString().contains("2001:db8::10")) {
            throw new AssertionError("the view did not survive the close of the adaptor");
        }
        BigipTmsh.main(args);
    }
}
