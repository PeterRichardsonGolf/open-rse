use std::path::PathBuf;
use std::process::Command;

#[path = "src/buildid.rs"]
mod buildid;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The build's ID, which results, debug dumps and live.json record: see src/buildid.rs
    println!("cargo:rerun-if-env-changed=RR_BUILD_ID");
    // Without RR_BUILD_ID the ID hashes the tree's changes, so it follows the source
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let git = |args: &[&str]| Command::new("git").args(args).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
    // HEAD itself only changes on a checkout; each commit appends to its log. A worktree keeps both elsewhere, and a file
    // that is not there counts as changed at every build, which then compiles everything again
    for file in ["HEAD", "logs/HEAD"] {
        let Some(path) = git(&["rev-parse", "--git-path", file]).map(|o| String::from_utf8_lossy(&o).trim().to_string()) else { continue };
        if std::path::Path::new(&path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let head = git(&["rev-parse", "--short", "HEAD"]).map(|o| String::from_utf8_lossy(&o).trim().to_string());
    let mut changes = git(&["diff", "HEAD"]).unwrap_or_default();
    // New source files count, whether or not they were added with intent. Only those: a clone may hold a folder of game
    // copies, far more than fits in memory
    for file in git(&["ls-files", "--others", "--exclude-standard", "--", "src", "examples", "tests", "build.rs", "Cargo.toml"]).unwrap_or_default().split(|b| *b == b'\n').filter(|f| !f.is_empty()) {
        changes.extend_from_slice(file);
        if let Ok(text) = std::fs::read(String::from_utf8_lossy(file).as_ref()) {
            changes.extend_from_slice(&text);
        }
    }
    let env = std::env::var("RR_BUILD_ID").ok();
    if let Some(id) = buildid::choose(env.as_deref(), head.as_deref(), &changes) {
        println!("cargo:rustc-env=GIT_HASH={id}");
    }
    // The code the squad's nav mesh is built by, for a test that says when it changed (its cache,
    // src/sim/tactical/cache.rs, is keyed by a number kept by hand). The files are found from the
    // mesh's own (see buildid::mesh_sources), so a file the mesh comes to call on is hashed without
    // a list to keep.
    println!("cargo:rustc-env=RR_TACTICAL_CODE={:016x}", buildid::mesh_code(std::path::Path::new("src")));
    println!("cargo:rustc-env=RR_GRID_CODE={:016x}", buildid::grid_code(std::path::Path::new("src")));
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "windows" && target_env == "gnu" {
        provide_libgcc_eh();
    }
}

// Rust links the windows-gnu target with `-lgcc_eh`, but newer MinGW GCCs (such as
// w64devkit's GCC 15) fold that library into libgcc and no longer ship it, so the
// link fails with "cannot find -lgcc_eh". When the linker's GCC has none, give it an
// empty archive of that name: the unwinder symbols come from libgcc as before.
fn provide_libgcc_eh() {
    let linker = std::env::var("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER")
        .unwrap_or_else(|_| "x86_64-w64-mingw32-gcc".to_string());
    // Asks GCC where the library is: it prints just the bare name when it cannot find it
    let found = [linker.as_str(), "gcc"].iter().find_map(|gcc| {
        let out = Command::new(gcc).arg("-print-file-name=libgcc_eh.a").output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    });
    let Some(path) = found else { return };
    if path != "libgcc_eh.a" {
        return; // the real one exists
    }

    let dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    // The smallest valid archive: just the magic header
    std::fs::write(dir.join("libgcc_eh.a"), b"!<arch>\n").expect("write the libgcc_eh stand-in");
    println!("cargo:rustc-link-search=native={}", dir.display());
}
