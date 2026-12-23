// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The text of an iRule. A device does not keep the whitespace at its ends
//! (LAB-36), so an exact comparison can stay different after each write.

use bigip_object::{Kind, Value};

/// True when both values are the same text of an iRule, apart from the
/// whitespace before the first word and after the last one. The text between
/// them compares exactly, with its line ends. For another field, true when
/// the values are equal.
#[must_use]
pub fn same(kind: &Kind, field: &str, one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Text(one), Value::Text(other))
            if kind.path() == "ltm/rule" && matches!(field, "code" | "definition") =>
        {
            one.trim_ascii() == other.trim_ascii()
        }
        _ => one == other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_ends_of_a_rule_can_differ() {
        let rule = Kind::new("ltm/rule");
        let kept: Value = "when RULE_INIT {\r\n  set a 1\r\n}\r".into();
        for sent in [
            "\n\n  when RULE_INIT {\r\n  set a 1\r\n}\r\n",
            "when RULE_INIT {\r\n  set a 1\r\n}  \n\n",
        ] {
            assert!(same(&rule, "code", &sent.into(), &kept), "{sent:?}");
        }
        for sent in [
            "when RULE_INIT {\n  set a 1\n}",
            "when RULE_INIT {\r\n set a 1\r\n}",
            "when RULE_INIT {\r\n  set a 1 \r\n}",
        ] {
            assert!(!same(&rule, "code", &sent.into(), &kept), "{sent:?}");
        }
        let (one, other) = (Value::from("x"), Value::from("x\n"));
        assert!(!same(&rule, "description", &one, &other));
        assert!(!same(
            &Kind::new("sys/icall/script"),
            "definition",
            &one,
            &other
        ));
    }
}
