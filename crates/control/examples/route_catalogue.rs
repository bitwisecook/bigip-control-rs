// SPDX-License-Identifier: MIT

use std::error::Error;

use bigip_control::{
    api::Api,
    http::{Method, Request, Response},
    routes::{InspectMethod, RouteCatalogue},
    transport::{self, Transport},
};

struct Fixture;

impl Transport for Fixture {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        assert_eq!(request.method(), Method::OPTIONS);
        assert_eq!(request.uri().path(), "/mgmt/tm/gtm/wideip");
        let mut response = Response::new(br#"{"code":404}"#.to_vec());
        *response.status_mut() = bigip_control::http::StatusCode::NOT_FOUND;
        Ok(response)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let catalogue = RouteCatalogue::v21();
    println!("{} routes", catalogue.endpoints().len());
    let route = catalogue
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}")
        .ok_or("pool member route missing")?;
    let member = route
        .bind(&["/Common/app/pool", "/Common/2001:db8::1%7.443"])?
        .with_query(&[("$select", "fullPath,generation")]);
    println!("{}", member.as_str());

    let wide_ip = catalogue
        .endpoint("/mgmt/tm/gtm/wideip")
        .ok_or("Wide IP route missing")?
        .bind(&[])?;
    let response = Api::new(Fixture).inspect_endpoint(&wide_ip, InspectMethod::Options)?;
    println!("Recorded OPTIONS status: {}", response.status());
    Ok(())
}
