//! The version a build shows. A release build (its commit tagged
//! `v<version>`) shows the package version alone; any other build adds
//! SemVer build metadata naming its commit: `0.3.4+583.g4c638d7`, the number
//! of commits up to it and its abbreviated hash. Development builds advance a
//! per-branch build count instead and prefix it with `dev`, so they read
//! `0.3.4+dev3.g4c638d7`, and the interface also shows `<branch>-Dev3`.
//! `ARGUS_DEV_BUILD=1` makes a release build show the same way (used for the
//! local integration installer); the `enhance` integration branch presents
//! itself as `main-Dev<count>`. Build metadata takes no part in version
//! precedence, so a test build still compares as the release it follows:
//! comparisons (updates, the privileged service, the first start of a
//! version) keep the package version. `ARGUS_BUILD_METADATA` sets the
//! metadata instead; empty leaves it out.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct BuildVersion {
    /// `0.3.4`, `0.3.4+583.g4c638d7`, or `0.3.4+dev3.g4c638d7`.
    pub full: String,
    /// The number of commits, for the last part of the numeric file version
    /// (0 for a release build).
    pub build: u16,
    /// `<branch>-Dev<count>`, only on development builds.
    pub dev_label: Option<String>,
}

/// The name shown before `-Dev<count>` in the interface.
fn dev_label_branch(branch: &str) -> &str {
    if branch == "enhance" { "main" } else { branch }
}

/// The next build number of `branch`, recorded in the repository's common git
/// directory so every worktree of the branch shares it.
fn next_dev_build(git: &impl Fn(&[&str]) -> Option<String>, dir: &Path, branch: &str) -> u32 {
    let common = git(&["rev-parse", "--git-common-dir"])
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                dir.join(path)
            }
        })
        .unwrap_or_else(|| dir.join(".git"));
    let path = common.join("argus-dev-builds.txt");
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut lines = Vec::new();
    let mut next = 1;
    for line in text.lines() {
        if let Some((name, value)) = line.split_once('\t')
            && name == branch
        {
            next = value.parse::<u32>().unwrap_or(0) + 1;
            continue;
        }
        if !line.is_empty() {
            lines.push(line.to_owned());
        }
    }
    lines.push(format!("{branch}\t{next}"));
    let _ = fs::write(&path, lines.join("\n") + "\n");
    next
}

pub fn detect() -> BuildVersion {
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let development = env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    let dev_build =
        development || env::var("ARGUS_DEV_BUILD").is_ok_and(|value| value.trim() == "1");
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    println!("cargo:rerun-if-env-changed=ARGUS_BUILD_METADATA");
    println!("cargo:rerun-if-env-changed=ARGUS_DEV_BUILD");
    println!("cargo:rerun-if-env-changed=ARGUS_DEV_NUMBER");
    println!("cargo:rerun-if-env-changed=ARGUS_DEV_BRANCH");
    // Again when HEAD moves or a tag is made. Only paths that exist: Cargo
    // runs a build script that watches a missing file on every build.
    let head = git(&["symbolic-ref", "-q", "HEAD"]);
    for name in ["HEAD", "packed-refs", "refs/tags"]
        .into_iter()
        .chain(head.as_deref())
    {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            let path = dir.join(Path::new(&path));
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
    // Development builds count source builds of the branch: the script runs
    // again whenever a file of the interface crate changes.
    if dev_build {
        println!("cargo:rerun-if-changed={}", dir.join("src").display());
        println!(
            "cargo:rerun-if-changed={}",
            dir.join("../build-support/build-version.rs").display()
        );
    }
    let count = git(&["rev-list", "--count", "HEAD"]).and_then(|count| count.parse::<u32>().ok());
    let branch = env::var("ARGUS_DEV_BRANCH")
        .ok()
        .map(|branch| branch.trim().to_owned())
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| match git(&["rev-parse", "--abbrev-ref", "HEAD"]) {
            Some(branch) if branch != "HEAD" => branch,
            _ => "detached".to_owned(),
        });
    let dev_count = dev_build.then(|| {
        env::var("ARGUS_DEV_NUMBER")
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or_else(|| next_dev_build(&git, &dir, &branch))
    });
    let release = git(&["tag", "--points-at", "HEAD"])
        .is_some_and(|tags| tags.lines().any(|tag| tag == format!("v{version}")));
    let hash = git(&["rev-parse", "--short=7", "HEAD"]);
    let metadata = match env::var("ARGUS_BUILD_METADATA") {
        Ok(metadata) => Some(metadata.trim().to_owned()).filter(|m| !m.is_empty()),
        Err(_) => match (release, count, hash) {
            (false, Some(count), Some(hash)) => Some(match dev_count {
                Some(dev) if branch == "enhance" => format!("main-Dev{dev}"),
                Some(dev) => format!("dev{dev}.g{hash}"),
                None => format!("{count}.g{hash}"),
            }),
            _ => None,
        },
    };
    if let Some(metadata) = &metadata {
        assert!(
            metadata.split('.').all(|part| !part.is_empty()
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')),
            "build metadata must be dot-separated [0-9A-Za-z-] identifiers: {metadata}"
        );
    }
    BuildVersion {
        full: match &metadata {
            Some(metadata) => format!("{version}+{metadata}"),
            None => version,
        },
        build: metadata
            .and(count)
            .map_or(0, |count| count.min(u32::from(u16::MAX)) as u16),
        dev_label: dev_count.map(|dev| format!("{}-Dev{dev}", dev_label_branch(&branch))),
    }
}
