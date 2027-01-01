// SPDX-License-Identifier: MIT

//! Sends one request that only reads to a route of iControl REST, and shows the reply as it
//! arrives.

use std::{
    env,
    error::Error,
    io::{self, Write},
    path::PathBuf,
};

use bigip_control::{
    Call,
    driver::rest::{
        Credentials, RestDriver, Session,
        routes::{InspectMethod, RouteCatalogue},
    },
    http::StatusCode,
    transport::https::{CaCertificates, Https, Options},
};

fn main() -> Result<(), Box<dyn Error>> {
    // The user gives a method, a route, the keys of the route and the query.
    let args: Vec<_> = env::args().skip(1).collect();
    let [verb, template, options @ ..] = args.as_slice() else {
        return Err(
            "usage: inspect_rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]".into(),
        );
    };
    let method: InspectMethod = verb.parse()?;
    // The catalogue has each route of the device. A route that is not in it is an error.
    let catalogue = RouteCatalogue::v21();
    let route = catalogue
        .endpoint(template)
        .ok_or("unknown route template")?;
    // The query comes after `--`, as pairs of a name and a value.
    let split = options.iter().position(|part| part == "--");
    let keys: Vec<_> = options[..split.unwrap_or(options.len())]
        .iter()
        .map(String::as_str)
        .collect();
    let query = split.map_or(&[][..], |index| &options[index + 1..]);
    let query = query
        .iter()
        .map(|pair| {
            pair.split_once('=')
                .ok_or("query arguments must be NAME=VALUE")
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The library puts the keys in the route, and it encodes them.
    let bound = route.bind(&keys)?.with_query(&query);

    // Connect with HTTPS. Make sure that the certificate of the device is good, except in a local
    // test.
    let host = env::var("BIGIP_HOST")?;
    let port = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse::<u16>())?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let authority = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    // The certificate authority of your company or lab, if it is not a public one.
    let ca_file = env::var_os("BIGIP_CA_FILE").map(PathBuf::from);
    let https = Https::new(
        &authority,
        &Options {
            verify_tls,
            ca: CaCertificates::from_options(ca_file.as_deref(), None)?,
            ..Options::default()
        },
    )?;
    let driver = RestDriver::new(Session::new(
        https,
        Credentials::Basic {
            user: env::var("BIGIP_USERNAME")?,
            password: env::var("BIGIP_PASSWORD")?,
        },
    ));
    // Send the request. Then show the status, the headers and the body, and keep each byte.
    let response = driver.inspect_endpoint(&Call::new(), &bound, method)?;
    let mut output = io::stdout().lock();
    writeln!(output, "HTTP {}", StatusCode::from_u16(response.status)?)?;
    for (name, value) in &response.headers {
        write!(output, "{name}: ")?;
        let bytes = value
            .chars()
            .map(|character| u8::try_from(u32::from(character)))
            .collect::<Result<Vec<_>, _>>()?;
        output.write_all(&bytes)?;
        writeln!(output)?;
    }
    writeln!(output)?;
    output.write_all(&response.body)?;
    Ok(())
}
