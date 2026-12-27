fn main() -> std::process::ExitCode {
    let mut source = pparse_source_dump::Dump::default();
    match pparse_platform::source::serve(&mut source, std::io::stdin(), std::io::stdout()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}
