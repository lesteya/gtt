use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use gitea::git::Git;

#[derive(Parser)]
#[command(
    name = "gitea",
    version,
    about = "Терминальный git-клиент с графом коммитов"
)]
struct Cli {
    /// Каталог репозитория (по умолчанию текущий)
    #[arg(short = 'C', global = true, value_name = "DIR")]
    dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Дерево текущих изменений и создание коммита
    Commit,
    /// Служебные команды для проверки
    #[command(hide = true)]
    Debug {
        #[command(subcommand)]
        cmd: DebugCmd,
    },
}

#[derive(Subcommand)]
enum DebugCmd {
    /// Символьный граф раскладки
    Layout {
        /// Сколько строк вывести
        #[arg(long)]
        max: Option<usize>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("gitea: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let dir = match cli.dir {
        Some(dir) => dir,
        None => std::env::current_dir().context("не удалось определить текущий каталог")?,
    };
    let git = Git::discover(&dir)?;
    match cli.command {
        None => println!("лог: {}", git.root().display()),
        Some(Cmd::Commit) => println!("commit: {}", git.root().display()),
        Some(Cmd::Debug { cmd }) => match cmd {
            DebugCmd::Layout { max } => print!("{}", gitea::debug::layout_text(&git, max)?),
        },
    }
    Ok(())
}
