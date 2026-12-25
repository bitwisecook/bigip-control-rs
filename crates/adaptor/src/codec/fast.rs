// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rendering of a template by FAST. AS3 deploys the result.

use bigip_application::fast::deployment::{RenderError, RenderRequest, Rendered};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::is_no_kind;
use bigip_transport::{HttpExchange, HttpRequest};

use super::rest::RestCodec;

const RENDER: &str = "/mgmt/shared/fast/render";
const TEMPLATES: &str = "/mgmt/shared/fast/templates";

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn fast_render(
        &self,
        call: &Call,
        request: &RenderRequest,
    ) -> Result<Rendered, Problem> {
        // A rendering with a parameter of IPAM has an effect, so this is first.
        let template = format!("{TEMPLATES}/{}", request.template());
        let template = self.driver.get(call, &template).map_err(source)?;
        request
            .check_template(&template)
            .map_err(|error| refused(&error))?;
        let render = |body| {
            let sent = self.driver.send_document(
                call,
                HttpRequest::new("POST", RENDER),
                body,
                &[],
                |_, _| Ok(()),
                |_| false,
            );
            sent.map(|(_, reply)| reply)
        };
        let reply = render(request.body()).map_err(source)?;
        let check = match request.check_body().map(render).transpose() {
            Err(problem) if problem.class == Class::Refused => {
                return Err(refused(&request.check_refused()));
            }
            check => check.map_err(source)?,
        };
        request
            .read(&reply, check.as_ref())
            .map_err(|error| refused(&error))
    }
}

fn refused(error: &RenderError) -> Problem {
    let (class, code) = match error {
        RenderError::Reply(_) => (Class::Integrity, "bigip.rest.reply"),
        RenderError::Ipam(_) | RenderError::Check(_) => {
            (Class::Unsupported, "bigip.fast.unsupported")
        }
        _ => (Class::Invalid, "bigip.fast.invalid"),
    };
    source(Problem::new(class, code, error.to_string()).delivered(Delivery::Answered))
}

fn source(mut problem: Problem) -> Problem {
    if is_no_kind(&problem) {
        "bigip.rest.no-kind".clone_into(&mut problem.code);
    }
    problem.source("codec:fast")
}
