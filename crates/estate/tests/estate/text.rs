// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::{Call, Device, Error, Estate, Functions, Item, Labels, Limit, Role, Use, Zone};

use crate::support::{global, office};

const SHOPS: &str = "\
estate shops
space corp -route-domain 7

# The devices of a site are in its block.
site east -labels {region eu} {
    device app-1 -space corp -address-from {management east} -labels {job app rack r1}
    device app-2 -space corp -address-from {management east} -labels {job app rack {r 2}} \\
        -capacity {tps 100}
    space lab { network 10.2.0.0/16 -name lab }
}

role app -labels {job app} -where {ring stable} -count 2 -per site -spread rack
link app app -same-address -carries traffic
shop leeds -region eu -note {a \"new\" shop}
";

fn functions() -> Functions {
    Functions::new()
        .with(
            "management",
            |site: &[String], device: serde_json::Value| {
                format!(
                    "{}.{}.example",
                    device["name"].as_str().unwrap_or_default(),
                    site[0]
                )
            },
        )
        .hosted("ring")
        .with("shop", |name: &[String], options: Labels| {
            let device = Device::new(format!("{}-lb", name[0])).labels(options);
            vec![Item::from(device), Item::from(Zone::new(name[0].as_str()))]
        })
}

#[test]
fn text_gives_the_same_definition_again() {
    let estate = Estate::from_text(SHOPS, &functions()).unwrap();
    assert_eq!((estate.name.as_str(), estate.items.len()), ("shops", 9));
    let text = estate.to_text().unwrap();
    assert!(text.contains(
        "device app-2 -site east -space corp -address-from {management east} \
         -labels {job app rack {r 2}} -capacity {tps 100}\n"
    ));
    // A block gives its name to the items in it.
    assert!(
        text.contains("network 10.2.0.0/16 -name lab -space lab -site east\n"),
        "{text}"
    );
    assert!(
        text.ends_with("shop leeds -note {a \"new\" shop} -region eu\n"),
        "{text}"
    );
    let again = Estate::from_text(&text, &functions()).unwrap();
    assert_eq!(again.to_text().unwrap(), text);

    let large = global().to_text().unwrap();
    let read = Estate::from_text(&large, &Functions::new()).unwrap();
    assert_eq!(read.to_text().unwrap(), large);
    let json = serde_json::to_string(&read).unwrap();
    assert_eq!(serde_json::from_str::<Estate>(&json).unwrap(), read);
}

#[test]
fn the_text_names_the_functions_of_the_user() {
    let estate = Estate::from_text(SHOPS, &functions()).unwrap();
    let Err(Error::Asks(questions)) = estate.snapshot([]) else {
        panic!("the host has ring")
    };
    let names: Vec<_> = questions
        .iter()
        .map(|question| question.input["name"].clone())
        .collect();
    assert_eq!(names, ["app-1", "app-2"]);
    // The other functions had their answers before this question.
    assert_eq!(questions[0].input["address"], "app-1.east.example");
    assert_eq!(questions[0].call.arguments(), ["stable"]);
}

#[test]
fn a_fault_gives_the_line_and_the_options() {
    let faults = [
        ("device", 1, "device needs name"),
        (
            "\ndevice a -rack r1",
            2,
            "device has no option -rack; it has -site, -space, -kind",
        ),
        ("device a -site", 1, "-site has no value"),
        ("device a -site b -site c", 1, "-site is there twice"),
        ("device a b", 1, "\"b\" is not an option of device"),
        ("role a -where-from b", 1, "role has no option -where-from"),
        ("role a -count many", 1, "\"many\" is not a number"),
        ("role a -count -1", 1, "role a: "),
        ("device a -labels {rack}", 1, "\"rack\" has no value"),
        (
            "device a -labels {rack a rack b}",
            1,
            "\"rack\" is there twice",
        ),
        ("group a -sync automatc", 1, "automatic"),
        ("network 10.0.0.0/33", 1, "network 10.0.0.0/33: "),
        (
            "site a {\n  device b\n  site c {\n  }\n}",
            3,
            "a site cannot contain a site",
        ),
        ("device a\n}", 2, "a } has no {"),
        ("device a -title $name", 1, "Tcl program"),
        (
            "a\nb -where c\nrole d -where e\na",
            1,
            "no function has the name a, b, e",
        ),
        ("estate", 1, "estate needs one name"),
    ];
    for (text, expected, part) in faults {
        match Estate::from_text(text, &Functions::new()) {
            Err(Error::Text { line, message }) => {
                assert!(message.contains(part), "{text:?} gives {message:?}");
                assert_eq!(line, expected, "{text:?}: {message}");
            }
            other => panic!("{text:?} gives {other:?}"),
        }
    }
}

#[test]
fn the_text_holds_only_names() {
    let mut estate = office();
    estate.add(Role::new("app").matching(Call::to(|_: serde_json::Value| true)));
    let message = estate.to_text().unwrap_err().to_string();
    assert!(message.contains("text.rs:"), "{message}");

    let one = || Functions::new().with("rule", |_: &[String], _: serde_json::Value| true);
    let mut first = Item::from(Role::new("a").matching(Call::named("rule")));
    let mut second = Item::from(Role::new("b").matching(Call::named("rule")));
    let (mut half, mut other) = (Estate::new("half"), Estate::new("other"));
    for (item, estate) in [(&mut first, &mut half), (&mut second, &mut other)] {
        estate.add(item.clone());
        estate.bind(&one());
    }
    half.extend(other.items);
    assert_eq!(
        half.to_text().unwrap_err().to_string(),
        "two functions have the name rule"
    );

    let mut estate = Estate::new("use");
    let function = Call::named("shop").with(["-leeds"]);
    estate.add(Use {
        function,
        options: Labels::new(),
        origin: None,
    });
    assert!(
        estate
            .to_text()
            .unwrap_err()
            .to_string()
            .contains("cannot be -")
    );
}

#[test]
fn a_statement_without_end_is_an_error() {
    let functions = Functions::new().with("again", |_: &[String], _: Labels| {
        let function = Call::named("again");
        vec![Item::from(Use {
            function,
            options: Labels::new(),
            origin: None,
        })]
    });
    let estate = Estate::from_text("again", &functions).unwrap();
    let error = estate.snapshot([]).unwrap_err().to_string();
    assert!(error.contains("again"), "{error}");
}

#[test]
fn one_value_in_a_list_is_not_a_function() {
    let mut estate = Estate::new("lists");
    estate
        .add(Role::new("lab").devices(["nonprod"]))
        .add(Role::new("odd").devices(["two words"]))
        .add(Limit::new("all").amounts([("changes", 1_u64)]));
    let text = estate.to_text().unwrap();
    assert_eq!(
        text,
        "estate lists\nrole lab -devices nonprod\nrole odd -devices {{two words}}\n\
         limit all -amounts {changes 1}\n"
    );
}
