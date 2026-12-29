fn main() -> std::process::ExitCode {
    match pparse_view::cli::run(std::env::args_os().skip(1).collect()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pparse-view: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
