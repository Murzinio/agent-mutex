use agentmutex_core::{Acquire, Resource, Resources, Settings, Status};
use clap::{Parser, Subcommand};
use std::{ffi::OsString, path::PathBuf, time::Duration};

#[derive(Parser)]
struct Cli
{
    #[arg(long, global = true, env = "AGENTMUTEX_LOCK_PATH")]
    lock_path: Option<PathBuf>,
    #[arg(long, global = true, env = "AGENTMUTEX_QUEUE_DIR")]
    queue_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command
{
    Status
    {
        #[arg(long)]
        json: bool,
        /// gpu or focus; repeatable or comma-separated. Default: both.
        #[arg(long, value_delimiter = ',')]
        resource: Vec<Resource>,
    },
    Queue
    {
        #[arg(long)]
        json: bool,
    },
    Run
    {
        #[arg(long)]
        owner: String,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u64).range(0..=86400))]
        wait: u64,
        /// gpu or focus; repeatable or comma-separated. Default: both.
        #[arg(long, value_delimiter = ',')]
        resource: Vec<Resource>,
        #[arg(last = true, required = true)]
        command: Vec<OsString>,
    },
}
fn main()
{
    std::process::exit(match run()
    {
        Ok(code) => code,
        Err(e) =>
        {
            eprintln!("{e}");
            1
        }
    });
}
/// The `status` and `holder` members of a JSON status.
fn state_json(status: &Status) -> serde_json::Value
{
    let busy = matches!(status, Status::Busy(_));
    let mut value = serde_json::json!({"status": if busy { "BUSY" } else { "FREE" }});
    if let Status::Busy(label) = status
    {
        value["holder"] = serde_json::from_str(label).unwrap_or_else(|_| label.as_str().into());
    }
    value
}
fn run() -> Result<i32, Box<dyn std::error::Error>>
{
    let cli = Cli::parse();
    let settings = match (cli.lock_path, cli.queue_dir)
    {
        (Some(lock), Some(queue)) => Settings::new(lock, queue),
        (None, None) => match Settings::legacy()
        {
            Ok(settings) => settings,
            Err(error) =>
            {
                eprintln!("{error}");
                return Ok(2);
            }
        },
        _ =>
        {
            eprintln!("--lock-path and --queue-dir must be supplied together");
            return Ok(2);
        }
    };
    match cli.command
    {
        Command::Status { json, resource } =>
        {
            let set = Resources::from_list(resource).unwrap_or_default();
            if json
            {
                let seen = agentmutex_core::observe(&settings)?;
                let status = match seen.resources.iter().find(|r| set == r.resource.into())
                {
                    Some(one) => &one.status,
                    None => &seen.status,
                };
                let mut value = state_json(status);
                for one in &seen.resources
                {
                    value["resources"][one.resource.name()] = state_json(&one.status);
                }
                println!("{value}");
            }
            else
            {
                match agentmutex_core::status_resources(&settings, set)?
                {
                    Status::Free => println!("FREE"),
                    Status::Busy(label) => println!("BUSY {label}"),
                }
            }
        }
        Command::Queue { json } =>
        {
            let entries = agentmutex_core::queue(&settings)?;
            if json
            {
                println!("{}", serde_json::to_string(&entries)?);
            }
            else
            {
                for entry in entries
                {
                    println!("{}", serde_json::to_string(&entry)?);
                }
            }
        }
        Command::Run {
            owner,
            wait,
            resource,
            command,
        } =>
        {
            if owner.trim().is_empty()
            {
                eprintln!("owner must not be blank");
                return Ok(2);
            }
            let set = Resources::from_list(resource).unwrap_or_default();
            match agentmutex_core::acquire_resources(
                &settings,
                &owner,
                Duration::from_secs(wait),
                set,
            )?
            {
                Acquire::Busy(holder) =>
                {
                    let what = match set.iter().next()
                    {
                        Some(one) if !set.is_all() => format!("{} ", one.name()),
                        _ => String::new(),
                    };
                    eprintln!("{what}busy after {wait} s. {holder}");
                    return Ok(75);
                }
                Acquire::Cancelled => unreachable!(),
                Acquire::Acquired(lease) =>
                {
                    let code = job::run(&command)?;
                    lease.release()?;
                    return Ok(code as i32);
                }
            }
        }
    }
    Ok(0)
}
mod job;
