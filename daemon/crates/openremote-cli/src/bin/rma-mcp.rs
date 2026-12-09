use std::process::ExitCode;

use clap::Parser;
use openremote_cli::{EnvLookup, StandaloneMcpCli, run_stdio_server};

fn main() -> ExitCode {
    let code = std::thread::Builder::new()
        .name("rma-mcp-main".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let parsed = StandaloneMcpCli::parse();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .thread_stack_size(8 * 1024 * 1024)
                .enable_all()
                .build()
                .expect("tokio runtime");
            runtime.block_on(Box::pin(run_stdio_server(
                parsed.args,
                &EnvLookup::system(),
            )))
        })
        .expect("spawn rma-mcp main thread")
        .join()
        .expect("rma-mcp main thread panicked");
    ExitCode::from(code)
}
