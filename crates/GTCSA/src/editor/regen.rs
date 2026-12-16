//! Deterministic world regeneration for the in-game editor (v0.2.4 E4).
//!
//! A save writes the canonical override patch; these two existing Python
//! compilers rebuild `metamap.json` and `building_lots.json` from their pristine
//! inputs and re-apply the patch:
//!
//! ```text
//! python3 tools/build_hk_metamap.py --overrides <patch>
//! python3 tools/build_hk_chunks.py  --overrides <patch>
//! ```
//!
//! Each tool validates the patch's `base_layout_revision` against the compiled
//! documents it is about to replace, applies the absolute operations and writes
//! atomically (apply → validate → publish). The editor re-stamps the patch's
//! revision between the two tools because the layout digest covers both
//! documents; after the second tool it equals the digest of the new world, so
//! `--check` and the next editor session stay consistent.
//!
//! The editor never shells out to Python for anything else, and an installed
//! build without the tools tree reports the manual command instead of failing.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::editor::world::layout_revision;

/// Result of one auto-regeneration attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegenReport {
    /// Both compilers exited 0 and the documents validate.
    pub ok: bool,
    /// Layout revision of the regenerated documents.
    pub revision: String,
    /// Human-readable step log, newest last.
    pub lines: Vec<String>,
}

impl Default for RegenReport {
    fn default() -> Self {
        Self {
            ok: false,
            revision: String::new(),
            lines: vec!["no regeneration attempted".into()],
        }
    }
}

impl RegenReport {
    /// One-line status for the HUD.
    pub fn summary(&self) -> String {
        self.lines
            .last()
            .cloned()
            .unwrap_or_else(|| "regeneration finished".into())
    }
}

/// Locates the repository root that owns the Python compilers.
///
/// Order: `GTCSA_EDITOR_ROOT`, the working directory and its parents, the
/// compile-time checkout, then the executable's parents.
pub fn find_repo_root() -> Option<PathBuf> {
    fn looks_right(path: &Path) -> bool {
        path.join("tools/build_hk_metamap.py").is_file()
            && path.join("tools/build_hk_chunks.py").is_file()
            && path.join("assets/maps/hk_downtown/metamap.json").is_file()
    }
    if let Ok(root) = std::env::var("GTCSA_EDITOR_ROOT") {
        let root = PathBuf::from(root);
        if looks_right(&root) {
            return Some(root);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut cursor = Some(cwd.as_path());
        for _ in 0..5 {
            let Some(path) = cursor else { break };
            if looks_right(path) {
                return Some(path.to_path_buf());
            }
            cursor = path.parent();
        }
    }
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if looks_right(&checkout) {
        return Some(checkout);
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent();
        for _ in 0..4 {
            let Some(path) = cursor else { break };
            if looks_right(path) {
                return Some(path.to_path_buf());
            }
            cursor = path.parent();
        }
    }
    None
}

fn python() -> String {
    std::env::var("GTCSA_PYTHON").unwrap_or_else(|_| "python3".to_string())
}

fn read_documents(root: &Path) -> Option<(serde_json::Value, serde_json::Value)> {
    let metamap =
        std::fs::read_to_string(root.join("assets/maps/hk_downtown/metamap.json")).ok()?;
    let lots =
        std::fs::read_to_string(root.join("assets/maps/hk_downtown/building_lots.json")).ok()?;
    Some((
        serde_json::from_str(&metamap).ok()?,
        serde_json::from_str(&lots).ok()?,
    ))
}

/// Revision of the documents currently on disk.
pub fn current_revision(root: &Path) -> Option<String> {
    let (metamap, lots) = read_documents(root)?;
    Some(layout_revision(&metamap, Some(&lots)))
}

fn run_tool(root: &Path, script: &str, patch: &Path) -> Result<String, String> {
    let output = Command::new(python())
        .arg(root.join("tools").join(script))
        .arg("--overrides")
        .arg(patch)
        .current_dir(root)
        .output()
        .map_err(|err| format!("cannot run python3: {err}"))?;
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    let tail: Vec<&str> = combined
        .lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if output.status.success() {
        Ok(tail.join(" | "))
    } else {
        Err(format!(
            "{script} exited {:?}: {}",
            output.status.code(),
            tail.join(" | ")
        ))
    }
}

/// Runs both compilers and re-stamps the patch revision between them.
///
/// `patch` is the same canonical file the editor just saved. On failure the
/// documents may be partially regenerated; the caller reloads the disk state so
/// the editor and the compiled world cannot diverge silently.
pub fn regenerate(root: &Path, patch: &Path) -> RegenReport {
    let mut lines = Vec::new();
    let mut ok = true;

    match run_tool(root, "build_hk_metamap.py", patch) {
        Ok(summary) => lines.push(format!("metamap: {summary}")),
        Err(err) => {
            ok = false;
            lines.push(format!("metamap FAILED: {err}"));
        }
    }
    // The metamap digest changed, so the patch's declared base must follow
    // before the lot compiler reads the same pair.
    let mut revision = match current_revision(root) {
        Some(revision) => revision,
        None => {
            lines.push("cannot read the regenerated documents".into());
            return RegenReport {
                ok: false,
                revision: String::new(),
                lines,
            };
        }
    };
    if let Err(err) = restamp(patch, &revision) {
        ok = false;
        lines.push(format!("restamp FAILED: {err}"));
    }

    if ok {
        match run_tool(root, "build_hk_chunks.py", patch) {
            Ok(summary) => lines.push(format!("lots: {summary}")),
            Err(err) => {
                ok = false;
                lines.push(format!("lots FAILED: {err}"));
            }
        }
        if let Some(current) = current_revision(root) {
            revision = current;
        }
        if let Err(err) = restamp(patch, &revision) {
            ok = false;
            lines.push(format!("restamp FAILED: {err}"));
        }
    }

    lines.push(if ok {
        format!("regenerated: revision {revision}")
    } else {
        format!("regeneration FAILED (revision {revision})")
    });
    RegenReport {
        ok,
        revision,
        lines,
    }
}

/// Rewrites the patch's `base_layout_revision` canonically, keeping its ops.
pub fn restamp(patch: &Path, revision: &str) -> Result<(), String> {
    let text =
        std::fs::read_to_string(patch).map_err(|err| format!("{}: {err}", patch.display()))?;
    let mut document =
        crate::editor::EditorOverrides::parse(&text).map_err(|err| format!("patch: {err}"))?;
    if document.base_layout_revision == revision {
        return Ok(());
    }
    document.base_layout_revision = revision.to_string();
    crate::editor::atomic_write(patch, &document.to_canonical_json())
}
