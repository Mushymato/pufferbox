use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::{BufRead, BufReader, PipeReader, Write},
    path::Path,
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use pufferbox::{SandboxArg, SandboxCommand, SandboxEnv, SandboxStdio};
use tracing::info;

#[cfg(windows)]
const PASSTHROUGH_ENVIRONMENT: &[&str] = &[
    "COMPUTERNAME",
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "HOSTNAME",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "PROCESSOR_LEVEL",
    "PROCESSOR_REVISION",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "PUBLIC",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "USERDOMAIN",
    "APPDATA",
    "LOCALAPPDATA",
    "ALLUSERSPROFILE",
    "PATH",
    "PATHEXT",
    "COMMONPROGRAMFILES",
    "COMSPEC",
    "DRIVERDATA",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "PROCESSOR_LEVEL",
    "SESSIONNAME",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
    "TEMP",
];

#[cfg(target_os = "macos")]
const PASSTHROUGH_ENVIRONMENT: &[&str] = &[
    "PATH",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_ADDRESS",
    "LC_COLLATE",
    "LC_CTYPE",
    "LC_IDENTIFICATION",
    "LC_MEASUREMENT",
    "LC_MESSAGES",
    "LC_MONETARY",
    "LC_NAME",
    "LC_NUMERIC",
    "LC_PAPER",
    "LC_TELEPHONE",
    "LC_TIME",
];

#[cfg(target_os = "linux")]
const PASSTHROUGH_ENVIRONMENT: &[&str] = &[
    "PATH",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_ADDRESS",
    "LC_COLLATE",
    "LC_CTYPE",
    "LC_IDENTIFICATION",
    "LC_MEASUREMENT",
    "LC_MESSAGES",
    "LC_MONETARY",
    "LC_NAME",
    "LC_NUMERIC",
    "LC_PAPER",
    "LC_TELEPHONE",
    "LC_TIME",
    "GDMSESSION",
    "DESKTOP_SESSION",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XAUTHORITY",
    "XDG_SESSION_TYPE",
    "PIPEWIRE_REMOTE",
    "PULSE_SERVER",
    "TZ",
    "DRI_PRIME",
    "MESA_LOADER_DRIVER_OVERRIDE",
    "MESA_VK_DEVICE_SELECT",
    "MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE",
    "LIBGL_ALWAYS_SOFTWARE",
    "__GLX_VENDOR_LIBRARY_NAME",
    "__NV_PRIME_RENDER_OFFLOAD",
    "__NV_PRIME_RENDER_OFFLOAD_PROVIDER",
    "__VK_LAYER_NV_optimus",
    "__GL_THREADED_OPTIMIZATIONS",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LAYER_PATH",
    "VK_LOADER_DRIVERS_SELECT",
    "VK_LOADER_DRIVERS_DISABLE",
    "FREETYPE_PROPERTIES",
    "ALSOFT_DRIVERS",
    "SDL_AUDIODRIVER",
    "GLFW_IM_MODULE",
    "XMODIFIERS",
    "SDL_IM_MODULE",
    "STEAM_HOME",
];

#[derive(Debug, clap::Parser)]
struct Cli {
    // #[arg(long, value_name = "PATH")]
    // read: Vec<PathBuf>,
    // #[arg(long, value_name = "PATH")]
    // write: Vec<PathBuf>,
    // #[arg(long, value_name = "PATH")]
    // cwd: Option<PathBuf>,
    game: PathBuf,
    smapi: PathBuf,
    mods: PathBuf,
    appdata: PathBuf,
    localshare: Option<PathBuf>,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<OsString>,
}

fn traverse_mod_dirs(dir: &PathBuf, read_write: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                traverse_mod_dirs(&path, read_write)?;
                read_write.push(path);
            }
        }
    }
    Ok(())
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

    let mut command = SandboxCommand::default();
    command.executable = cli.smapi;
    command.args = cli.args.into_iter().map(SandboxArg::from).collect();
    command.read_only_paths = {
        let read_only = Vec::from([cli.game.clone()]);
        read_only
    };
    command.read_write_paths = {
        let mut read_write = Vec::from([cli.mods.clone()]);
        traverse_mod_dirs(&cli.mods, &mut read_write).ok();
        read_write.push(cli.appdata.clone());
        read_write.push(Path::new(&cli.game).join("Saves"));
        read_write.push(Path::new(&cli.game).join("smapi-internal"));
        if let Some(localshare) = cli.localshare {
            read_write.push(Path::new(&localshare).join("Screenshots"));
            read_write.push(Path::new(&localshare).join("DisconnectLogs"));
            read_write.push(localshare);
        }
        read_write
    };
    command.working_directory = Option::from(cli.appdata);
    command.allow_network = true;
    command.die_with_parent = true;
    command.stdin = SandboxStdio::Inherit;
    command.stdout = SandboxStdio::Pipe;
    command.stderr = SandboxStdio::Pipe;
    command.passthrough_environment = PASSTHROUGH_ENVIRONMENT
        .iter()
        .map(|s| SandboxArg::from(*s))
        .collect();
    command.extra_environment = {
        let mut extra_environment = BTreeMap::new();
        if let Some(home) = std::env::home_dir() {
            extra_environment.insert("HOME".into(), home.into());
        }
        extra_environment
    };
    command.app_container_name = "Pufferbox".into();
    command.app_container_description = "SMAPI Sandbox".into();

    let mut child = env
        .spawn(command)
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
