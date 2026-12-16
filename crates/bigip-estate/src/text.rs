// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The text form. It has the syntax of Tcl, so a Tcl interpreter can also run
//! it. This module reads it as data and runs nothing.

mod reader;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::{
    Call, Error, Estate, Functions, Item, Use,
    field::Shape,
    item::{GRAMMARS, Grammar},
};
use reader::{Reader, Word};

/// The items that can have a block, and the items in the block that get the name
/// of the outer item.
const BLOCKS: &[(&str, &[&str])] = &[
    ("site", &["device", "network"]),
    (
        "space",
        &["device", "network", "route", "interface", "listener"],
    ),
    ("zone", &["network", "interface"]),
];

fn grammar(word: &str) -> Option<&'static Grammar> {
    GRAMMARS.iter().find(|grammar| grammar.word == word)
}

fn block(word: &str) -> Option<&'static [&'static str]> {
    let block = BLOCKS.iter().find(|(outer, _)| *outer == word);
    block.map(|(_, inner)| *inner)
}

impl Estate {
    /// Reads the text form. It runs nothing and opens no file.
    ///
    /// # Errors
    /// Returns an error if the text has a fault, or if it names a function that
    /// is not in `functions`.
    pub fn from_text(text: &str, functions: &Functions) -> Result<Self, Error> {
        let mut parser = Parser {
            estate: Self::default(),
            functions,
            outer: Vec::new(),
            missing: BTreeMap::new(),
        };
        parser.read(text, 1)?;
        if let Some(line) = parser.missing.values().min() {
            let names: Vec<_> = parser.missing.keys().map(String::as_str).collect();
            let message = format!("no function has the name {}", names.join(", "));
            return Err(Error::Text {
                line: *line,
                message,
            });
        }
        Ok(parser.estate)
    }

    /// Writes the text form: one line for each item, in the order of the
    /// definition.
    ///
    /// # Errors
    /// Returns an error if the definition contains a closure, or two different
    /// functions with the same name. The text can only contain names.
    pub fn to_text(&self) -> Result<String, Error> {
        let mut text = format!("estate {}\n", quote(&self.name));
        let mut functions: BTreeMap<&str, &Call> = BTreeMap::new();
        for item in &self.items {
            for call in item.calls() {
                let name = call.name();
                if call.is_closure() {
                    return Error::invalid(format!(
                        "the closure at {name} has no name, and the text form needs one"
                    ));
                }
                let first = functions.entry(name).or_insert(call);
                if !first.is_same_function(call) {
                    return Error::invalid(format!("two functions have the name {name}"));
                }
            }
            text += &match item {
                Item::Use(statement) => write_use(statement)?,
                item => write_item(item)?,
            };
            text.push('\n');
        }
        Ok(text)
    }
}

struct Parser<'a> {
    estate: Estate,
    functions: &'a Functions,
    /// The items whose blocks contain this statement, and their names.
    outer: Vec<(&'static str, String)>,
    /// Each function that is not there, and the first line that names it.
    missing: BTreeMap<String, usize>,
}

