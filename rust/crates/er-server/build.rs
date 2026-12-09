//! Compile the public OpenAPI method/path set into the request-time filter.
use std::fmt::Write;
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=src/lib.rs");
    let source = fs::read_to_string("src/lib.rs")?;
    let operations = er_api_spec::public_operations(&source)?;
    let mut table = String::from("&[\n");
    for (method, path) in operations {
        writeln!(table, "    ({method:?}, {path:?}),")?;
    }
    table.push_str("]\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("customer_routes.rs"),
        table,
    )?;
    Ok(())
}
