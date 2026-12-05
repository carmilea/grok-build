use super::profile_aliases::{CONFIG_ALIASES, ConfigAlias};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, TableLike};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationMode {
    DryRun,
    Apply,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigChange {
    pub legacy: &'static str,
    pub canonical: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMigration {
    pub path: PathBuf,
    pub changes: Vec<ConfigChange>,
    pub migrated: String,
    pub backup: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub files: Vec<FileMigration>,
}

fn paths(alias: &ConfigAlias) -> (Vec<&str>, Vec<&str>) {
    (
        alias.legacy.split('.').collect(),
        alias.canonical.split('.').collect(),
    )
}

fn table_like(item: &Item) -> Option<&dyn TableLike> {
    item.as_table_like()
}

fn table_like_mut(item: &mut Item) -> Option<&mut dyn TableLike> {
    item.as_table_like_mut()
}

fn get_path<'a>(doc: &'a DocumentMut, path: &[&str]) -> Option<&'a Item> {
    let (last, parents) = path.split_last()?;
    let mut current = doc.as_item();
    for segment in parents {
        current = table_like(current)?.get(*segment)?;
    }
    table_like(current)?.get(*last)
}

fn take_path(doc: &mut DocumentMut, path: &[&str]) -> Option<Item> {
    let (last, parents) = path.split_last()?;
    let mut current = doc.as_item_mut();
    for segment in parents {
        current = table_like_mut(current)?.get_mut(*segment)?;
    }
    table_like_mut(current)?.remove(*last)
}

fn implicit_table() -> Item {
    let mut table = Table::new();
    table.set_implicit(true);
    Item::Table(table)
}

fn ensure_parent<'a>(doc: &'a mut DocumentMut, path: &[&str]) -> Option<&'a mut dyn TableLike> {
    let mut current = doc.as_item_mut();
    for segment in path {
        current = current
            .as_table_like_mut()?
            .entry(*segment)
            .or_insert_with(implicit_table);
    }
    current.as_table_like_mut()
}

fn set_path(doc: &mut DocumentMut, path: &[&str], item: Item) -> bool {
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    let Some(parent) = ensure_parent(doc, parents) else {
        return false;
    };
    if parent.contains_key(*last) {
        return false;
    }
    parent.insert(*last, item);
    true
}

fn inherited_assignment() -> Item {
    let mut assignment = Table::new();
    assignment.insert("model", toml_edit::value("inherit"));
    Item::Table(assignment)
}

fn add_effort(assignment: &mut Item, effort: Item) -> Result<(), String> {
    if assignment.as_table_like().is_some() {
        let table = assignment
            .as_table_like_mut()
            .expect("table-like assignment remains table-like");
        if !table.contains_key("effort") {
            table.insert("effort", effort);
        }
        return Ok(());
    }
    if assignment.as_value().is_none() {
        return Err("role assignment must be a model string or table".to_owned());
    }
    let model = assignment.clone();
    let mut table = Table::new();
    table.insert("model", model);
    table.insert("effort", effort);
    *assignment = Item::Table(table);
    Ok(())
}

fn valid_legacy_effort(alias: &ConfigAlias, item: &Item) -> bool {
    if alias.legacy != "compaction.effort" {
        return true;
    }
    item.as_str()
        .and_then(xai_grok_sampling_types::parse_canonical_effort_token)
        .is_some()
}

fn migrate_pair(
    doc: &mut DocumentMut,
    model_alias: &ConfigAlias,
    effort_alias: &ConfigAlias,
    changes: &mut Vec<ConfigChange>,
) -> Result<(), String> {
    let (model_legacy, mut base) = paths(model_alias);
    if base.last() == Some(&"model") {
        base.pop();
    }
    let (effort_legacy, _) = paths(effort_alias);
    let model = take_path(doc, &model_legacy);
    let effort = take_path(doc, &effort_legacy);
    if model.is_some() {
        changes.push(ConfigChange {
            legacy: model_alias.legacy,
            canonical: model_alias.canonical,
        });
    }
    if effort.is_some() {
        changes.push(ConfigChange {
            legacy: effort_alias.legacy,
            canonical: effort_alias.canonical,
        });
    }
    if get_path(doc, &base).is_some() {
        return Ok(());
    }
    let has_valid_effort = effort
        .as_ref()
        .is_some_and(|effort| valid_legacy_effort(effort_alias, effort));
    if let Some(model) = model {
        set_path(doc, &base, model);
    } else if has_valid_effort {
        set_path(doc, &base, inherited_assignment());
    }
    if let Some(effort) = effort
        && has_valid_effort
        && let Some(assignment) = doc
            .as_item_mut()
            .as_table_like_mut()
            .and_then(|root| get_path_from_item(root, &base))
    {
        add_effort(assignment, effort)?;
    }
    Ok(())
}

