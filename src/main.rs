mod browser;
mod rules;
mod types;

use clap::{Parser, ValueEnum};
use std::process::ExitCode;
use types::{Error, Report, Viewport};

/// Geometric/visual UI audit for AI agents: no screenshots, just JSON.
///
/// Exit codes: 0 = no errors, 1 = issues with severity "error", 2 = tool failure.
#[derive(Parser)]
#[command(name = "ui-lint", version)]
struct Cli {
    /// Page to audit, e.g. http://localhost:3000 or file:///abs/path.html
    url: String,

    /// Comma-separated WIDTHxHEIGHT list.
    #[arg(long, value_delimiter = ',', default_value = "390x844,1440x900")]
    viewports: Vec<Viewport>,

    /// Pretty-print JSON output.
    #[arg(long)]
    pretty: bool,

    /// Output format.
    #[arg(long, value_enum, default_value_t = Format::Json)]
    format: Format,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Json,
    Text,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli).await {
        Ok(report) => {
            print_report(&report, &cli);
            if report.summary.errors > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            let err = serde_json::json!({ "error": e.to_string(), "hint": e.hint() });
            eprintln!("{err}");
            ExitCode::from(2)
        }
    }
}

async fn run(cli: &Cli) -> Result<Report, Error> {
    let session = browser::Session::launch().await?;
    let mut issues = Vec::new();
    let mut result = Ok(());
    for &vp in &cli.viewports {
        match session.inspect(&cli.url, vp).await {
            Ok(snap) => issues.extend(rules::evaluate(&snap, &vp.to_string())),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    session.close().await;
    result.map(|()| Report::new(cli.url.clone(), issues))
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
