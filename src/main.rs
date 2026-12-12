use std::{fs::File, io::BufReader, process::ExitCode};

use anyhow::Context;
use payments_engine::{
    Engine,
    csv::{ClientAccount, Transaction},
};

#[derive(thiserror::Error, Debug)]
enum AppError {
    #[error("path to the input file not specified")]
    MissingPath,
}

fn run() -> anyhow::Result<()> {
    let mut args = std::env::args_os();
    let path = args.nth(1).ok_or(AppError::MissingPath)?;
    let file = File::open(&path)
        .with_context(|| format!("cannot open file: {}", path.to_string_lossy()))?;

    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .flexible(true) // allow missing trailing comma in rows for `amount`
        .from_reader(BufReader::new(file));

    let mut engine = Engine::new();

    for transaction in reader.deserialize::<Transaction>() {
        let record = match transaction {
            Ok(tx) => tx.into_inner(),
            Err(e) => {
                eprintln!("Error parsing row: {e}");
                continue;
            }
        };

        // We ignore the errors to not stop processing; the golden example
        // shows that we're expected to do that and present a full output
        let _ = engine.process(record);
    }

    let mut writer = csv::WriterBuilder::new().from_writer(std::io::stdout());
    for (client, account) in engine.account_entries() {
        writer.serialize(ClientAccount::from((*client, account)))?;
    }

    Ok(())
}

fn main() -> ExitCode {
    // We use explicit reporting with nicer `Display` via thiserror, as the
    // default `Termination` trait uses only `Debug`
    match run() {
        Ok(..) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
