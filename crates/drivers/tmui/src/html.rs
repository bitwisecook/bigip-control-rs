// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The forms of a page, as the page gives them. The page is parsed as a
//! browser parses it (html5ever, through scraper), so a field is in the
//! form and the elements that a browser gives it. The scripts of the page do
//! not run.

/// The tag of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// `<input>`.
    Input,
    /// `<select>`.
    Select,
    /// `<textarea>`.
    Textarea,
}

/// One option of a select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The value that the option sends.
    pub value: String,
    /// The text that the option shows.
    pub text: String,
    /// The page marks it selected.
    pub selected: bool,
}

/// One field of a form, as the page gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one boolean attribute of the page"
)]
pub struct Field {
    /// The tag.
    pub tag: Tag,
    /// The `type` of an input, in lower case; `text` when the page gives
    /// none. Empty for a select or a textarea.
    pub kind: String,
    /// The name.
    pub name: String,
    /// The `id`, if the page gives one.
    pub id: Option<String>,
    /// The value: the `value` of an input, or the text of a textarea.
    pub value: String,
    /// A checkbox or a radio button that the page marks checked.
    pub checked: bool,
    /// The page marks it disabled.
    pub disabled: bool,
    /// A select that takes more than one option.
    pub multiple: bool,
    /// The options of a select.
    pub options: Vec<Choice>,
    /// The `submit` attribute, such as `all` or `always`.
    pub submit: Option<String>,
    /// The field, or an element around it, has `display: none` in its
    /// style, and that element is not marked `display="advanced"`.
    pub hidden: bool,
}

/// One form of a page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    /// The name.
    pub name: String,
    /// The action.
    pub action: String,
    /// The method, in lower case.
    pub method: String,
    /// The fields, in the order of the page.
    pub fields: Vec<Field>,
}

impl Form {
    /// The first field with this name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

use scraper::{ElementRef, Html, Selector};

/// The value of an attribute, if the element has it.
fn attribute<'e>(element: &ElementRef<'e>, name: &str) -> Option<&'e str> {
    element.value().attr(name)
}

/// The text of an element and of all elements in it.
fn text(element: &ElementRef<'_>) -> String {
    element.text().collect()
}

/// True when the element has `display: none` in its style, and is not
/// marked `display="advanced"`, as the submit of the GUI reads it.
fn hides(element: &ElementRef<'_>) -> bool {
    let none = attribute(element, "style").is_some_and(|style| {
        style
            .to_ascii_lowercase()
            .replace(char::is_whitespace, "")
            .contains("display:none")
    });
    none && attribute(element, "display") != Some("advanced")
}

/// True when the element, or an element around it, hides it.
fn hidden(element: &ElementRef<'_>) -> bool {
    hides(element)
        || element
            .ancestors()
            .filter_map(ElementRef::wrap)
            .any(|e| hides(&e))
}

/// The options of a select, in the order of the page.
fn options(select: &ElementRef<'_>) -> Vec<Choice> {
    select
        .descendants()
        .filter_map(ElementRef::wrap)
        .filter(|e| e.value().name() == "option")
        .map(|option| {
            let shown = text(&option).trim().to_owned();
            Choice {
                value: attribute(&option, "value").map_or_else(|| shown.clone(), str::to_owned),
                text: shown,
                selected: attribute(&option, "selected").is_some(),
            }
        })
        .collect()
}

/// A field of a form from its element.
fn field_of(element: &ElementRef<'_>, tag: Tag, name: &str) -> Field {
    Field {
        tag,
        kind: if tag == Tag::Input {
            attribute(element, "type")
                .unwrap_or("text")
                .to_ascii_lowercase()
        } else {
            String::new()
        },
        name: name.to_owned(),
        id: attribute(element, "id")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        // The parser already drops the line break at the start of a textarea.
        value: match tag {
            Tag::Textarea => text(element),
            _ => attribute(element, "value").unwrap_or_default().to_owned(),
        },
        checked: attribute(element, "checked").is_some(),
        disabled: attribute(element, "disabled").is_some(),
        multiple: attribute(element, "multiple").is_some(),
        options: if tag == Tag::Select {
            options(element)
        } else {
            Vec::new()
        },
        submit: attribute(element, "submit")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        hidden: hidden(element),
    }
}

/// The tag of a field element, if it is one.
fn tag_of(element: &ElementRef<'_>) -> Option<Tag> {
    match element.value().name() {
        "input" => Some(Tag::Input),
        "select" => Some(Tag::Select),
        "textarea" => Some(Tag::Textarea),
        _ => None,
    }
}

/// The forms of a page.
///
/// A field belongs to the form around it. A form inside a table has no
/// content in the parsed page, and a browser gives it the fields that come
/// after it: so does this reader.
#[must_use]
pub fn forms(html: &str) -> Vec<Form> {
    let page = Html::parse_document(html);
    let mut out: Vec<Form> = Vec::new();
    // The form of each form element, and whether the parser left it empty.
    let mut owners = Vec::new();
    let mut empty: Option<usize> = None;
    for element in page
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
    {
        if element.value().name() == "form" {
            owners.push((element.id(), out.len()));
            empty = (!element.children().any(|c| c.value().is_element())).then_some(out.len());
            out.push(Form {
                name: attribute(&element, "name").unwrap_or_default().to_owned(),
                action: attribute(&element, "action").unwrap_or_default().to_owned(),
                method: attribute(&element, "method")
                    .unwrap_or("get")
                    .to_ascii_lowercase(),
                fields: Vec::new(),
            });
            continue;
        }
        let Some(tag) = tag_of(&element) else {
            continue;
        };
        let Some(name) = attribute(&element, "name") else {
            continue;
        };
        let around = element
            .ancestors()
            .find(|a| a.value().as_element().is_some_and(|e| e.name() == "form"))
            .and_then(|a| {
                owners
                    .iter()
                    .find(|(id, _)| *id == a.id())
                    .map(|(_, at)| *at)
            });
        if let Some(at) = around.or(empty) {
            out[at].fields.push(field_of(&element, tag, name));
        }
    }
    out
}

/// The messages that a page shows in its message boxes, such as a refusal of
/// a form.
#[must_use]
pub fn messages(html: &str) -> Vec<String> {
    let page = Html::parse_document(html);
    let boxes = Selector::parse("div.warning, div.error").expect("a fixed selector");
    page.select(&boxes)
        .map(|e| text(&e).trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The targets of the links of a page, in order, as the page gives them.
#[must_use]
pub fn links(html: &str) -> Vec<String> {
    let page = Html::parse_document(html);
    let anchors = Selector::parse("a[href]").expect("a fixed selector");
    page.select(&anchors)
        .filter_map(|e| attribute(&e, "href").map(str::to_owned))
        .collect()
}
