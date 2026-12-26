use std::{env, process::ExitCode};

use inupm_server::{Accounts, Config, Result, Storage, run};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    let arguments: Vec<_> = env::args().skip(1).collect();
    let ended = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => start().await,
        #[cfg(debug_assertions)]
        ["dev-seed"] => seed().await,
        _ => {
            tracing::error!("unknown arguments");
            return ExitCode::from(2);
        }
    };
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the server stopped");
            ExitCode::FAILURE
        }
    }
}

async fn start() -> Result<()> {
    let storage = Storage::from_env()?;
    run(&Config::from_env()?, Accounts::from_env()?, storage).await
}

#[cfg(debug_assertions)]
async fn seed() -> Result<()> {
    let pool = inupm_server::connect(&Config::from_env()?).await?;
    for person in inupm_server::dev_seed(&pool).await? {
        println!(
            "{} {} {} {}",
            person.name, person.workspace, person.member, person.token
        );
    }
    pool.close().await;
    Ok(())
}
