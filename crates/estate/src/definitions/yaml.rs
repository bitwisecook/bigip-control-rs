// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use saphyr_parser::{Event, Parser, ScalarStyle, ScanError, Span};
use serde_json::{Map, Number, Value};

use super::{DefinitionError, Document, DocumentRole, Location, Position, pointer};

const MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_DOCUMENTS: usize = 512;
const MAX_DEPTH: usize = 48;

pub(super) fn read(
    file: &str,
    input: &str,
    roles: &[DocumentRole],
) -> Result<Vec<Document>, DefinitionError> {
    let mut reader = Reader {
        file,
        document: 0,
        events: Parser::new_from_str(input),
        positions: BTreeMap::new(),
    };
    if input.len() > MAX_INPUT_BYTES || roles.len() > MAX_DOCUMENTS {
        return Err(reader.error("", None, "definition stream exceeds its size limit"));
    }
    if let Some((line, _)) = input
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .find(|(_, text)| text.starts_with('%'))
    {
        return Err(DefinitionError::Input {
            at: reader.location(
                "",
                Position {
                    line: line + 1,
                    column: 1,
                },
            ),
            reason: "YAML directives are forbidden",
        });
    }
    reader.expect(&Event::StreamStart, "")?;
    let mut documents = Vec::with_capacity(roles.len());
    for (index, &role) in roles.iter().enumerate() {
        reader.document = index + 1;
        let (start, span) = reader.next("")?;
        if !matches!(start, Event::DocumentStart(_)) {
            return Err(reader.error("", Some(span), "missing declared document"));
        }
        let event = reader.next("")?;
        let value = reader.value(event, "", 0)?;
        reader.expect(&Event::DocumentEnd, "")?;
        let document = Document::new(
            file.into(),
            reader.document,
            role,
            value,
            std::mem::take(&mut reader.positions),
        )?;
        documents.push(document);
    }
    reader.document = roles.len() + 1;
    reader.expect(&Event::StreamEnd, "")?;
    Ok(documents)
}

struct Reader<'a, I> {
    file: &'a str,
    document: usize,
    events: I,
    positions: BTreeMap<String, Position>,
}

impl<'input, I> Reader<'_, I>
where
    I: Iterator<Item = Result<(Event<'input>, Span), ScanError>>,
{
    fn next(&mut self, path: &str) -> Result<(Event<'input>, Span), DefinitionError> {
        match self.events.next() {
            Some(Ok(event)) => Ok(event),
            Some(Err(error)) => Err(DefinitionError::Input {
                at: self.location(
                    path,
                    Position {
                        line: error.marker().line(),
                        column: error.marker().col() + 1,
                    },
                ),
                reason: "invalid YAML syntax",
            }),
            None => Err(self.error(path, None, "unexpected end of stream")),
        }
    }

    fn expect(&mut self, expected: &Event<'input>, path: &str) -> Result<(), DefinitionError> {
        let (event, span) = self.next(path)?;
        if &event != expected {
            return Err(self.error(path, Some(span), "unexpected YAML document boundary"));
        }
        Ok(())
    }

    fn value(
        &mut self,
        (event, span): (Event<'input>, Span),
        path: &str,
        depth: usize,
    ) -> Result<Value, DefinitionError> {
        if depth > MAX_DEPTH {
            return Err(self.error(path, Some(span), "definition nesting limit exceeded"));
        }
        self.positions.insert(path.into(), position(span));
        match event {
            Event::Scalar(text, style, 0, None) => {
                scalar(&text, style).map_err(|reason| self.error(path, Some(span), reason))
            }
            Event::SequenceStart(0, None) => self.sequence(path, depth),
            Event::MappingStart(0, None) => self.mapping(path, depth),
            Event::Alias(_)
            | Event::Scalar(..)
            | Event::MappingStart(..)
            | Event::SequenceStart(..) => Err(self.error(
                path,
                Some(span),
                "YAML anchors, aliases and tags are forbidden",
            )),
            Event::Nothing
            | Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart(_)
            | Event::DocumentEnd
            | Event::SequenceEnd
            | Event::MappingEnd => Err(self.error(path, Some(span), "expected a value")),
        }
    }

    fn sequence(&mut self, path: &str, depth: usize) -> Result<Value, DefinitionError> {
        let mut items = Vec::new();
        loop {
            let item_path = pointer(path, &items.len().to_string());
            let item = self.next(&item_path)?;
            if item.0 == Event::SequenceEnd {
                return Ok(Value::Array(items));
            }
            items.push(self.value(item, &item_path, depth + 1)?);
        }
    }

    fn mapping(&mut self, path: &str, depth: usize) -> Result<Value, DefinitionError> {
        let mut map = Map::new();
        loop {
            let (key, span) = self.next(path)?;
            if key == Event::MappingEnd {
                return Ok(Value::Object(map));
            }
            let Event::Scalar(text, style, 0, None) = key else {
                return Err(self.error(path, Some(span), "expected a plain or quoted string key"));
            };
            let key_path = pointer(path, &text);
            if text == "<<"
                || text.is_empty()
                || !matches!(scalar(&text, style), Ok(Value::String(_)))
            {
                return Err(self.error(
                    &key_path,
                    Some(span),
                    "invalid string key or YAML merge key",
                ));
            }
            if map.contains_key(text.as_ref()) {
                return Err(DefinitionError::DuplicateKey {
                    first: Box::new(self.location(
                        &key_path,
                        self.positions.get(&key_path).copied().unwrap_or_default(),
                    )),
                    second: Box::new(self.location(&key_path, position(span))),
                });
            }
            let event = self.next(&key_path)?;
            let value = self.value(event, &key_path, depth + 1)?;
            map.insert(text.into_owned(), value);
        }
    }

    fn error(&self, path: &str, span: Option<Span>, reason: &'static str) -> DefinitionError {
        DefinitionError::Input {
            at: self.location(path, span.map_or_else(Position::default, position)),
            reason,
        }
    }

    fn location(&self, path: &str, position: Position) -> Location {
        Location {
            file: self.file.into(),
            document: self.document,
            path: path.into(),
            position,
        }
    }
}

fn position(span: Span) -> Position {
    Position {
        line: span.start.line(),
        column: span.start.col() + 1,
    }
}

fn scalar(text: &str, style: ScalarStyle) -> Result<Value, &'static str> {
    if style != ScalarStyle::Plain {
        return Ok(Value::String(text.into()));
    }
    match text {
        "" | "~" | "null" => return Ok(Value::Null),
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    let digits = text.strip_prefix('-').unwrap_or(text);
    if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return text
            .parse::<Number>()
            .ok()
            .filter(|number| number.is_i64() || number.is_u64())
            .map(Value::Number)
            .or_else(|| (text == "-0").then(|| Value::Number(Number::from(0))))
            .ok_or("expected a bounded decimal integer");
    }
    if ["null", "true", "false", ".nan", ".inf", "+.inf", "-.inf"]
        .iter()
        .any(|token| text.eq_ignore_ascii_case(token))
        || text.parse::<f64>().is_ok()
        || ["0x", "0o", "0b"]
            .iter()
            .any(|prefix| digits.starts_with(prefix))
    {
        return Err("unsupported plain scalar spelling; quote a string value");
    }
    Ok(Value::String(text.into()))
}
