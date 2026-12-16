// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::BTreeMap,
    fmt,
    panic::Location,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::Error;

type Failure = Box<dyn std::error::Error + Send + Sync>;
type Native = dyn Fn(&[String], Value) -> Result<Value, Failure> + Send + Sync;

/// A function of the user: its name, and its first arguments.
///
/// A definition contains the name and not the code. The program that uses the
/// definition has the code.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    #[serde(rename = "$call")]
    name: String,
    #[serde(default, rename = "with", skip_serializing_if = "Vec::is_empty")]
    arguments: Vec<String>,
    #[serde(skip)]
    native: Option<Arc<Native>>,
    #[serde(skip)]
    closure: bool,
}

impl Call {
    /// Names a function that the host supplies later.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            arguments: Vec::new(),
            native: None,
            closure: false,
        }
    }

    /// Sets the first arguments of the function. They are strings, because the
    /// text form cannot show the type of an argument.
    #[must_use]
    pub fn with<A: Into<String>>(mut self, arguments: impl IntoIterator<Item = A>) -> Self {
        self.arguments = arguments.into_iter().map(Into::into).collect();
        self
    }

    /// Uses a closure. Its name is its position in the source, so a definition
    /// that contains it has no text form.
    #[track_caller]
    pub fn to<I, O>(function: impl Fn(I) -> O + Send + Sync + 'static) -> Self
    where
        I: DeserializeOwned,
        O: Serialize,
    {
        Self::closure(native(move |_, input| Ok(function(input))))
    }

    /// Uses a closure that can fail. Its error arrives as the source of
    /// [`Error::Function`].
    #[track_caller]
    pub fn try_to<I, O, E>(function: impl Fn(I) -> Result<O, E> + Send + Sync + 'static) -> Self
    where
        I: DeserializeOwned,
        O: Serialize,
        E: Into<Failure>,
    {
        Self::closure(native(move |_, input| function(input).map_err(Into::into)))
    }

    #[track_caller]
    fn closure(native: Arc<Native>) -> Self {
        let place = Location::caller();
        Self {
            native: Some(native),
            closure: true,
            ..Self::named(format!("{}:{}", place.file(), place.line()))
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    pub(crate) fn is_closure(&self) -> bool {
        self.closure
    }

    /// Returns false if two functions with one name have different code.
    pub(crate) fn is_same_function(&self, other: &Self) -> bool {
        match (&self.native, &other.native) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            _ => true,
        }
    }

    pub(crate) fn bind(&mut self, functions: &Functions) {
        if self.native.is_none() {
            self.native = functions.0.get(&self.name).cloned().flatten();
        }
    }
}

fn native<I, O>(
    function: impl Fn(&[String], I) -> Result<O, Failure> + Send + Sync + 'static,
) -> Arc<Native>
where
    I: DeserializeOwned,
    O: Serialize,
{
    Arc::new(move |arguments, input| {
        let answer = function(arguments, serde_json::from_value(input)?)?;
        Ok(serde_json::to_value(answer)?)
    })
}

impl fmt::Debug for Call {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.name)?;
        self.arguments
            .iter()
            .try_for_each(|argument| write!(formatter, " {argument:?}"))
    }
}

impl PartialEq for Call {
    fn eq(&self, other: &Self) -> bool {
        (&self.name, &self.arguments) == (&other.name, &other.arguments)
    }
}

/// The functions that a definition can name.
#[derive(Clone, Default)]
pub struct Functions(BTreeMap<String, Option<Arc<Native>>>);

impl Functions {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a function. It gets the arguments from the definition, and then the
    /// question.
    #[must_use]
    pub fn with<I, O>(
        mut self,
        name: impl Into<String>,
        function: impl Fn(&[String], I) -> O + Send + Sync + 'static,
    ) -> Self
    where
        I: DeserializeOwned,
        O: Serialize,
    {
        let function = native(move |arguments, input| Ok(function(arguments, input)));
        self.0.insert(name.into(), Some(function));
        self
    }

    /// Adds a function that can fail. Its error arrives as the source of
    /// [`Error::Function`].
    #[must_use]
    pub fn try_with<I, O, E>(
        mut self,
        name: impl Into<String>,
        function: impl Fn(&[String], I) -> Result<O, E> + Send + Sync + 'static,
    ) -> Self
    where
        I: DeserializeOwned,
        O: Serialize,
        E: Into<Failure>,
    {
        let function =
            native(move |arguments, input| function(arguments, input).map_err(Into::into));
        self.0.insert(name.into(), Some(function));
        self
    }

    /// Adds the name of a function that the host runs. The core then returns
    /// its questions in [`Error::Asks`].
    #[must_use]
    pub fn hosted(mut self, name: impl Into<String>) -> Self {
        self.0.insert(name.into(), None);
        self
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }
}

impl fmt::Debug for Functions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.0.keys()).finish()
    }
}

/// One question for a function of the user.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Question {
    #[serde(flatten)]
    pub call: Call,
    /// The place that asks, such as `role where`. It gives the type of the
    /// input and of the answer.
    pub point: String,
    #[serde(default)]
    pub input: Value,
}

