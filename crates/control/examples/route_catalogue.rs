// SPDX-License-Identifier: MIT

//! Finds routes of iControl REST by their templates, and asks a recorded device about one of
//! them.

use std::error::Error;

use bigip_control::{
    Call, Problem,
    driver::rest::{
        RestDriver,
        routes::{InspectMethod, RouteCatalogue},
    },
    transport::{HttpExchange, HttpReply, HttpRequest},
};

// Takes the place of a device. It knows the reply to one request.
struct Fixture;

impl HttpExchange for Fixture {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "OPTIONS");
        assert_eq!(request.path, "/mgmt/tm/gtm/wideip");
        Ok(HttpReply {
            status: 404,
            headers: vec![],
            body: br#"{"code":404}"#.to_vec(),
        })
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    // The catalogue has each route of the device.
    let catalogue = RouteCatalogue::v21();
    println!("{} routes", catalogue.endpoints().len());
    // Fill in the two keys of the route. The library encodes the slash and the percent sign.
    let route = catalogue
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}")
        .ok_or("pool member route missing")?;
    let member = route
        .bind(&["/Common/app/pool", "/Common/2001:db8::1%7.443"])?
        .with_query(&[("$select", "fullPath,generation")]);
    println!("{}", member.as_str());

    // Ask for the methods of a route. This device does not have the DNS module, so the status is
    // 404.
    let wide_ip = catalogue
        .endpoint("/mgmt/tm/gtm/wideip")
        .ok_or("Wide IP route missing")?
        .bind(&[])?;
    let response = RestDriver::new(Fixture).inspect_endpoint(
        &Call::new(),
        &wide_ip,
        InspectMethod::Options,
    )?;
    println!("Recorded OPTIONS status: {}", response.status);
    Ok(())
}
