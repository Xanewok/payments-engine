use std::{fs::File, io, process::ExitCode};

#[derive(thiserror::Error, Debug)]
enum AppError {
    #[error("path to the input file not specified")]
    MissingPath,
    #[error("file open error")]
    FileOpenError(#[from] io::Error),
}

fn run() -> Result<(), AppError> {
    let mut args = std::env::args_os();
    let path = args.nth(1).ok_or(AppError::MissingPath)?;
    let file = File::open(path)?;

    todo!()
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
