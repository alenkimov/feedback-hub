use clap::Parser;
use feedback_hub_lib::cli::{run_cli_command, Cli, Commands};
use feedback_hub_lib::run_tray_app;
use tracing_subscriber::EnvFilter;

#[cfg(windows)]
fn detach_console_for_tray() {
    extern "system" {
        fn FreeConsole() -> i32;
    }
    // Only detached when entering GUI Tray mode so CLI subcommands keep native stdout/stderr pipes.
    unsafe {
        let _ = FreeConsole();
    }
}

#[cfg(not(windows))]
fn detach_console_for_tray() {}

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();

    let cli = Cli::parse();
    let res = match cli.command {
        None | Some(Commands::Tray) => {
            detach_console_for_tray();
            run_tray_app()
        }
        Some(cmd) => run_cli_command(cmd),
    };

    if let Err(err) = res {
        eprintln!("Ошибка: {err:#}");
        std::process::exit(1);
    }
}
