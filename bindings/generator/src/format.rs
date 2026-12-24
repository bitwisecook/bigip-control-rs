// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The formatter of each language, from `formatters.toml`.
//!
//! The generators write plain code. [`format()`] gives each file to the
//! formatter of its extension, so a generated file is the output of the
//! formatter of its language. A formatter of another version than the
//! manifest gives an error, because it can give other text.

use std::{
    collections::BTreeMap,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde::Deserialize;

/// The manifest of the formatters.
pub const MANIFEST: &str = include_str!("../formatters.toml");

/// How a formatter gets its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Input {
    /// One file on the standard input, and the text on the standard output.
    Stdin,
    /// The paths of the files, which it changes in place.
    Files,
}

/// One formatter of the manifest.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Formatter {
    /// The name, such as `ruff`.
    pub name: String,
    /// The end of the name of each file that it formats, such as `.py`.
    pub extensions: Vec<String>,
    /// The command that gives the version.
    pub probe: Vec<String>,
    /// The version that the output of the probe contains.
    pub version: String,
    /// How it gets its files.
    pub input: Input,
    /// The command that formats.
    pub command: Vec<String>,
    /// How many times it runs on a file from the standard input.
    #[serde(default = "one")]
    pub passes: u8,
    /// The command that checks files in place, with their paths added.
    pub check: Vec<String>,
}

fn one() -> u8 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    formatter: Vec<Formatter>,
}

/// Why a formatter cannot run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The tool is not installed.
    Missing(String),
    /// The tool has another version, or gives no version.
    Version(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(text) | Self::Version(text) => f.write_str(text),
        }
    }
}

/// The formatters of the manifest.
///
/// # Panics
/// The manifest is not valid. A test checks it.
#[must_use]
pub fn formatters() -> &'static [Formatter] {
    static ALL: OnceLock<Vec<Formatter>> = OnceLock::new();
    ALL.get_or_init(|| {
        toml::from_str::<Manifest>(MANIFEST)
            .unwrap_or_else(|error| panic!("formatters.toml: {error}"))
            .formatter
    })
}

/// The formatter of a file, from the end of its name.
#[must_use]
pub fn of(path: &Path) -> Option<&'static Formatter> {
    let name = path.file_name()?.to_str()?;
    formatters()
        .iter()
        .find(|f| f.extensions.iter().any(|e| name.ends_with(e.as_str())))
}

/// The formatter of a name, such as `ruff`.
#[must_use]
pub fn named(name: &str) -> Option<&'static Formatter> {
    formatters().iter().find(|f| f.name == name)
}

/// True if `text` has `version` as a whole word: no digit or `.` next to it.
fn has_version(text: &str, version: &str) -> bool {
    let joined = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit() || c == '.');
    text.match_indices(version).any(|(at, _)| {
        !joined(text[..at].chars().next_back())
            && !joined(text[at + version.len()..].chars().next())
    })
}

impl Formatter {
    /// Checks that the tool is installed, with the version of the manifest.
    /// It runs the probe once in a process.
    ///
    /// # Errors
    /// The tool is missing, or has another version.
    pub fn ready(&self) -> Result<(), Problem> {
        static SEEN: OnceLock<Mutex<BTreeMap<String, Result<(), Problem>>>> = OnceLock::new();
        let seen = SEEN.get_or_init(Mutex::default);
        let mut seen = seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.entry(self.name.clone())
            .or_insert_with(|| self.probe())
            .clone()
    }

    fn probe(&self) -> Result<(), Problem> {
        let (program, args) = self.probe.split_first().ok_or_else(|| {
            Problem::Version(format!("formatters.toml: {} has no probe", self.name))
        })?;
        let out = Command::new(program).args(args).output().map_err(|error| {
            Problem::Missing(format!(
                "{} {} is not installed ({program}: {error}); install it, as \
                 bindings/generator/formatters.toml tells",
                self.name, self.version
            ))
        })?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if out.status.success() && has_version(&text, &self.version) {
            Ok(())
        } else {
            Err(Problem::Version(format!(
                "{} is not version {}, which bindings/generator/formatters.toml asks for: `{}` gives {:?}",
                self.name,
                self.version,
                self.probe.join(" "),
                text.trim()
            )))
        }
    }

