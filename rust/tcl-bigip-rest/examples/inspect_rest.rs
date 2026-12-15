// SPDX-License-Identifier: MIT

use std::{
    env,
    error::Error,
    io::{self, Write},
};

use tcl_bigip_rest::{
    managed::{ReadConnection, ReadSession},
    routes::{InspectMethod, RouteCatalog},
};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [verb, template, options @ ..] = args.as_slice() else {
        return Err(
            "usage: inspect_rest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]".into(),
        );
    };
    let method = match verb.as_str() {
        "GET" => InspectMethod::Get,
        "HEAD" => InspectMethod::Head,
        "OPTIONS" => InspectMethod::Options,
        _ => return Err(format!("invalid inspection method: {verb}").into()),
    };
    let catalogue = RouteCatalog::v21();
    let route = catalogue
        .endpoint(template)
        .ok_or("unknown route template")?;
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
    let bound = route.bind(&keys)?.with_query(&query);

    let host = env::var("BIGIP_HOST")?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let session = ReadSession::open(ReadConnection::Rest {
        host,
        username: env::var("BIGIP_USERNAME")?,
        password: env::var("BIGIP_PASSWORD")?,
        port: env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?,
        verify_tls,
        timeout_seconds: 30.0,
        tmsh: false,
    })?;
    let response = session.inspect_endpoint(&bound, method)?;
    let mut output = io::stdout().lock();
    writeln!(output, "HTTP {}", response.status())?;
    for (name, value) in response.headers() {
        write!(output, "{name}: ")?;
        output.write_all(value.as_bytes())?;
        writeln!(output)?;
    }
    writeln!(output)?;
    output.write_all(response.body())?;
    Ok(())
}
