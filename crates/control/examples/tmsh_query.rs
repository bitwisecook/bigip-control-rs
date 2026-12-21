// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use bigip_control::{
    Call,
    driver::{rest::RestDriver, tmsh::query::Query},
    transport::shell_over_rest::ShellOverRest,
};

mod support;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [component, names @ ..] = args.as_slice() else {
        return Err("supply a tmsh component and optionally the name of one object".into());
    };
    let query = Query::list(component.parse()?);
    let query = match names {
        [] => query,
        [name] => query.named(name),
        _ => return Err("supply at most one object name".into()),
    };
    let carrier = ShellOverRest::new(RestDriver::new(support::rest_from_env()?));
    let output = query.run(&Call::new(), &carrier)?;
    for warning in output.warnings {
        eprintln!("{warning}");
    }
    print!("{}", output.text);
    Ok(())
}
