// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The `/mgmt/tm/asm` routes of the WAF service through any device shell: a
//! carrier of the iControl REST driver that a profile selects for these
//! routes only. It refuses every other route without a send.
//!
//! A short Perl script goes with each command, so nothing is installed on the
//! device. It uses the client library of the WAF config server, which the
//! device has, and sends each request straight to the config server on this
//! device. The requests do not go through the web server, so its rate limits
//! do not apply. Only an administrator has a device shell.
//!
//! One shell command sends a batch. The script writes one reply for each
//! request, and stops at the first failure, so the replies show how far the
//! batch went.

use base64::Engine as _;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, ShellCarrier, ShellRequest};
use serde_json::{Value, json};

const CLIENT: &str = include_str!("client.pl");

/// The routes of the WAF service.
pub const ROUTES: &str = "/mgmt/tm/asm";

/// True for a path of the WAF service, with or without a query.
#[must_use]
pub fn carries(path: &str) -> bool {
    path.strip_prefix(ROUTES)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
}

/// The routes of the WAF service through a device shell.
#[derive(Debug)]
pub struct AsmShell<S> {
    shell: S,
    user: String,
}

impl<S: ShellCarrier> AsmShell<S> {
    /// A carrier over the shell, for the account of the shell.
    pub fn new(shell: S, user: impl Into<String>) -> Self {
        Self {
            shell,
            user: user.into(),
        }
    }

    /// The shell carrier.
    pub fn shell(&self) -> &S {
        &self.shell
    }
}

/// The command line: the script goes as base64, so it needs no quotes of its
/// own.
fn command(user: &str) -> String {
    let script = base64::engine::general_purpose::STANDARD.encode(CLIENT);
    let user = format!("'{}'", user.replace('\'', r"'\''"));
    format!("perl -MMIME::Base64 -e 'eval decode_base64($ARGV[0]); die $@ if $@' {script} {user}")
}

fn incomplete(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.transport.asm-shell", message)
        .delivered(Delivery::MaybeDelivered)
}

/// Reads the replies. The request after the last reply possibly reached the
/// service, and the requests after it did not.
fn replies(output: &[u8], sent: usize) -> Result<Vec<HttpReply>, Problem> {
    let mut replies = Vec::new();
    for line in output
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let value: Value = serde_json::from_slice(line)
            .map_err(|_| incomplete("a reply of the WAF script is not JSON"))?;
        if let Some(error) = value["error"].as_str() {
            return Err(incomplete(&format!(
                "request {} of the batch failed in the WAF client: {error}",
                replies.len() + 1
            )));
        }
        let status = value["status"]
            .as_u64()
            .and_then(|status| u16::try_from(status).ok())
            .ok_or_else(|| incomplete("a reply of the WAF script has no status"))?;
        let body = base64::engine::general_purpose::STANDARD
            .decode(value["body"].as_str().unwrap_or_default())
            .map_err(|_| incomplete("a reply of the WAF script has a damaged body"))?;
        replies.push(HttpReply {
            status,
            headers: vec![],
            body,
        });
    }
    if replies.len() < sent {
        return Err(incomplete(&format!(
            "the WAF script stopped after {} of {sent} requests",
            replies.len()
        )));
    }
    Ok(replies)
}

impl<S: ShellCarrier> HttpExchange for AsmShell<S> {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut replies = self.batch(call, std::slice::from_ref(request))?;
        Ok(replies.remove(0))
    }

    fn batch(&self, call: &Call, requests: &[HttpRequest]) -> Result<Vec<HttpReply>, Problem> {
        if requests.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(other) = requests.iter().find(|r| !carries(&r.path)) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.transport.asm-shell-route",
                format!(
                    "asm over shell carries only the {ROUTES} routes, not {}",
                    other.path.split('?').next().unwrap_or_default()
                ),
            )
            .delivered(Delivery::NotSent));
        }
        let mut input = String::new();
        for request in requests {
            let body = (!request.body.is_empty())
                .then(|| String::from_utf8_lossy(&request.body).into_owned());
            let line = json!({
                "method": request.method,
                "path": request.path,
                "body": body,
            });
            input.push_str(&line.to_string());
            input.push('\n');
        }
        let reply = self
            .shell
            .run(call, &ShellRequest::new(command(&self.user)).input(input))?
            .finished()?;
        if reply.exit != Some(0) && reply.stdout.is_empty() {
            let text = String::from_utf8_lossy(if reply.stderr.is_empty() {
                &reply.stdout
            } else {
                &reply.stderr
            });
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.asm-shell",
                format!(
                    "the WAF script did not start: {}",
                    text.trim().chars().take(512).collect::<String>()
                ),
            )
            .delivered(Delivery::Answered));
        }
        replies(&reply.stdout, requests.len())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use bigip_transport::ShellReply;

    use super::*;

    /// A stand-in for the client library of the device. It answers each
    /// request with its method and path, and fails on a path that ends in
    /// `/fail`.
    const STUB: &str = r#"
