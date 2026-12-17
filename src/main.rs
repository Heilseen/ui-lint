mod browser;
mod mcp;
mod rules;
mod types;

use clap::{Parser, Subcommand, ValueEnum};
use std::process::ExitCode;
use types::{Error, Report, Viewport};

/// Geometric/visual UI audit for AI agents: no screenshots, just JSON.
///
/// Exit codes: 0 = no errors, 1 = issues with severity "error", 2 = tool failure.
#[derive(Parser)]
#[command(
    name = "ui-lint",
    version,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Page to audit, e.g. http://localhost:3000 or file:///abs/path.html
    #[arg(required = true)]
    url: Option<String>,

    /// Comma-separated WIDTHxHEIGHT list.
    #[arg(long, value_delimiter = ',', default_value = DEFAULT_VIEWPORTS)]
    viewports: Vec<Viewport>,

    /// Pretty-print JSON output.
    #[arg(long)]
    pretty: bool,

    /// Output format.
    #[arg(long, value_enum, default_value_t = Format::Json)]
    format: Format,
}

pub const DEFAULT_VIEWPORTS: &str = "390x844,1440x900";

#[derive(Subcommand)]
enum Command {
    /// Run an MCP server on stdio exposing the `audit_url` tool.
    Mcp,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Json,
    Text,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Some(Command::Mcp) = cli.command {
        return match mcp::serve().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{}", serde_json::json!({ "error": format!("stdio: {e}") }));
                ExitCode::from(2)
            }
        };
    }
    let url = cli.url.clone().unwrap_or_default(); // required by clap without a subcommand
    match audit(&url, &cli.viewports).await {
        Ok(report) => {
            print_report(&report, &cli);
            if report.summary.errors > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("{}", e.to_json());
            ExitCode::from(2)
        }
    }
}

/// Audits `url` at each viewport. Shared by the CLI and the MCP tool.
pub async fn audit(url: &str, viewports: &[Viewport]) -> Result<Report, Error> {
    let session = browser::Session::launch().await?;
    let mut issues = Vec::new();
    let mut result = Ok(());
    for &vp in viewports {
        match session.inspect(url, vp).await {
            Ok(snap) => issues.extend(rules::evaluate(&snap, &vp.to_string())),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    session.close().await;
    result.map(|()| Report::new(url.to_string(), issues))
}

fn print_report(report: &Report, cli: &Cli) {
    match cli.format {
        Format::Json if cli.pretty => {
            println!(
                "{}",
                serde_json::to_string_pretty(report).unwrap_or_default()
            )
        }
        Format::Json => println!("{}", serde_json::to_string(report).unwrap_or_default()),
        Format::Text => {
            for i in &report.issues {
                println!(
                    "{} {} {} {} :: {}",
                    i.severity, i.viewport, i.rule, i.selector, i.detail
                );
            }
            println!(
                "{}: {} errors, {} warnings",
                report.url, report.summary.errors, report.summary.warnings
            );
        }
    }
}
