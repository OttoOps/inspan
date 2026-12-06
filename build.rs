use std::path::{Path, PathBuf};

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display())).flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "__pycache__" {
            continue;
        }
        if path.is_dir() {
            collect(root, &path, out);
        } else if path.is_file() {
            let rel = path.strip_prefix(root).expect("under the collected folder");
            let rel: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            out.push((rel.join("/"), path));
        }
    }
}

fn files_table(files: &[(String, PathBuf)]) -> String {
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, path) in files {
        code.push_str(&format!("    ({rel:?}, include_bytes!({:?})),\n", path.to_string_lossy()));
    }
    code.push_str("];\n");
    code
}

fn write_out(name: &str, code: String) {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it")).join(name);
    std::fs::write(&out, code).unwrap_or_else(|e| panic!("writing {}: {e}", out.display()));
}

const WEB_BUILD: &str = "npm --prefix web ci && npm --prefix web run build";

fn web(manifest: &Path) {
    println!("cargo:rerun-if-env-changed=INSPAN_REQUIRE_WEB");
    let dist = manifest.join("web").join("dist");
    let required = std::env::var_os("INSPAN_REQUIRE_WEB").is_some_and(|v| !v.is_empty() && v != "0");
    let index = dist.join("index.html");
    let watched = if dist.is_dir() || !manifest.join("web").is_dir() { "web/dist" } else { "web" };
    println!("cargo:rerun-if-changed={watched}");
    if !index.is_file() {
        if required {
            panic!("INSPAN_REQUIRE_WEB is set but {} is missing; run `{WEB_BUILD}` first", index.display());
        }
        println!(
            "cargo:warning=web/dist is missing, so / serves a 503 placeholder; run `{WEB_BUILD}` and rebuild to embed the board"
        );
        write_out("web.rs", format!("pub const BUILT: bool = false;\n{}", files_table(&[])));
        return;
    }
    let html = std::fs::read_to_string(&index).unwrap_or_else(|e| panic!("reading {}: {e}", index.display()));
    if !html.contains(r#"<meta name="inspan-csrf" content="{{CSRF}}">"#) {
        panic!("{} has no inspan-csrf meta placeholder, so the board could not send its CSRF token", index.display());
    }
    let mut files = Vec::new();
    collect(&dist, &dist, &mut files);
    write_out("web.rs", format!("pub const BUILT: bool = true;\n{}", files_table(&files)));
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let root = manifest.join("skills");
    println!("cargo:rerun-if-changed=skills");
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    write_out("skills.rs", files_table(&files));
    web(&manifest);
}
