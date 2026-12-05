use std::path::Path;

fn main() {
    let config_path = Path::new("../../../packaging/release.env");
    println!("cargo:rerun-if-changed={}", config_path.display());
    let config = std::fs::read_to_string(config_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", config_path.display()));
    let value = |key: &str| {
        config
            .lines()
            .filter_map(|line| line.split_once('='))
            .find_map(|(candidate, value)| (candidate == key).then_some(value))
            .unwrap_or_else(|| panic!("{key} missing from packaging/release.env"))
    };
    let owner = value("GROKZILLA_OWNER");
    let repository = value("GROKZILLA_RELEASE_REPO_NAME");
    let source_repository = value("GROKZILLA_REPO_NAME");
    let tap_repository = value("GROKZILLA_TAP_REPO_NAME");
    let tap_formula = value("GROKZILLA_TAP_FORMULA");
    let tap_name = tap_repository
        .strip_prefix("homebrew-")
        .unwrap_or(tap_repository);
    println!("cargo:rustc-env=GROKZILLA_RELEASE_REPOSITORY={owner}/{repository}");
    println!("cargo:rustc-env=GROKZILLA_REPOSITORY={owner}/{source_repository}");
    println!("cargo:rustc-env=GROKZILLA_HOMEBREW_TAP={owner}/{tap_name}/{tap_formula}");
    println!(
        "cargo:rustc-env=GROKZILLA_RELEASES_URL=https://github.com/{owner}/{repository}/releases"
    );
    println!(
        "cargo:rustc-env=GROKZILLA_RELEASES_API=https://api.github.com/repos/{owner}/{repository}/releases/latest"
    );
}
