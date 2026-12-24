// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed values of database variables, over fixtures/variables/backup.ucs. Run it with -ea and
// -Xcheck:jni, and give it the path of the archive.

import java.math.BigInteger;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.Address;
import io.github.bitwisecook.bigip.model.VariableRange;
import io.github.bitwisecook.bigip.model.VariableValue;
import io.github.bitwisecook.bigip.model.sys.Db;
import io.github.bitwisecook.bigip.transport.Connection;

public class VariablesTest {
    public static void main(String[] args) {
        var driver = new ArchiveDriver(Connection.file(Path.of(args[0]))).withFormat(ArchiveFormat.UCS);
        try (var adaptor = Adaptor.open(Map.of("saved", driver))) {
            var view = adaptor.device("saved").load(LoadOptions.of(Db.class));
            eachValueHasItsOwnType(view);
            theDeviceGivesTheRange(view);
            aSecretGivesOnlyItsRange(view);
        }
        System.out.println("variables: ok");
    }

    static void check(View view, String name, VariableValue value, VariableValue initial) {
        var variable = view.get(Db.class, name);
        assert variable.typedValue().equals(Optional.ofNullable(value)) : name + ": " + variable.typedValue();
        assert variable.typedDefault().equals(Optional.ofNullable(initial)) : name + ": " + variable.typedDefault();
    }

    static void eachValueHasItsOwnType(View view) {
        check(view, "lab.switch", new VariableValue.Flag(true), new VariableValue.Flag(false));
        check(view, "lab.color", new VariableValue.Text("green"), new VariableValue.Text("blue"));
        check(view, "lab.count", new VariableValue.OutsideRange("17"), new VariableValue.Number(-1));
        check(view, "lab.large", new VariableValue.Number(7),
            new VariableValue.Number(BigInteger.TWO.pow(64).subtract(BigInteger.ONE)));
        check(view, "lab.address", new VariableValue.Ip(Address.parse("192.0.2.1%2")), null);
    }

    static void theDeviceGivesTheRange(View view) {
        var none = Optional.<BigInteger>empty();
        var color = view.get(Db.class, "lab.color").permits();
        assert color.equals(new VariableRange(VariableRange.Type.WORDS, List.of("blue", "green"), none, none,
            "one of blue, green")) : color;
        var count = view.get(Db.class, "lab.count").permits();
        assert count.type() == VariableRange.Type.INTEGER : count;
        assert count.min().orElseThrow().intValueExact() == -1 && count.max().orElseThrow().intValueExact() == 16 : count;
        assert view.get(Db.class, "lab.large").permits().max().isEmpty();
        assert view.get(Db.class, "lab.address").permits().type() == VariableRange.Type.ADDRESS;
    }

    static void aSecretGivesOnlyItsRange(View view) {
        var secret = view.get(Db.class, "lab.password");
        assert secret.permits().type() == VariableRange.Type.TEXT;
        try {
            throw new AssertionError(secret.typedValue());
        } catch (BigipException error) {
            assert !error.toString().contains("hunter2");
        }
    }
}