    /// The text of one file in the form of the formatter. `path` is where
    /// the file goes, so the formatter finds its configuration.
    fn stdin(&self, path: &Path, text: &str) -> Result<String, String> {
        let path_text = path.display().to_string();
        let ext = path_text.rsplit('.').next().unwrap_or_default();
        let command: Vec<String> = self
            .command
            .iter()
            .map(|part| part.replace("{path}", &path_text).replace("{ext}", ext))
            .collect();
        let (program, args) = command
            .split_first()
            .ok_or_else(|| format!("formatters.toml: {} has no command", self.name))?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{}: {error}", self.name))?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| format!("{}: no standard input", self.name))?;
        let bytes = text.as_bytes().to_vec();
        // Write on another thread, so a large output does not stop the write.
        let writer = std::thread::spawn(move || input.write_all(&bytes));
        let out = child
            .wait_with_output()
            .map_err(|error| format!("{}: {error}", self.name))?;
        writer
            .join()
            .map_err(|_| format!("{}: the write failed", self.name))?
            .map_err(|error| format!("{}: {error}", self.name))?;
        if !out.status.success() {
            return Err(format!(
                "{} refused {path_text}: {}",
                self.name,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        String::from_utf8(out.stdout).map_err(|error| format!("{}: {error}", self.name))
    }

    /// The files in the form of the formatter, through a temporary folder
    /// in `folder`, or in its nearest parent that exists, so the formatter
    /// finds the configuration of the folder.
    fn in_place(&self, folder: &Path, files: &mut [(PathBuf, &mut String)]) -> Result<(), String> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let base = folder
            .ancestors()
            .find(|path| path.is_dir())
            .unwrap_or_else(|| Path::new("."));
        let scratch = base.join(format!(
            ".bigip-control-generate-{}-{}-{}",
            self.name,
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let result = self.run_in(&scratch, files);
        let _ = std::fs::remove_dir_all(&scratch);
        result
    }

    fn run_in(&self, scratch: &Path, files: &mut [(PathBuf, &mut String)]) -> Result<(), String> {
        let mut paths = Vec::with_capacity(files.len());
        for (path, text) in files.iter() {
            let target = scratch.join(path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("{}: {error}", parent.display()))?;
            }
            std::fs::write(&target, text.as_bytes())
                .map_err(|error| format!("{}: {error}", target.display()))?;
            paths.push(target);
        }
        let (program, args) = self
            .command
            .split_first()
            .ok_or_else(|| format!("formatters.toml: {} has no command", self.name))?;
        // A long list of paths runs in parts, under the limit of a command line.
        let relative: Vec<&PathBuf> = files.iter().map(|(path, _)| path).collect();
        for part in relative.chunks(400) {
            let out = Command::new(program)
                .args(args)
                .args(part)
                .current_dir(scratch)
                .output()
                .map_err(|error| format!("{}: {error}", self.name))?;
            if !out.status.success() {
                return Err(format!(
                    "{} refused the files: {}{}",
                    self.name,
                    String::from_utf8_lossy(&out.stdout).trim(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        for ((_, text), target) in files.iter_mut().zip(&paths) {
            **text = std::fs::read_to_string(target)
                .map_err(|error| format!("{}: {error}", target.display()))?;
        }
        Ok(())
    }
}

/// The files of one formatter: the path in the folder, and the text.
type Group<'f> = Vec<(PathBuf, &'f mut String)>;

/// Gives each file to the formatter of its extension. `folder` is where the
/// files go: a formatter reads its configuration from there. A file with no
/// formatter stays as it is.
///
/// # Errors
/// A formatter is missing, has another version, or refuses a file.
pub fn format(files: &mut BTreeMap<PathBuf, String>, folder: &Path) -> Result<(), String> {
    let mut groups: BTreeMap<&str, (&Formatter, Group<'_>)> = BTreeMap::new();
    for (path, text) in files.iter_mut() {
        if let Some(formatter) = of(path) {
            groups
                .entry(&formatter.name)
                .or_insert_with(|| (formatter, Vec::new()))
                .1
                .push((path.clone(), text));
        }
    }
    for (formatter, mut group) in groups.into_values() {
        formatter.ready().map_err(|problem| problem.to_string())?;
        match formatter.input {
            Input::Files => formatter.in_place(folder, &mut group)?,
            Input::Stdin => stdin_all(formatter, folder, &mut group)?,
        }
    }
    Ok(())
}

/// Formats each file of a group on its own, on as many threads as the
/// machine has.
fn stdin_all(
    formatter: &Formatter,
    folder: &Path,
    group: &mut [(PathBuf, &mut String)],
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<&mut (PathBuf, &mut String)>> = group.iter_mut().map(Mutex::new).collect();
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let errors = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads.min(slots.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(slot) = slots.get(index) else {
                        break;
                    };
                    let mut slot = slot
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let (path, text) = &mut **slot;
                    for _ in 0..formatter.passes {
                        match formatter.stdin(&folder.join(&*path), text) {
                            Ok(output) => **text = output,
                            Err(error) => {
                                errors
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .push(error);
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    let errors = errors
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_has_a_formatter_for_each_extension_once() {
        let mut seen = std::collections::BTreeSet::new();
        for formatter in formatters() {
            assert!(!formatter.command.is_empty() && !formatter.check.is_empty());
            for extension in &formatter.extensions {
                assert!(seen.insert(extension.clone()), "{extension} twice");
            }
        }
        assert_eq!(of(Path::new("a/b.d.mts")).unwrap().name, "deno");
        assert_eq!(of(Path::new("b.pyi")).unwrap().name, "ruff");
        assert!(of(Path::new("b.rbs")).is_none());
        assert!(of(Path::new("b.tcl")).is_none());
    }

    #[test]
    fn a_version_is_a_whole_word() {
        assert!(has_version("ruff 0.12.9\n", "0.12.9"));
        assert!(has_version("rustfmt 1.11.0-stable (x)", "1.11.0"));
        assert!(has_version("go version go1.27.5 darwin/arm64", "go1.27.5"));
        assert!(!has_version("ruff 10.12.9", "0.12.9"));
        assert!(!has_version("ruff 0.12.90", "0.12.9"));
    }
}