impl Parser<'_> {
    fn read(&mut self, text: &str, line: usize) -> Result<(), Error> {
        let mut reader = Reader::script(text, line);
        while let Some(words) = reader.statement()? {
            let [first, rest @ ..] = words.as_slice() else {
                continue;
            };
            match (first.text.as_str(), rest) {
                ("estate", [name]) => self.estate.name.clone_from(&name.text),
                ("estate", _) => return first.fail("estate needs one name"),
                ("}", _) => return first.fail("a } has no {"),
                (word, _) => match grammar(word) {
                    Some(grammar) => self.item(grammar, first, rest)?,
                    None => self.statement(first, rest)?,
                },
            }
        }
        Ok(())
    }

    /// A word that is not an item is a function of the user.
    fn statement(&mut self, first: &Word, rest: &[Word]) -> Result<(), Error> {
        let is_option = |word: &Word| word.text.len() > 1 && word.text.starts_with('-');
        let options = rest.iter().position(is_option).unwrap_or(rest.len());
        let (arguments, rest) = rest.split_at(options);
        let mut options = BTreeMap::new();
        for pair in rest.chunks(2) {
            let Some(name) = pair[0].text.strip_prefix('-') else {
                return pair[0].fail(format!("{:?} is not an option", pair[0].text));
            };
            let [_, value] = pair else {
                return pair[0].fail(format!("-{name} has no value"));
            };
            if options
                .insert(name.to_owned(), value.text.clone())
                .is_some()
            {
                return pair[0].fail(format!("-{name} is there twice"));
            }
        }
        let arguments = arguments.iter().map(|word| word.text.as_str());
        let function = Call::named(&first.text).with(arguments);
        self.need(&function, first.line);
        self.add(
            Use {
                function,
                options,
                origin: None,
            }
            .into(),
            first.line,
        );
        Ok(())
    }

    fn item(
        &mut self,
        grammar: &'static Grammar,
        first: &Word,
        rest: &[Word],
    ) -> Result<(), Error> {
        let Grammar { word, keys, .. } = grammar;
        if rest.len() < keys.len() {
            return first.fail(format!("{word} needs {}", keys.join(" and ")));
        }
        let (names, rest) = rest.split_at(keys.len());
        let mut item: Map<String, Value> = keys
            .iter()
            .zip(names)
            .map(|(key, name)| ((*key).to_owned(), name.text.clone().into()))
            .collect();
        let body = Self::options(grammar, &mut item, rest)?;
        for (outer, name) in &self.outer {
            let inherits = block(outer).is_some_and(|inner| inner.contains(word));
            if inherits && !item.contains_key(*outer) {
                item.insert((*outer).to_owned(), name.clone().into());
            }
        }
        let item = Map::from_iter([((*word).to_owned(), item.into())]);
        let item: Item = serde_json::from_value(item.into())
            .or_else(|error| first.fail(format!("{word} {}: {error}", names[0].text)))?;
        for call in item.calls() {
            self.need(call, first.line);
        }
        self.add(item, first.line);
        if let Some(body) = body {
            if self.outer.iter().any(|(outer, _)| outer == word) {
                return body.fail(format!("a {word} cannot contain a {word}"));
            }
            self.outer.push((word, names[0].text.clone()));
            self.read(&body.text, body.line)?;
            self.outer.pop();
        }
        Ok(())
    }

    /// Reads the options of an item. Returns its block if there is one.
    fn options<'w>(
        grammar: &Grammar,
        item: &mut Map<String, Value>,
        words: &'w [Word],
    ) -> Result<Option<&'w Word>, Error> {
        let Grammar { word, options, .. } = grammar;
        let mut words = words.iter();
        while let Some(option) = words.next() {
            let Some(given) = option.text.strip_prefix('-') else {
                if words.len() == 0 && block(word).is_some() {
                    return Ok(Some(option));
                }
                return option.fail(format!("{:?} is not an option of {word}", option.text));
            };
            let known = options.iter().find_map(|(name, shape)| {
                let function = given.strip_suffix("-from") == Some(name);
                let takes_function = !matches!(shape, Shape::Call | Shape::Flag);
                match (given == *name, function && takes_function) {
                    (true, _) => Some((name, *shape)),
                    (_, true) => Some((name, Shape::Call)),
                    _ => None,
                }
            });
            let Some((name, shape)) = known else {
                let known: Vec<_> = options.iter().map(|(name, _)| format!("-{name}")).collect();
                let known = known.join(", ");
                return option.fail(format!("{word} has no option -{given}; it has {known}"));
            };
            let value = match (shape, words.as_slice()) {
                (Shape::Flag, _) => true.into(),
                (_, []) => return option.fail(format!("-{given} has no value")),
                (_, [value, ..]) => {
                    words.next();
                    read_value(shape, value)?
                }
            };
            if item.insert((*name).to_owned(), value).is_some() {
                return option.fail(format!("-{name} is there twice"));
            }
        }
        Ok(None)
    }

    fn need(&mut self, call: &Call, line: usize) {
        if !self.functions.contains(call.name()) {
            let first = self.missing.entry(call.name().to_owned()).or_insert(line);
            *first = line.min(*first);
        }
    }

    fn add(&mut self, mut item: Item, line: usize) {
        item.set_origin(format!("line {line}"));
        item.bind(self.functions);
        self.estate.items.push(item);
    }
}

fn read_value(shape: Shape, word: &Word) -> Result<Value, Error> {
    let number = |text: &str| match text.parse::<i64>() {
        Ok(number) => Ok(Value::from(number)),
        Err(_) => word.fail(format!("{text:?} is not a number")),
    };
    let pairs = || {
        let words = Reader::list(&word.text, word.line).all()?;
        let mut seen = BTreeSet::new();
        if let Some([name]) = words.chunks(2).last() {
            return word.fail(format!("{name:?} has no value"));
        }
        if let Some(twice) = words.iter().step_by(2).find(|name| !seen.insert(*name)) {
            return word.fail(format!("{twice:?} is there twice"));
        }
        Ok(words)
    };
    Ok(match shape {
        Shape::Text => word.text.clone().into(),
        Shape::Number => number(&word.text)?,
        Shape::Flag => true.into(),
        Shape::List => Reader::list(&word.text, word.line).all()?.into(),
        Shape::Labels => {
            let words = pairs()?;
            let labels = words
                .as_chunks()
                .0
                .iter()
                .map(|[name, value]| (name.clone(), value.clone().into()));
            Value::Object(labels.collect())
        }
        Shape::Amounts => {
            let words = pairs()?;
            let amounts = words
                .as_chunks()
                .0
                .iter()
                .map(|[name, value]| Ok((name.clone(), number(value)?)));
            Value::Object(amounts.collect::<Result<_, Error>>()?)
        }
        Shape::Call => {
            let mut words = Reader::list(&word.text, word.line).all()?.into_iter();
            let Some(name) = words.next() else {
                return word.fail("a function must have a name");
            };
            to_json(&Call::named(name).with(words))?
        }
    })
}

fn to_json(value: &impl serde::Serialize) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(|error| Error::Invalid(error.to_string()))
}