package F5::ASMConfig::EasyClient;
sub new {
    my ($class, %args) = @_;
    die "no user" unless $args{username};
    die "one partition" unless ($args{partition} // "") eq "[All]";
    bless { session => 1 }, $class
}
sub rest_request {
    my ($self, $session, $flags, $request) = @_;
    die "the config server is down\n" if $request->{rest_path} =~ m{/fail$};
    die { rest_code => 404, error_message => "Could not find it" } if $request->{rest_path} =~ m{/missing$};
    my $query = join "&", map { "$_=$request->{rest_parameters}{$_}" } sort keys %{ $request->{rest_parameters} };
    return { response_code => 201, response_body => "$request->{rest_method} $request->{rest_path}" . ($query ? "?$query" : "") . " " . ($request->{rest_body} // "") };
}
package F5::ASMConfig::CallFlags;
sub new { bless {}, shift }
package F5::ASMConfig::RestRequest;
sub new { my ($class, $fields) = @_; bless { %$fields }, $class }
1;
"#;

    /// Runs the command with the local shell and Perl, and the stand-in
    /// library.
    struct LocalShell {
        library: PathBuf,
        commands: Mutex<Vec<String>>,
    }

    impl LocalShell {
        fn new() -> Self {
            // Tests run in parallel, and each shell deletes its own library.
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!("bigip-asm-shell-{}-{next}", std::process::id());
            let library = std::env::temp_dir().join(name);
            std::fs::create_dir_all(library.join("F5/ASMConfig")).unwrap();
            std::fs::write(library.join("F5/ASMConfig/EasyClient.pm"), STUB).unwrap();
            Self {
                library,
                commands: Mutex::default(),
            }
        }
    }

    impl Drop for LocalShell {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.library);
        }
    }

    impl ShellCarrier for LocalShell {
        fn run(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
            use std::io::Write as _;
            self.commands.lock().unwrap().push(request.command.clone());
            let mut child = std::process::Command::new("bash")
                .args(["-c", &request.command])
                .env("PERL5LIB", &self.library)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(request.input.as_deref().unwrap_or_default())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            Ok(ShellReply {
                stdout: output.stdout,
                stderr: output.stderr,
                exit: output.status.code(),
            })
        }
    }

    #[test]
    fn a_batch_goes_in_one_command_and_each_request_has_its_reply() {
        let asm = AsmShell::new(LocalShell::new(), "admin");
        let call = Call::new();
        let replies = asm
            .batch(
                &call,
                &[
                    HttpRequest::new("GET", "/mgmt/tm/asm/policies"),
                    HttpRequest::new("POST", "/mgmt/tm/asm/policies/abc/urls")
                        .json(r#"{"name":"/it's","protocol":"http"}"#),
                ],
            )
            .unwrap();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0].status, 201);
        assert_eq!(replies[0].body, b"GET /mgmt/tm/asm/policies ");
        assert_eq!(
            String::from_utf8_lossy(&replies[1].body),
            r#"POST /mgmt/tm/asm/policies/abc/urls {"name":"/it's","protocol":"http"}"#
        );
        assert_eq!(asm.shell().commands.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_query_goes_apart_and_a_refusal_of_the_service_is_a_reply() {
        let asm = AsmShell::new(LocalShell::new(), "admin");
        let replies = asm
            .batch(
                &Call::new(),
                &[
                    HttpRequest::new(
                        "GET",
                        "/mgmt/tm/asm/policies?%24filter=fullPath%20eq%20%27%2FP%2Fwp%27&%24top=5",
                    ),
                    HttpRequest::new("GET", "/mgmt/tm/asm/policies/missing"),
                    HttpRequest::new("GET", "/mgmt/tm/asm/policies"),
                ],
            )
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&replies[0].body),
            "GET /mgmt/tm/asm/policies?$filter=fullPath eq '/P/wp'&$top=5 "
        );
        assert_eq!(replies[1].status, 404);
        let refusal: Value = serde_json::from_slice(&replies[1].body).unwrap();
        assert_eq!(refusal["message"], "Could not find it");
        // The batch goes on after a refusal.
        assert_eq!(replies[2].status, 201);
    }

    #[test]
    fn a_failure_in_the_batch_is_in_doubt_and_names_the_request() {
        let asm = AsmShell::new(LocalShell::new(), "admin");
        let problem = asm
            .batch(
                &Call::new(),
                &[
                    HttpRequest::new("GET", "/mgmt/tm/asm/policies"),
                    HttpRequest::new("POST", "/mgmt/tm/asm/tasks/fail"),
                    HttpRequest::new("GET", "/mgmt/tm/asm/policies"),
                ],
            )
            .unwrap_err();
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
        assert!(problem.message.contains("request 2"), "{}", problem.message);
    }

    #[test]
    fn a_route_outside_the_waf_service_is_refused_without_a_send() {
        let asm = AsmShell::new(LocalShell::new(), "admin");
        let problem = asm
            .batch(
                &Call::new(),
                &[
                    HttpRequest::new("GET", "/mgmt/tm/asm/policies"),
                    HttpRequest::new("GET", "/mgmt/tm/ltm/pool"),
                ],
            )
            .unwrap_err();
        assert_eq!(problem.delivery, Delivery::NotSent);
        assert_eq!(problem.class, Class::Unsupported);
        assert!(asm.shell().commands.lock().unwrap().is_empty());
        assert!(carries("/mgmt/tm/asm?x=1") && !carries("/mgmt/tm/asmx"));
    }

    #[test]
    fn a_script_that_does_not_start_is_answered() {
        // Without the library, Perl stops before it reads a request.
        struct NoLibrary;
        impl ShellCarrier for NoLibrary {
            fn run(&self, _: &Call, _: &ShellRequest) -> Result<ShellReply, Problem> {
                Ok(ShellReply {
                    stdout: vec![],
                    stderr: b"Can't locate F5/ASMConfig/EasyClient.pm in @INC".to_vec(),
                    exit: Some(2),
                })
            }
        }
        let problem = AsmShell::new(NoLibrary, "admin")
            .exchange(
                &Call::new(),
                &HttpRequest::new("GET", "/mgmt/tm/asm/policies"),
            )
            .unwrap_err();
        assert_eq!(problem.delivery, Delivery::Answered);
        assert!(problem.message.contains("did not start"));
    }
}
