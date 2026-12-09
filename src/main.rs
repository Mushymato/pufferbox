use std::{
    io::{BufRead, BufReader, PipeReader, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use pufferbox::{SandboxEnv, smapi_process::make_smapi_command};
use tokio::task::JoinSet;
use tracing::info;

#[derive(Debug, clap::Parser)]
struct Cli {
    game: PathBuf,
    smapi: PathBuf,
    mods: PathBuf,
    appdata: PathBuf,
    localshare: Option<PathBuf>,
}

async fn piping<W>(pipe: PipeReader, make_output: fn() -> W) -> std::io::Result<()>
where
    W: Write + 'static,
{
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
}

fn forward_pipe<W>(
    set: &mut JoinSet<std::io::Result<()>>,
    pipe: PipeReader,
    make_output: fn() -> W,
) -> ()
where
    W: Write + 'static,
{
    set.spawn(piping(pipe, make_output));
}

#[tokio::main]
async fn main() -> Result<()> {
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

    let mut stdpipe = JoinSet::new();

    forward_pipe(
        &mut stdpipe,
        child.stdout.take().expect("we set `stdout` to `Pipe`"),
        || std::io::stdout().lock(),
    );
    forward_pipe(
        &mut stdpipe,
        child.stderr.take().expect("we set `stderr` to `Pipe`"),
        || std::io::stderr().lock(),
    );

    let status = child
        .wait()
        .await
        .context("waiting for process in sandbox")?;

    stdpipe.join_all().await;

    ensure!(status.success(), "sandboxed process exited with {status}");

    Ok(())
}
