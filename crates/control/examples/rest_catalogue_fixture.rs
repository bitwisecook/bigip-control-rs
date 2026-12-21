// SPDX-License-Identifier: MIT

use std::{error::Error, io};

use bigip_control::driver::rest::routes::RouteCatalogue;

fn main() -> Result<(), Box<dyn Error>> {
    let catalogue = RouteCatalogue::v21();
    // Each line of the input is one row of tab-separated values, without quotes.
    let mut rows = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .has_headers(false)
        .quoting(false)
        .flexible(true)
        .from_reader(io::stdin());
    for row in rows.records() {
        let row = row?;
        let mut fields = row.iter();
        let template = fields.next().ok_or("missing route template")?;
        let parameters: Vec<_> = fields.collect();
        let route = catalogue
            .endpoint(template)
            .ok_or("unknown route template")?;
        println!("{}", route.bind(&parameters)?.as_str());
    }
    Ok(())
}