fn get_path_from_item<'a>(root: &'a mut dyn TableLike, path: &[&str]) -> Option<&'a mut Item> {
    let (last, parents) = path.split_last()?;
    let mut current = root;
    for segment in parents {
        current = current.get_mut(*segment)?.as_table_like_mut()?;
    }
    current.get_mut(*last)
}

fn migrate_agents(doc: &mut DocumentMut, alias: &ConfigAlias, changes: &mut Vec<ConfigChange>) {
    let (legacy, canonical) = paths(alias);
    let Some(models) = take_path(doc, &legacy) else {
        return;
    };
    changes.push(ConfigChange {
        legacy: alias.legacy,
        canonical: alias.canonical,
    });
    let Some(models) = models.as_table_like() else {
        return;
    };
    for (name, assignment) in models.iter() {
        let mut target = canonical.clone();
        target.push(name);
        set_path(doc, &target, assignment.clone());
    }
}

/// Rewrite all inventory aliases while retaining untouched items and TOML decor.
pub fn migrate_config_source(source: &str) -> Result<Option<(String, Vec<ConfigChange>)>, String> {
    let mut doc = source
        .parse::<DocumentMut>()
        .map_err(|error| error.to_string())?;
    let mut changes = Vec::new();
    for pair in [
        ("models.default", "models.default_reasoning_effort"),
        ("compaction.model", "compaction.effort"),
        ("turn_summary.model", "turn_summary.reasoning_effort"),
        ("session_recap.model", "session_recap.reasoning_effort"),
        ("auto_mode.classifier_model", "auto_mode.reasoning_effort"),
    ] {
        let model_alias = CONFIG_ALIASES
            .iter()
            .find(|alias| alias.legacy == pair.0)
            .expect("model alias inventory entry");
        let effort_alias = CONFIG_ALIASES
            .iter()
            .find(|alias| alias.legacy == pair.1)
            .expect("effort alias inventory entry");
        migrate_pair(&mut doc, model_alias, effort_alias, &mut changes)?;
    }
    for alias in CONFIG_ALIASES {
        if matches!(
            alias.legacy,
            "models.default"
                | "models.default_reasoning_effort"
                | "compaction.model"
                | "compaction.effort"
                | "turn_summary.model"
                | "turn_summary.reasoning_effort"
                | "session_recap.model"
                | "session_recap.reasoning_effort"
                | "auto_mode.classifier_model"
                | "auto_mode.reasoning_effort"
        ) {
            continue;
        }
        if alias.legacy == "subagents.models" {
            migrate_agents(&mut doc, alias, &mut changes);
            continue;
        }
        if alias.legacy == "ui.follow_up_behavior" {
            let (legacy, _) = paths(alias);
            if let Some(item) = take_path(&mut doc, &legacy) {
                set_path(
                    &mut doc,
                    &["modes", "default", "permission_mode"],
                    toml_edit::value("default"),
                );
                set_path(
                    &mut doc,
                    &["modes", "default", "behavior", "mid_turn_input"],
                    item,
                );
                changes.push(ConfigChange {
                    legacy: alias.legacy,
                    canonical: alias.canonical,
                });
            }
            continue;
        }
        let (legacy, canonical) = paths(alias);
        if let Some(item) = take_path(&mut doc, &legacy) {
            set_path(&mut doc, &canonical, item);
            changes.push(ConfigChange {
                legacy: alias.legacy,
                canonical: alias.canonical,
            });
        }
    }
    if changes.is_empty() {
        Ok(None)
    } else {
        Ok(Some((doc.to_string(), changes)))
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let base = format!("{}.pre-profile-migration.bak", path.display());
    let mut candidate = PathBuf::from(&base);
    let mut sequence = 1_u32;
    while candidate.exists() {
        candidate = PathBuf::from(format!("{base}.{sequence}"));
        sequence += 1;
    }
    candidate
}

pub fn migrate_file(path: &Path, mode: MigrationMode) -> io::Result<Option<FileMigration>> {
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some((migrated, changes)) = migrate_config_source(&source)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
    else {
        return Ok(None);
    };
    let backup = if mode == MigrationMode::Apply {
        let backup = backup_path(path);
        std::fs::copy(path, &backup)?;
        xai_grok_config::fs_atomic::write_atomically(path, &migrated, None)?;
        Some(backup)
    } else {
        None
    };
    Ok(Some(FileMigration {
        path: path.to_owned(),
        changes,
        migrated,
        backup,
    }))
}

pub fn migrate_discovered_configs(cwd: &Path, mode: MigrationMode) -> io::Result<MigrationReport> {
    let mut paths = Vec::new();
    if let Some(home) = xai_dirs::resolve_grok_home() {
        paths.push(home.join(xai_grok_config::USER_CONFIG_FILENAME));
    }
    paths.extend(crate::config::find_project_configs(cwd));
    let mut seen = BTreeSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    let mut report = MigrationReport::default();
    for path in paths {
        if let Some(file) = migrate_file(&path, mode)? {
            report.files.push(file);
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::config::Config;

    const ALL_ALIASES: &str = r#"
# retain this document comment
[models]
default = "primary" # retain model comment
default_reasoning_effort = "high"
session_summary = "summary"
prompt_suggestion = "suggest"
web_search = "search"
image_description = "image"
allowed_models = ["*"]

[compaction]
model = "compact"
effort = "xHigh"

[turn_summary]
model = "turn"
reasoning_effort = "medium"

[session_recap]
model = "recap"
reasoning_effort = "low"

[subagents.models]
reviewer = "review-model"
planner = "agent-model"

[ui]
fork_secondary_model = "fork"
follow_up_behavior = "steer"

[goal]
planner_model = { model = "plan", agent_type = "plan-harness" }
strategist_model = { model = "strategy", agent_type = "strategy-harness" }
skeptic_models = [{ model = "skeptic", agent_type = "skeptic-harness" }]

[auto_mode]
classifier_model = "classify"
reasoning_effort = "high"

[compaction.memory_flush]
flush_model = "memory"

[unrelated]
keep = "untouched"
"#;

    fn parse(source: &str) -> toml::Value {
        toml::from_str(source).unwrap()
    }

    #[test]
    fn exhaustive_fixture_rewrites_every_inventory_entry_and_preserves_content() {
        let (migrated, changes) = migrate_config_source(ALL_ALIASES).unwrap().unwrap();
        let expected = CONFIG_ALIASES
            .iter()
            .map(|alias| (alias.legacy, alias.canonical))
            .collect::<BTreeSet<_>>();
        let actual = changes
            .iter()
            .map(|change| (change.legacy, change.canonical))
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
        assert!(migrated.contains("# retain this document comment"));
        assert!(migrated.contains("# retain model comment"));
        assert!(migrated.contains("allowed_models = [\"*\"]"));
        assert!(migrated.contains("[unrelated]\nkeep = \"untouched\""));
        assert_eq!(migrate_config_source(&migrated).unwrap(), None);
    }

    #[cfg(not(feature = "config-aliases-removed"))]
    #[test]
    fn exhaustive_fixture_has_identical_resolution_before_and_after() {
        let before = Config::new_from_toml_cfg(&parse(ALL_ALIASES))
            .unwrap()
            .resolve_profile()
            .unwrap();
        let (migrated, _) = migrate_config_source(ALL_ALIASES).unwrap().unwrap();
        let after = Config::new_from_toml_cfg(&parse(&migrated))
            .unwrap()
            .resolve_profile()
            .unwrap();
        assert_eq!(before, after);
    }

    #[cfg(not(feature = "config-aliases-removed"))]
    #[test]
    fn first_release_warns_for_every_old_key_and_names_its_replacement() {
        let config = Config::new_from_toml_cfg(&parse(ALL_ALIASES)).unwrap();
        for alias in CONFIG_ALIASES {
            let warning = config
                .config_warnings
                .iter()
                .find(|warning| {
                    matches!(
                        &warning.target,
                        crate::agent::config_model_override_parse::WarningTarget::ConfigKey { path }
                            if path == alias.legacy
                    )
                })
                .unwrap_or_else(|| panic!("missing warning for {}", alias.legacy));
            assert!(warning.reason.contains(alias.canonical));
            assert!(warning.reason.contains("gz config migrate --apply"));
        }
    }

    #[cfg(feature = "config-aliases-removed")]
    #[test]
    fn following_release_rejects_every_old_key_but_loads_migrated_fixture() {
        let error = Config::new_from_toml_cfg(&parse(ALL_ALIASES)).unwrap_err();
        for alias in CONFIG_ALIASES {
            assert!(error.contains(alias.legacy), "missing {}", alias.legacy);
            assert!(
                error.contains(alias.canonical),
                "missing {}",
                alias.canonical
            );
        }
        assert!(error.contains("gz config migrate --apply"));
        let (migrated, _) = migrate_config_source(ALL_ALIASES).unwrap().unwrap();
        Config::new_from_toml_cfg(&parse(&migrated))
            .unwrap()
            .resolve_profile()
            .unwrap();
    }

    #[cfg(not(feature = "config-aliases-removed"))]
    #[test]
    fn effort_only_and_invalid_compaction_effort_keep_legacy_fallbacks() {
        for source in [
            "[models]\ndefault_reasoning_effort = \"high\"\n",
            "[turn_summary]\nreasoning_effort = \"medium\"\n",
            "[session_recap]\nreasoning_effort = \"low\"\n",
            "[auto_mode]\nreasoning_effort = \"high\"\n",
            "[compaction]\neffort = \"not-an-effort\"\n",
        ] {
            let before = Config::new_from_toml_cfg(&parse(source))
                .unwrap()
                .resolve_profile()
                .unwrap();
            let (migrated, _) = migrate_config_source(source).unwrap().unwrap();
            let after = Config::new_from_toml_cfg(&parse(&migrated))
                .unwrap()
                .resolve_profile()
                .unwrap();
            assert_eq!(before, after, "source: {source}");
        }
    }

    #[serial_test::serial]
    #[test]
    fn discovered_migration_applies_to_user_and_project_configs() {
        let home = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        git2::Repository::init(repo.path()).unwrap();
        let _home = xai_grok_test_support::EnvGuard::set("GROK_HOME", home.path());
        let user = home.path().join("config.toml");
        let project_dir = repo.path().join(".grok");
        std::fs::create_dir(&project_dir).unwrap();
        let project = project_dir.join("config.toml");
        std::fs::write(&user, "[models]\ndefault = \"user-old\"\n").unwrap();
        std::fs::write(&project, "[models]\nweb_search = \"project-old\"\n").unwrap();

        let report = migrate_discovered_configs(repo.path(), MigrationMode::Apply).unwrap();
        assert_eq!(report.files.len(), 2);
        for (path, legacy_key) in [(user, "default"), (project, "web_search")] {
            let migrated = std::fs::read_to_string(&path).unwrap();
            let raw = parse(&migrated);
            assert!(
                raw.get("models")
                    .and_then(|models| models.get(legacy_key))
                    .is_none()
            );
            assert!(migrated.contains("-old"));
            assert_eq!(
                report.files.iter().filter(|file| file.path == path).count(),
                1
            );
        }
        assert!(report.files.iter().all(|file| file.backup.is_some()));
    }

    #[test]
    fn canonical_values_win_and_dry_run_apply_have_distinct_filesystem_effects() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let source = "[models]\ndefault = \"old\"\n\n[roles]\nprimary = \"new\" # keep\n";
        std::fs::write(&path, source).unwrap();

        let dry = migrate_file(&path, MigrationMode::DryRun).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        assert!(dry.backup.is_none());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let applied = migrate_file(&path, MigrationMode::Apply).unwrap().unwrap();
        let backup = applied.backup.unwrap();
        assert_eq!(std::fs::read_to_string(backup).unwrap(), source);
        let migrated = std::fs::read_to_string(&path).unwrap();
        assert!(migrated.contains("primary = \"new\" # keep"));
        assert!(!migrated.contains("default = \"old\""));
        assert!(migrate_file(&path, MigrationMode::Apply).unwrap().is_none());
    }
}
