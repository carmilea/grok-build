const NOTICE_FILES: &[(&str, &str)] = &[
    ("Apache License 2.0", include_str!("../../../../LICENSE")),
    (
        "Upstream and modification notice",
        include_str!("../../../../NOTICE"),
    ),
    (
        "Dependency notices",
        include_str!("../../../../THIRD-PARTY-NOTICES"),
    ),
    (
        "Tools notices",
        include_str!("../../xai-grok-tools/THIRD_PARTY_NOTICES.md"),
    ),
    (
        "Vendored source notices",
        include_str!("../../../../third_party/NOTICE"),
    ),
];

pub(crate) fn write_notices(mut output: impl std::io::Write) -> std::io::Result<()> {
    for (index, (title, contents)) in NOTICE_FILES.iter().enumerate() {
        if index > 0 {
            writeln!(output, "\n{}", "=".repeat(78))?;
        }
        writeln!(output, "{title}\n")?;
        write!(output, "{contents}")?;
        if !contents.ends_with('\n') {
            writeln!(output)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_include_all_mandated_attribution() {
        let mut bytes = Vec::new();
        write_notices(&mut bytes).unwrap();
        let output = String::from_utf8(bytes).unwrap();
        for expected in [
            "Apache License",
            "Copyright 2023-2026 SpaceXAI",
            "Files in this distribution have been modified",
            "Third-Party Notices",
            "Third-party notices — vendored crates under third_party/",
        ] {
            assert!(output.contains(expected), "missing notice: {expected}");
        }
    }
}
