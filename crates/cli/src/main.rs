use agentmutex_core::{Acquire, Settings, Status};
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
        Command::Status { json } => match agentmutex_core::status(&settings)?
        {
            Status::Free => println!(
                "{}",
                if json
                {
                    "{\"status\":\"FREE\"}"
                }
                else
                {
                    "FREE"
                }
            ),
            Status::Busy(label) =>
            {
                if json
                {
                    println!(
                        "{}",
                        serde_json::json!({"status":"BUSY", "holder": serde_json::from_str::<serde_json::Value>(&label).unwrap_or(serde_json::Value::String(label))})
                    );
                }
                else
                {
                    println!("BUSY {label}");
                }
            }
        },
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
            command,
        } =>
        {
            if owner.trim().is_empty()
            {
                eprintln!("owner must not be blank");
                return Ok(2);
            }
            match agentmutex_core::acquire(&settings, &owner, Duration::from_secs(wait))?
            {
                Acquire::Busy(holder) =>
                {
                    eprintln!("busy after {wait} s. {holder}");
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
