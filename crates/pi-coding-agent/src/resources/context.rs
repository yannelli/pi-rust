//! Context files (`AGENTS.override.md`, `AGENTS.md`, `CLAUDE.md`, ...), ported from
//! `loadProjectContextFiles` in upstream `core/resource-loader.ts`.

use std::path::{Path, PathBuf};

use super::path_compare::{is_path_within, paths_equal};
use super::paths::{absolute, canonicalize};

/// Candidate names in each directory; the first existing file wins.
pub const CONTEXT_FILE_NAMES: [&str; 5] = ["AGENTS.override.md", "AGENTS.md", "AGENTS.MD", "CLAUDE.md", "CLAUDE.MD"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextFile {
    pub path: PathBuf,
    pub content: String,
}

/// The context file of one directory. Directories named like context files are skipped.
pub fn context_file_in(dir: &Path) -> Option<ContextFile> {
    CONTEXT_FILE_NAMES.iter().find_map(|name| {
        let path = dir.join(name);
        if !path.is_file() {
            return None;
        }
        match std::fs::read_to_string(&path) {
            Ok(content) => Some(ContextFile { path, content: content.trim_start_matches('\u{feff}').to_string() }),
            Err(error) => {
                eprintln!("Warning: Could not read {}: {error}", path.display());
                None
            }
        }
    })
}

struct GitPaths {
    repo_dir: PathBuf,
    common_git_dir: PathBuf,
    /// The worktree's own git dir, when a `commondir` file names the shared one.
    worktree_git_dir: Option<PathBuf>,
}

/// The nearest `.git` directory or `gitdir:` file, with the shared git dir of a linked worktree.
fn find_git_paths(cwd: &Path) -> Option<GitPaths> {
    for dir in cwd.ancestors() {
        let git_path = dir.join(".git");
        let Ok(meta) = std::fs::metadata(&git_path) else { continue };
        if meta.is_file() {
            let content = std::fs::read_to_string(&git_path).ok()?;
            let Some(target) = content.trim().strip_prefix("gitdir: ") else { continue };
            let git_dir = super::paths::normalize(&dir.join(target.trim()));
            if !git_dir.join("HEAD").exists() {
                return None;
            }
            let (common_git_dir, worktree_git_dir) = match std::fs::read_to_string(git_dir.join("commondir")) {
                Ok(common) => (super::paths::normalize(&git_dir.join(common.trim())), Some(git_dir)),
                Err(_) => (git_dir, None),
            };
            return Some(GitPaths { repo_dir: dir.to_path_buf(), common_git_dir, worktree_git_dir });
        }
        if meta.is_dir() {
            return git_path.join("HEAD").exists().then(|| GitPaths {
                repo_dir: dir.to_path_buf(),
                common_git_dir: git_path,
                worktree_git_dir: None,
            });
        }
    }
    None
}

/// Whether the repository lists this worktree: its git dir is in the repository's `worktrees`
/// folder and names this folder's `.git` file, as `git worktree add` writes it. A `.git` file
/// alone is no proof, because any folder can hold one that names another repository.
fn repository_lists_worktree(git: &GitPaths) -> bool {
    let Some(git_dir) = &git.worktree_git_dir else { return false };
    let Ok(back_link) = std::fs::read_to_string(git_dir.join("gitdir")) else { return false };
    let back_link = super::paths::normalize(&git_dir.join(back_link.trim()));
    canonicalize(git_dir).parent() == Some(canonicalize(&git.common_git_dir).join("worktrees").as_path())
        && canonicalize(&back_link) == canonicalize(&git.repo_dir.join(".git"))
}

/// In a linked git worktree, the worktree root and the main checkout root. `None` in a main
/// checkout, a submodule, or outside git, and for a `.git` file the repository does not confirm:
/// saved trust and project config follow the main checkout.
pub(crate) fn linked_worktree_roots(cwd: &Path) -> Option<(PathBuf, PathBuf)> {
    let git = find_git_paths(cwd)?;
    if git.common_git_dir.file_name()? != ".git" || !repository_lists_worktree(&git) {
        return None;
    }
    let main_root = git.common_git_dir.parent()?.to_path_buf();
    (main_root != git.repo_dir).then_some((git.repo_dir, main_root))
}

/// In a linked git worktree, the directory of the main checkout that matches `cwd`.
pub fn main_checkout_dir(cwd: &Path) -> Option<PathBuf> {
    let (worktree_root, main_root) = linked_worktree_roots(cwd)?;
    Some(main_root.join(cwd.strip_prefix(&worktree_root).ok()?))
}

/// In a linked worktree nested inside its main checkout, the main checkout's context file
/// that the worktree's own copy shadows. Returned in canonical form.
fn find_shadowed_context_file(cwd: &Path) -> Option<PathBuf> {
    let git = find_git_paths(cwd)?;
    let common_git_dir = canonicalize(&git.common_git_dir);
    let worktree_root = canonicalize(&git.repo_dir);
    let main_root = common_git_dir.parent()?.to_path_buf();
    if paths_equal(&worktree_root, &main_root) || !is_path_within(&main_root, &worktree_root) {
        return None;
    }
    if !paths_equal(&canonicalize(&main_root.join(".git")), &common_git_dir) {
        return None;
    }
    let worktree_file = context_file_in(&worktree_root)?;
    Some(main_root.join(worktree_file.path.file_name()?))
}

/// The agent directory's context file, then one per directory from the filesystem root
/// down to `cwd`. Context files load whether or not the project is trusted.
pub fn load_project_context_files(cwd: &Path, agent_dir: &Path) -> Vec<ContextFile> {
    load_context_files_up_to(cwd, agent_dir, None)
}

/// [`load_project_context_files`], searching no directory above `ceiling` when one is given.
pub(crate) fn load_context_files_up_to(cwd: &Path, agent_dir: &Path, ceiling: Option<&Path>) -> Vec<ContextFile> {
    let cwd = absolute(cwd);
    let ceiling = ceiling.map(absolute);
    let mut files: Vec<ContextFile> = context_file_in(&absolute(agent_dir)).into_iter().collect();
    let shadowed = find_shadowed_context_file(&cwd);
    let mut ancestors = Vec::new();
    let below_ceiling = |dir: &&Path| ceiling.as_ref().is_none_or(|ceiling| dir.starts_with(ceiling));
    for dir in cwd.ancestors().take_while(below_ceiling) {
        let Some(file) = context_file_in(dir) else { continue };
        let is_shadowed = shadowed.as_ref().is_some_and(|shadowed| {
            file.path.file_name().is_some_and(|name| paths_equal(&canonicalize(dir).join(name), shadowed))
        });
        let seen = files.iter().chain(&ancestors).any(|existing: &ContextFile| existing.path == file.path);
        if !is_shadowed && !seen {
            ancestors.push(file);
        }
    }
    ancestors.reverse();
    files.extend(ancestors);
    files
}
