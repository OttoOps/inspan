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

fn npm(web: &Path, args: &[&str]) -> Result<(), String> {
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let status = std::process::Command::new(npm)
        .args(args)
        .current_dir(web)
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("could not run npm: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("`npm {}` failed with {status}", args.join(" "))) }
}

fn build_web(manifest: &Path) -> Result<(), String> {
    let web = manifest.join("web");
    npm(&web, &["ci", "--include=dev", "--no-audit", "--no-fund"])?;
    npm(&web, &["run", "build"])
}

fn attr_paths(html: &str) -> impl Iterator<Item = &str> {
    ["src=\"", "href=\""]
        .into_iter()
        .flat_map(move |attr| html.split(attr).skip(1).filter_map(|rest| rest.split_once('"').map(|(v, _)| v)))
}

fn bundle_problem(dist: &Path) -> Option<String> {
    let Ok(html) = std::fs::read_to_string(dist.join("index.html")) else {
        return Some("is missing".to_string());
    };
    if !html.contains("<meta name=\"inspan-theme\" content=\"{{THEME}}\">") {
        return Some("was built before the board linked its theme".to_string());
    }
    for path in attr_paths(&html) {
        if path.starts_with("/v2/") {
            return Some("was built for /v2, before the board moved to /".to_string());
        }
        if let Some(asset) = path.strip_prefix('/').filter(|p| p.starts_with("assets/"))
            && !dist.join(asset).is_file()
        {
            return Some(format!("names {path}, which it does not hold"));
        }
    }
    None
}

fn web(manifest: &Path) {
    println!("cargo:rerun-if-env-changed=INSPAN_REQUIRE_WEB");
    let dist = manifest.join("web").join("dist");
    let require = std::env::var("INSPAN_REQUIRE_WEB").ok();
    let required = require.as_deref().is_some_and(|v| !v.is_empty() && v != "0");
    let skip = require.as_deref() == Some("0");
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    let index = dist.join("index.html");
    let mut problem = bundle_problem(&dist);
    if let Some(p) = &problem
        && release
        && !required
        && !skip
        && manifest.join("web").join("package.json").is_file()
    {
        println!("cargo:warning=web/dist {p}, so this release build runs `{WEB_BUILD}` to embed the board");
        if let Err(e) = build_web(manifest) {
            panic!(
                "{e}. A release build embeds the board from web/dist: install Node 24 and run `{WEB_BUILD}`, \
                 or set INSPAN_REQUIRE_WEB=0 to build without the board"
            );
        }
        if let Some(p) = bundle_problem(&dist) {
            panic!("`{WEB_BUILD}` ran, but web/dist {p}; a release build embeds the board or fails");
        }
        problem = None;
    }
    let watched = if dist.is_dir() || !manifest.join("web").is_dir() { "web/dist" } else { "web" };
    println!("cargo:rerun-if-changed={watched}");
    if let Some(p) = problem {
        if required {
            panic!("INSPAN_REQUIRE_WEB is set but web/dist {p}; run `{WEB_BUILD}` first");
        }
        println!(
            "cargo:warning=web/dist {p}, so / serves a 503 placeholder; run `{WEB_BUILD}` and rebuild to embed the board"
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
    println!(r#"cargo:rustc-check-cfg=cfg(feature, values("unridden"))"#);
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let root = manifest.join("skills");
    println!("cargo:rerun-if-changed=skills");
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    write_out("skills.rs", files_table(&files));
    web(&manifest);
}
