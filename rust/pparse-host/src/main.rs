//! The command `pparse`. All of it is in the library, so that another program can have it inside.

fn main() -> std::process::ExitCode {
    pparse_host::main(std::env::args().skip(1).collect())
}