impl Question {
    fn key(&self) -> String {
        let Self { call, point, input } = self;
        let arguments = call.arguments.join("\0");
        format!("{point}\0{}\0{arguments}\0{input}", call.name)
    }
}

/// A question and its answer.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Answer {
    #[serde(flatten)]
    pub question: Question,
    pub answer: Value,
}

/// What a function returns when one value and a list are both natural.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

/// The answers that a snapshot has, and the questions that it waits for.
///
/// Each question goes to its function one time. Thus a snapshot gives the same
/// result each time, and a saved snapshot can do without the functions.
#[derive(Debug, Default)]
pub(crate) struct Answers(Mutex<State>);

#[derive(Debug, Default)]
struct State {
    known: BTreeMap<String, Answer>,
    wanted: BTreeMap<String, Question>,
}

impl Answers {
    pub(crate) fn new(answers: impl IntoIterator<Item = Answer>) -> Self {
        let new = Self::default();
        new.add(answers);
        new
    }

    pub(crate) fn add(&self, answers: impl IntoIterator<Item = Answer>) {
        let answers = answers
            .into_iter()
            .map(|answer| (answer.question.key(), answer));
        self.state().known.extend(answers);
    }

    /// No code of the user runs with the lock, so a panic cannot leave a
    /// partial state.
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns `None` if the host must answer first. The caller continues, so
    /// that [`Answers::settle`] can return all the questions together.
    pub(crate) fn ask<T: DeserializeOwned>(
        &self,
        point: &str,
        call: &Call,
        input: &impl Serialize,
    ) -> Result<Option<T>, Error> {
        let failed = |source: Failure| Error::Function {
            name: call.name.clone(),
            point: point.to_owned(),
            source,
        };
        let input = serde_json::to_value(input).map_err(|error| failed(error.into()))?;
        let question = Question {
            call: call.clone(),
            point: point.to_owned(),
            input,
        };
        let key = question.key();
        let known = self
            .state()
            .known
            .get(&key)
            .map(|known| known.answer.clone());
        let answer = match (known, &call.native) {
            (Some(answer), _) => answer,
            (None, Some(native)) => {
                let answer = native(&call.arguments, question.input.clone()).map_err(failed)?;
                self.add([Answer {
                    question,
                    answer: answer.clone(),
                }]);
                answer
            }
            (None, None) => {
                self.state().wanted.insert(key, question);
                return Ok(None);
            }
        };
        serde_json::from_value(answer)
            .map(Some)
            .map_err(|error| failed(error.into()))
    }

    /// Asks a function that can return one value, a list or nothing.
    pub(crate) fn ask_all<T: DeserializeOwned>(
        &self,
        point: &str,
        call: &Call,
        input: &impl Serialize,
    ) -> Result<Vec<T>, Error> {
        let found = self.ask::<Option<OneOrMany<T>>>(point, call, input)?;
        Ok(match found.flatten() {
            None => Vec::new(),
            Some(OneOrMany::One(one)) => vec![one],
            Some(OneOrMany::Many(all)) => all,
        })
    }

    /// Fails with all the questions that have no answer.
    pub(crate) fn settle(&self) -> Result<(), Error> {
        let wanted = std::mem::take(&mut self.state().wanted);
        if wanted.is_empty() {
            return Ok(());
        }
        Err(Error::Asks(wanted.into_values().collect()))
    }

    pub(crate) fn all(&self) -> Vec<Answer> {
        self.state().known.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn a_function_gets_each_question_one_time() {
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let double = Call::to(|number: u32| {
            CALLS.fetch_add(1, Ordering::Relaxed);
            number * 2
        });
        let answers = Answers::default();
        for _ in 0..3 {
            assert_eq!(answers.ask::<u32>("test", &double, &21).unwrap(), Some(42));
        }
        assert_eq!(CALLS.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn the_host_gets_all_the_questions_together() {
        let call = Call::named("size").with(["large"]);
        let answers = Answers::default();
        for input in ["a", "b", "a"] {
            assert_eq!(
                answers.ask::<u32>("role count", &call, &input).unwrap(),
                None
            );
        }
        let Err(Error::Asks(questions)) = answers.settle() else {
            panic!("two questions wait");
        };
        let inputs: Vec<_> = questions.iter().map(|question| &question.input).collect();
        assert_eq!(inputs, ["a", "b"]);

        answers.add(questions.into_iter().map(|question| Answer {
            question,
            answer: 7.into(),
        }));
        assert_eq!(
            answers.ask::<u32>("role count", &call, &"b").unwrap(),
            Some(7)
        );
        assert!(answers.settle().is_ok());
    }

    #[test]
    fn the_error_of_a_function_stays_as_the_source() {
        let broken = Call::try_to(|_: String| Err::<u32, _>("the CMDB is down"));
        let error = Answers::default()
            .ask::<u32>("role count", &broken, &"shop")
            .unwrap_err();
        let Error::Function { point, source, .. } = error else {
            panic!("the function failed");
        };
        assert_eq!(
            (point.as_str(), source.to_string().as_str()),
            ("role count", "the CMDB is down")
        );
    }
}
