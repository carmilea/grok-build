use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("out dir")).join("splash_art.rs");
    let mut generated = String::from("// Generated from art/splash; spaces are transparent.\n");
    for (name, file) in [
        ("BODY", "body.txt"),
        ("SAILS", "sails.txt"),
        ("CROWN", "crown.txt"),
    ] {
        let path = manifest.join("art/splash").join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        generated.push_str(&compile_layer(name, &path));
    }
    std::fs::write(out, generated).expect("write embedded splash art");
}

fn compile_layer(name: &str, path: &Path) -> String {
    let source = std::fs::read_to_string(path).expect("read splash layer");
    let rows: Vec<&str> = source.lines().collect();
    let width = rows
        .iter()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0);
    assert!(width > 0, "empty splash layer: {}", path.display());
    let mut runs = String::new();
    for (y, row) in rows.iter().enumerate() {
        let chars: Vec<char> = row.chars().collect();
        let mut x = 0;
        while x < chars.len() {
            let tone = chars[x];
            if tone == ' ' {
                x += 1;
                continue;
            }
            assert!(
                matches!(tone, 'b' | 'h' | 'e' | 's' | 'f' | 'c' | 't'),
                "unknown splash tone {tone:?} in {}",
                path.display()
            );
            let start = x;
            x += 1;
            while x < chars.len() && chars[x] == tone {
                x += 1;
            }
            writeln!(
                runs,
                "    ArtRun {{ x: {start}, y: {y}, len: {}, tone: b'{tone}' }},",
                x - start
            )
            .expect("format run");
        }
    }
    format!(
        "static {name}: ArtLayer = ArtLayer {{\n  width: {width},\n  height: {},\n  runs: &[\n{runs}  ],\n}};\n",
        rows.len()
    )
}
