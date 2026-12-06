use std::io;
use std::process::ExitCode;

use openremote_cli::{EnvLookup, run};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let code = runtime.block_on(run(&args, &EnvLookup::system(), &mut stdout, &mut stderr));
    ExitCode::from(code)
}
