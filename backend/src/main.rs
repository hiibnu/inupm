use std::{env, io, process::ExitCode};

use inupm_server::{Accounts, Config, Notices, Result, Storage, run};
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
        ["healthy"] => is_healthy().await,
        ["schema"] => {
            println!("{}", inupm_server::schema());
            Ok(())
        }
        ["notify"] => notify().await,
        ["settings", "server"] => settings().map(drop),
        ["settings", "notify"] => Notices::from_env().map(drop).map_err(Into::into),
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
            tracing::error!(%error, "inupm-server stopped");
            ExitCode::FAILURE
        }
    }
}

async fn start() -> Result<()> {
    let (config, accounts, storage) = settings()?;
    run(&config, accounts, storage).await
}

/// Everything that the environment has to say, before anything runs.
fn settings() -> Result<(Config, Accounts, Storage)> {
    let storage = Storage::from_env()?;
    Ok((Config::from_env()?, Accounts::from_env()?, storage))
}

async fn is_healthy() -> Result<()> {
    inupm_server::healthy(inupm_server::listen_from_env()?).await
}

async fn notify() -> Result<()> {
    let notices = Notices::from_env()?;
    let text = tokio::task::spawn_blocking(|| io::read_to_string(io::stdin())).await??;
    inupm_server::notify(notices, &text).await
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
