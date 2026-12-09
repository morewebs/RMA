use std::io::{self, IsTerminal};
use std::process::ExitCode;

use openremote_cli::{EnvLookup, run_cli};

fn main() -> ExitCode {
    let code = std::thread::Builder::new()
        .name("openremote-main".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .thread_stack_size(8 * 1024 * 1024)
                .enable_all()
                .build()
                .expect("tokio runtime");
            let is_tty = io::stdout().is_terminal();
            // Do not hold `stdout().lock()` across the runtime: `openremote mcp`
            // hands stdio to `tokio::io::stdout()`, which locks the same mutex.
            let mut stdout = io::stdout();
            let mut stderr = io::stderr();
            runtime.block_on(Box::pin(run_cli(
                "openremote",
                &args,
                &EnvLookup::system(),
                is_tty,
                &mut stdout,
                &mut stderr,
            )))
        })
        .expect("spawn openremote main thread")
        .join()
        .expect("openremote main thread panicked");
    ExitCode::from(code)
}
