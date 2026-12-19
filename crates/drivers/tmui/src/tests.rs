// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::Mutex;

use super::*;

/// A device that answers from a list, and records each request.
#[derive(Default)]
struct Device {
    replies: Mutex<Vec<Result<HttpReply, Problem>>>,
    seen: Mutex<Vec<HttpRequest>>,
}

impl Device {
    fn with(replies: Vec<Result<HttpReply, Problem>>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().rev().collect()),
            seen: Mutex::default(),
        }
    }
    fn seen(&self) -> Vec<HttpRequest> {
        self.seen.lock().unwrap().clone()
    }
}

impl HttpExchange for Device {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.seen.lock().unwrap().push(request.clone());
        self.replies.lock().unwrap().pop().expect("a reply")
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the fake device holds replies and errors in one list"
)]
fn reply(status: u16, headers: &[(&str, &str)], body: &str) -> Result<HttpReply, Problem> {
    Ok(HttpReply {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        body: body.as_bytes().to_vec(),
    })
}

fn logged_in() -> Result<HttpReply, Problem> {
    reply(
        302,
        &[
            (
                "Set-Cookie",
                "BIGIPAuthCookie=abc; path=/; Secure; HttpOnly",
            ),
            ("Set-Cookie", "BIGIPAuthUsernameCookie=u1; path=/; Secure"),
            ("Location", "/"),
        ],
        "",
    )
}

fn driver(device: Device) -> TmuiDriver<Device> {
    TmuiDriver::new(
        device,
        Credentials {
            user: "gui-user".into(),
            password: "dummy pass&word".into(),
        },
    )
    .with_origin("https://device.example.net/")
}

const PAGE: &str = r#"<html><body>
<div class="message"><div class="warning">Some fields below contain errors.</div></div>
<script>var x = "<form name='fake'>";</script>
<FORM method="post" name="myform" action="/tmui/Control/form">
<input name="_bufvalue" type="hidden" value="tok=" />
<input name="handler" type="hidden" value="/tmui/x/properties" />
<input type="text" name="poll_interval" value="10" />
<input type="checkbox" name="flag" value="true" checked />
<table>
<tr id="row" style="display: none;"><td>
<select name="hidden_select"><option value="A">a</option></select>
</td></tr>
<tr id="adv" style="display:none" display="advanced"><td><input name="adv" value="1"/></td></tr>
</table>
<select name="many" multiple submit="all"><option value="1" selected>one</option><option value="2">two &amp; more</option></select>
<textarea name="definition">
set x 1</textarea>
<input type="submit" name="update" value="Update" />
</FORM></body></html>"#;

#[test]
fn the_page_gives_its_forms_as_they_are() {
    let forms = html::forms(PAGE);
    assert_eq!(forms.len(), 1, "a form in a script is not a form");
    let form = &forms[0];
    assert_eq!(
        (form.name.as_str(), form.method.as_str()),
        ("myform", "post")
    );
    let names: Vec<&str> = form.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "_bufvalue",
            "handler",
            "poll_interval",
            "flag",
            "hidden_select",
            "adv",
            "many",
            "definition",
            "update"
        ]
    );
    assert!(form.field("flag").unwrap().checked);
    assert!(form.field("hidden_select").unwrap().hidden);
    assert!(!form.field("adv").unwrap().hidden, "an advanced row stays");
    assert!(!form.field("poll_interval").unwrap().hidden);
    let many = form.field("many").unwrap();
    assert!(many.multiple);
    assert_eq!(many.submit.as_deref(), Some("all"));
    assert_eq!(many.options[1].text, "two & more");
    assert!(many.options[0].selected);
    assert_eq!(form.field("definition").unwrap().value, "set x 1");
    assert_eq!(form.field("update").unwrap().kind, "submit");
    assert_eq!(html::messages(PAGE), ["Some fields below contain errors."]);
}

#[test]
fn a_login_keeps_the_session_and_names_its_referrer() {
    let device = Device::with(vec![logged_in(), reply(200, &[], PAGE)]);
    let driver = driver(device);
    let page = driver
        .page(&Call::default(), "system/sflow/type_settings.jsp?Name=http")
        .unwrap();
    assert_eq!(page.form("myform").unwrap().fields.len(), 9);
    let seen = driver.exchange().seen();
    assert_eq!(seen[0].path, LOGIN);
    assert_eq!(
        seen[0].header_value("Referer"),
        Some("https://device.example.net/tmui/login.jsp")
    );
    assert_eq!(
        String::from_utf8(seen[0].body.clone()).unwrap(),
        "username=gui-user&passwd=dummy+pass%26word"
    );
    assert_eq!(
        seen[1].path,
        "/tmui/Control/jspmap/tmui/system/sflow/type_settings.jsp?Name=http"
    );
    assert_eq!(
        seen[1].header_value("Cookie"),
        Some("BIGIPAuthCookie=abc; BIGIPAuthUsernameCookie=u1")
    );
}

