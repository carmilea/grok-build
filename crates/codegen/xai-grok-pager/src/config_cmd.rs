use crate::app::{ConfigArgs, ConfigCommand};
use anyhow::Context as _;
use xai_grok_shell::agent::profile_migration::{MigrationMode, migrate_discovered_configs};

pub fn run(args: ConfigArgs) -> anyhow::Result<()> {
    match args.command {
        ConfigCommand::Migrate { dry_run, apply } => {
            let mode = if apply && !dry_run {
                MigrationMode::Apply
            } else {
                MigrationMode::DryRun
            };
            let cwd = std::env::current_dir().context("resolve current directory")?;
            let report = migrate_discovered_configs(&cwd, mode)
                .context("migrate Grokzilla configuration")?;
            if report.files.is_empty() {
                println!("No legacy profile configuration keys found.");
                return Ok(());
            }
            for file in report.files {
                println!(
                    "{} {}",
                    if mode == MigrationMode::Apply {
                        "Migrated"
                    } else {
                        "Would migrate"
                    },
                    file.path.display()
                );
                for change in file.changes {
                    println!("  {} -> {}", change.legacy, change.canonical);
                }
                if let Some(backup) = file.backup {
                    println!("  backup: {}", backup.display());
                } else {
                    println!("--- migrated TOML ---\n{}", file.migrated);
                }
            }
            if mode == MigrationMode::DryRun {
                println!(
                    "No files changed. Run `gz config migrate --apply` to write these changes."
                );
            }
            Ok(())
        }
    }
}
