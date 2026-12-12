use std::{env, fs::File, io};

use anyhow::Context;

fn main() -> anyhow::Result<()> {
    let path = env::args_os()
        .nth(1)
        .context("path to the input file not specified")?;
    let file = File::open(&path)
        .with_context(|| format!("cannot open file: {}", path.to_string_lossy()))?;

    payments_engine::run(file, io::stdout().lock(), io::stderr().lock())?;

    Ok(())
}
