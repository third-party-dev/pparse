#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    let mut source = pparse_source_process::Processes::default();
    match pparse_platform::source::serve(&mut source, std::io::stdin(), std::io::stdout()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("this source is only for Linux");
    std::process::ExitCode::FAILURE
}
