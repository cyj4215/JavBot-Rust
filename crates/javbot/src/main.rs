use anyhow::Result;
use clap::{Parser, Subcommand};
use javbot_core::app::{APP_VERSION, init_logging, run_bot};
use javbot_core::config::BotConfig;
use javbot_core::migration::{migrate_mysql_to_sqlite, migrate_sqlite_to_mysql};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "javbot", version = APP_VERSION, about = "Telegram JAV actress information bot")]
struct Cli {
    /// Environment file to load; pass /dev/null to skip loading .env
    #[arg(long, global = true, default_value = ".env")]
    env_file: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run the Telegram bot (long polling) and background jobs
    Serve,
    /// Check config, SQLite schema and heartbeat freshness (exit 0 healthy)
    Healthcheck,
    /// Validate configuration from the environment
    CheckConfig {
        #[arg(long)]
        json: bool,
    },
    /// Copy a JavBot MySQL 8 database into a new SQLite file
    MigrateMysqlToSqlite {
        /// New SQLite database file
        destination: PathBuf,
        /// Command that runs the MySQL client (pass after --)
        #[arg(last = true, required = true)]
        mysql_command: Vec<String>,
    },
    /// Copy legacy SQLite favorites data into MySQL
    MigrateSqliteToMysql {
        /// Existing SQLite database file
        source: PathBuf,
        /// Command that runs the MySQL client (pass after --)
        #[arg(last = true, required = true)]
        mysql_command: Vec<String>,
    },
    /// Print version
    Version,
}

fn load_env(env_file: &PathBuf) {
    if env_file == std::path::Path::new("/dev/null") {
        return;
    }
    if env_file.exists() {
        let _ = dotenvy::from_path(env_file);
    } else if env_file == std::path::Path::new(".env") {
        let _ = dotenvy::dotenv();
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    load_env(&cli.env_file);
    match cli.command.unwrap_or(Command::Serve) {
        Command::Version => {
            println!("javbot {APP_VERSION}");
            Ok(())
        }
        Command::Healthcheck => {
            let (ok, reason) = javbot_core::healthcheck::check();
            println!("{reason}");
            if ok {
                Ok(())
            } else {
                std::process::exit(1);
            }
        }
        Command::CheckConfig { json } => match BotConfig::from_env() {
            Ok(config) => {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "ok": true,
                            "token_set": !config.token.is_empty(),
                            "sqlite_path": config.sqlite_path,
                            "proxy_set": !config.proxy_addr.is_empty(),
                            "allowed_user_ids": config.allowed_user_ids,
                            "i18n_default_language": config.i18n_default_language,
                            "display_tz": config.display_tz,
                            "log_level": config.log_level
                        })
                    );
                } else {
                    println!("config ok");
                }
                Ok(())
            }
            Err(err) => {
                if json {
                    println!("{}", serde_json::json!({"ok": false, "error": err}));
                } else {
                    eprintln!("config error: {err}");
                }
                std::process::exit(1);
            }
        },
        Command::MigrateMysqlToSqlite {
            destination,
            mysql_command,
        } => match migrate_mysql_to_sqlite(&destination, &mysql_command) {
            Ok(counts) => {
                for (table, count) in counts {
                    println!("{table}: {count}");
                }
                println!("SQLite migration verified: {}", destination.display());
                Ok(())
            }
            Err(err) => {
                eprintln!("migration failed: {err}");
                std::process::exit(1);
            }
        },
        Command::MigrateSqliteToMysql {
            source,
            mysql_command,
        } => match migrate_sqlite_to_mysql(&source, &mysql_command) {
            Ok(counts) => {
                for (table, count) in counts {
                    println!("{table}: {count}");
                }
                println!("MySQL migration verified: {}", source.display());
                Ok(())
            }
            Err(err) => {
                eprintln!("migration failed: {err}");
                std::process::exit(1);
            }
        },
        Command::Serve => {
            let config = match BotConfig::from_env() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("config error: {e}");
                    std::process::exit(1);
                }
            };
            init_logging(&config.log_level);
            tracing::info!("启动 JavBot v{APP_VERSION}");
            if let Err(err) = run_bot(config).await {
                tracing::error!("运行失败: {err}");
                eprintln!("error: {err}");
                std::process::exit(1);
            }
            Ok(())
        }
    }
}
