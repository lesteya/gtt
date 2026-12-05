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

    /// Граф: auto — картинками в терминалах с Kitty graphics, иначе символами
    #[arg(long, global = true, env = "GITEA_GRAPH", default_value = "auto")]
    graph: gitea::term::probe::GraphMode,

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
    /// PNG со строками графа, сложенными друг под другом
    GraphPng {
        /// Первая строка
        #[arg(long, default_value_t = 0)]
        start: usize,
        /// Сколько строк
        #[arg(long, default_value_t = 40)]
        rows: usize,
        /// Размер клетки в пикселях
        #[arg(long, default_value = "16x34", value_parser = gitea::debug::parse_cell)]
        cell: gitea::graph::raster::CellSize,
        /// Увеличение без сглаживания
        #[arg(long, default_value_t = 1)]
        zoom: u32,
        /// Файл PNG
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Строки графа с Kitty-плейсхолдерами прямо в терминал
    GraphDemo {
        /// Сколько строк (по умолчанию — по высоте окна)
        #[arg(long)]
        rows: Option<usize>,
        /// Не ждать Enter и не удалять картинки
        #[arg(long)]
        keep: bool,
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
        None => gitea::ui::app::run_log(git, cli.graph)?,
        Some(Cmd::Commit) => println!("commit: {}", git.root().display()),
        Some(Cmd::Debug { cmd }) => match cmd {
            DebugCmd::Layout { max } => print!("{}", gitea::debug::layout_text(&git, max)?),
            DebugCmd::GraphPng {
                start,
                rows,
                cell,
                zoom,
                output,
            } => gitea::debug::graph_png(&git, start, rows, cell, zoom, &output)?,
            DebugCmd::GraphDemo { rows, keep } => gitea::debug::graph_demo(&git, rows, keep)?,
        },
    }
    Ok(())
}