/// Writes a word so that the reader, and a Tcl interpreter, get it back.
fn quote(word: &str) -> String {
    let is_special = |c: char| c.is_whitespace() || "{}[]$;\"\\".contains(c);
    if word.is_empty() {
        return "{}".to_owned();
    }
    if !word.contains(is_special) && !word.starts_with('#') {
        return word.to_owned();
    }
    let mut depth = 0;
    let mut is_balanced = !word.contains('\\');
    for c in word.chars() {
        depth += i32::from(c == '{') - i32::from(c == '}');
        is_balanced &= depth >= 0;
    }
    if is_balanced && depth == 0 {
        return format!("{{{word}}}");
    }
    let mut quoted = String::new();
    for c in word.chars() {
        match c {
            '\n' => quoted += "\\n",
            '\t' => quoted += "\\t",
            '\r' => quoted += "\\r",
            c => {
                if is_special(c) || c == '#' {
                    quoted.push('\\');
                }
                quoted.push(c);
            }
        }
    }
    quoted
}

fn join<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let words: Vec<_> = words.into_iter().map(quote).collect();
    words.join(" ")
}

fn write_call(call: &Call) -> String {
    let arguments = call.arguments().iter().map(String::as_str);
    join(std::iter::once(call.name()).chain(arguments))
}

fn write_use(statement: &Use) -> Result<String, Error> {
    let Use {
        function, options, ..
    } = statement;
    let name = function.name();
    if grammar(name).is_some() || name == "estate" {
        return Error::invalid(format!(
            "a function cannot have the name of the item {name}"
        ));
    }
    // The reader cannot see the difference between this and an option.
    let is_option = |argument: &&String| argument.len() > 1 && argument.starts_with('-');
    if let Some(argument) = function.arguments().iter().find(is_option) {
        return Error::invalid(format!(
            "the first character of {argument} ({name}) cannot be -"
        ));
    }
    let mut words = vec![write_call(function)];
    for (option, value) in options {
        words.extend([quote(&format!("-{option}")), quote(value)]);
    }
    Ok(words.join(" "))
}

fn write_item(item: &Item) -> Result<String, Error> {
    let item = to_json(item)?;
    let (word, item) = item
        .as_object()
        .and_then(|item| item.iter().next())
        .ok_or_else(|| Error::Invalid("an item must have one word".to_owned()))?;
    let Some(Grammar { keys, options, .. }) = grammar(word) else {
        return Error::invalid(format!("no item has the name {word}"));
    };
    let mut words = vec![word.clone()];
    words.extend(keys.iter().map(|key| quote(&scalar(&item[*key]))));
    for (name, shape) in *options {
        let Some(value) = item.get(*name) else {
            continue;
        };
        if value.get("$call").is_some() {
            let call = serde_json::from_value(value.clone())
                .map_err(|error| Error::Invalid(error.to_string()))?;
            let from = if *shape == Shape::Call { "" } else { "-from" };
            words.extend([format!("-{name}{from}"), quote(&write_call(&call))]);
        } else {
            words.push(format!("-{name}"));
            words.extend((*shape != Shape::Flag).then(|| quote(&write_value(value))));
        }
    }
    Ok(words.join(" "))
}

fn write_value(value: &Value) -> String {
    let words: Vec<_> = match value {
        Value::Array(values) => values.iter().map(scalar).collect(),
        Value::Object(pairs) => pairs
            .iter()
            .flat_map(|(name, value)| [name.clone(), scalar(value)])
            .collect(),
        value => return scalar(value),
    };
    join(words.iter().map(String::as_str))
}

fn scalar(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads one word back as a script and as a list.
    fn read_back(word: &str) -> [String; 2] {
        let quoted = quote(word);
        let words = Reader::script(&quoted, 1).statement().unwrap().unwrap();
        assert_eq!(words.len(), 1, "{quoted}");
        let list = Reader::list(&quoted, 1).all().unwrap();
        assert_eq!(list.len(), 1, "{quoted}");
        [words[0].text.clone(), list[0].clone()]
    }

    #[test]
    fn each_word_comes_back() {
        let words = [
            "plain",
            "",
            "two words",
            "#1",
            "a;b",
            "$name",
            "[exec ls]",
            "a{b",
            "}",
            "{}",
            "{a b}",
            "back\\slash",
            "ends\\",
            "\"",
            "\"quoted\"",
            "line\nbreak",
            "tab\t{",
            "\r{",
            "caf\u{e9} }",
            "a\u{a0}b",
            "{ \\} }",
            "\\n",
            "-x",
        ];
        for word in words {
            assert_eq!(read_back(word), [word, word]);
        }
    }

    #[test]
    fn a_list_keeps_its_elements() {
        for list in [
            &["a"][..],
            &["a b"],
            &["", "{"],
            &["#x", "a;b", "$c"],
            &["a", "b c", "\\"],
        ] {
            let word = quote(&join(list.iter().copied()));
            let words = Reader::script(&word, 1).statement().unwrap().unwrap();
            assert_eq!(Reader::list(&words[0].text, 1).all().unwrap(), list);
        }
    }
}