#[test]
fn a_provided_login_asks_the_provider_and_keeps_no_password() {
    use bigip_call::credential::{CredentialProvider, CredentialSlot, Password};
    use std::sync::Arc;

    let provider: Arc<dyn CredentialProvider> =
        Arc::new(|_: &Call, authority: &str, user: &str| {
            assert_eq!((authority, user), ("device.example.net", "gui-user"));
            Ok(Password::new("dummy pass&word"))
        });
    let driver = TmuiDriver::provided(
        Device::with(vec![logged_in()]),
        "gui-user",
        "device.example.net",
        CredentialSlot::with(provider),
    );
    driver.login(&Call::default()).unwrap();
    assert_eq!(
        String::from_utf8(driver.exchange().seen()[0].body.clone()).unwrap(),
        "username=gui-user&passwd=dummy+pass%26word"
    );
    assert!(!format!("{driver:?}").contains("dummy pass"));

    let empty = TmuiDriver::provided(
        Device::default(),
        "gui-user",
        "device.example.net",
        CredentialSlot::default(),
    );
    let problem = empty.login(&Call::default()).unwrap_err();
    assert_eq!(problem.code, "bigip.credentials.none");
    assert_eq!(empty.exchange().seen().len(), 0);
}

#[test]
fn a_refused_or_expired_login_says_which_and_hides_the_password() {
    let refused = driver(Device::with(vec![reply(401, &[], "")]));
    let problem = refused.login(&Call::default()).unwrap_err();
    assert_eq!(
        (problem.class, problem.code.as_str()),
        (Class::Unauthenticated, "bigip.tmui.login")
    );
    assert!(!format!("{problem:?}").contains("dummy pass"));
    assert!(!format!("{refused:?}").contains("dummy pass"));
    let expired = driver(Device::with(vec![reply(
        302,
        &[(
            "Location",
            "/tmui/tmui/login/expired_password/app/index.html#/user/gui-user",
        )],
        "",
    )]));
    let problem = expired.login(&Call::default()).unwrap_err();
    assert_eq!(problem.code, "bigip.tmui.password-expired");
}

#[test]
fn a_post_sent_to_the_login_page_goes_again_after_a_new_login() {
    let device = Device::with(vec![
        logged_in(),
        reply(302, &[("Location", "/tmui/login.jsp")], ""),
        logged_in(),
        reply(200, &[], "<html>done</html>"),
    ]);
    let driver = driver(device);
    let fields = vec![
        ("handler".to_owned(), "/tmui/x".to_owned()),
        ("update".to_owned(), "Update".to_owned()),
    ];
    let page = driver.post(&Call::default(), "", &fields).unwrap();
    assert_eq!(page.status, 200);
    let seen = driver.exchange().seen();
    let posts: Vec<_> = seen.iter().filter(|r| r.path == FORM).collect();
    assert_eq!(posts.len(), 2);
    assert_eq!(
        String::from_utf8(posts[1].body.clone()).unwrap(),
        "handler=%2Ftmui%2Fx&update=Update"
    );
}

#[test]
fn a_lost_reply_of_a_post_is_never_sent_again() {
    let lost = Problem::new(Class::Unavailable, "bigip.transport.lost-reply", "lost")
        .delivered(Delivery::MaybeDelivered);
    let device = Device::with(vec![logged_in(), Err(lost)]);
    let driver = driver(device);
    let problem = driver
        .post(
            &Call::default(),
            "__source=u",
            &[("update".into(), "Update".into())],
        )
        .unwrap_err();
    assert_eq!(problem.delivery, Delivery::MaybeDelivered);
    let posts = driver
        .exchange()
        .seen()
        .iter()
        .filter(|r| r.path.starts_with(FORM))
        .count();
    assert_eq!(posts, 1);
}

#[test]
fn a_page_read_goes_again_after_a_failure() {
    let lost = Problem::new(Class::Unavailable, "bigip.transport.lost-reply", "lost")
        .delivered(Delivery::MaybeDelivered);
    let device = Device::with(vec![logged_in(), Err(lost), reply(200, &[], PAGE)]);
    let driver = driver(device);
    assert!(driver.page(&Call::default(), "x.jsp").is_ok());
}

#[test]
fn a_form_in_a_table_gets_the_fields_after_it() {
    // The parser closes a form that starts inside a table at once; a browser
    // still gives it the fields that follow, until the next form.
    let html = r#"<table><form name="a" method="post" action="/x"><tr><td>
<input name="one" value="1"></td></tr></form></table>
<form name="b"><input name="two"></form>"#;
    let forms = html::forms(html);
    let names: Vec<(&str, Vec<&str>)> = forms
        .iter()
        .map(|f| {
            (
                f.name.as_str(),
                f.fields.iter().map(|x| x.name.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(names, [("a", vec!["one"]), ("b", vec!["two"])]);
}

#[test]
fn the_links_of_a_page_come_in_order() {
    let html = r#"<table><tr><td><a href="properties.jsp?name=/Common/a&amp;x=1">a</a></td>
<td><A HREF='properties.jsp?name=/Common/b'>b</A></td><td><a name="n">no</a></td></tr></table>"#;
    assert_eq!(
        html::links(html),
        [
            "properties.jsp?name=/Common/a&x=1",
            "properties.jsp?name=/Common/b"
        ]
    );
}

#[test]
fn a_form_body_is_urlencoded() {
    let fields = [
        ("username".to_owned(), "a b".to_owned()),
        ("pass".to_owned(), "x&y=z*~".to_owned()),
    ];
    assert_eq!(body(&fields), "username=a+b&pass=x%26y%3Dz*%7E");
    assert_eq!(encode("/Common/a.b-c_d"), "%2FCommon%2Fa.b-c_d");
}

#[test]
fn the_cookie_comes_from_set_cookie() {
    assert_eq!(
        cookie("BIGIPAuthCookie=abc123; path=/; Secure; HttpOnly"),
        Some(("BIGIPAuthCookie".into(), "abc123".into()))
    );
    assert_eq!(cookie(" a = b "), Some(("a".into(), "b".into())));
    assert_eq!(cookie("no-pair"), None);
}
