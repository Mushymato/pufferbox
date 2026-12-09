use std::{
    io::{BufRead, BufReader, PipeReader, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use pufferbox::{SandboxEnv, smapi_process::make_smapi_command};
use tracing::info;

#[derive(Debug, clap::Parser)]
struct Cli {
    game: PathBuf,
    smapi: PathBuf,
    mods: PathBuf,
    appdata: PathBuf,
    localshare: Option<PathBuf>,
}

fn forward_pipe<W>(
    pipe: PipeReader,
    make_output: fn() -> W,
) -> tokio::task::JoinHandle<std::io::Result<()>>
where
    W: Write + 'static,
{
    tokio::task::spawn_blocking(move || {
        let mut output = make_output();
        let mut reader = BufReader::new(pipe);
        let mut line = String::new();

        while reader.read_line(&mut line)? != 0 {
            write!(output, "🐡| {line}")?;
            if !line.ends_with('\n') {
                writeln!(output)?;
            }
            output.flush()?;
            line.clear();
        }

        Ok(())
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    if pufferbox::helper::run_default()? {
        return Ok(());
    }
    let cli = <Cli as clap::Parser>::parse();
    tracing_subscriber::fmt().init();

    let env = SandboxEnv::new()
        .await
        .context("creating sandbox environment")?;
    info!("using environment {env:?}");

    let mut child = env
        .spawn(make_smapi_command(
            cli.game,
            cli.smapi,
            cli.mods,
            cli.appdata,
            cli.localshare,
        ))
        .await
        .context("spawning process in sandbox")?;

    let stdout = forward_pipe(
        child.stdout.take().expect("we set `stdout` to `Pipe`"),
        || std::io::stdout().lock(),
    );
    let stderr = forward_pipe(
        child.stderr.take().expect("we set `stderr` to `Pipe`"),
        || std::io::stderr().lock(),
    );

    let status = child
        .wait()
        .await
        .context("waiting for process in sandbox")?;

    stdout
        .await
        .context("joining stdout reader task")?
        .context("forwarding sandboxed process stdout")?;
    stderr
        .await
        .context("joining stderr reader task")?
        .context("forwarding sandboxed process stderr")?;

    ensure!(status.success(), "sandboxed process exited with {status}");

    Ok(())
}
