// SPDX-License-Identifier: MIT

use std::{error::Error, io};

use bigip_control::routes::RouteCatalogue;

fn main() -> Result<(), Box<dyn Error>> {
    let catalogue = RouteCatalogue::v21();
    for line in io::stdin().lines() {
        let line = line?;
        let mut fields = line.split('\t');
        let template = fields.next().ok_or("missing route template")?;
        let parameters: Vec<_> = fields.collect();
        let route = catalogue
            .endpoint(template)
            .ok_or("unknown route template")?;
        println!("{}", route.bind(&parameters)?.as_str());
    }
    Ok(())
}
