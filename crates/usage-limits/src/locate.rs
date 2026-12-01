//! Where an agent's program is. An app opened from the Finder gets a short `PATH`, so
//! the places the agents' installers and package managers put them are tried as well.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::Agent;

/// Where `agent`'s program is: the path its [variable](Agent::variable) names if set,
/// read from this app's working folder, else the first found in [`places`].
pub fn locate(agent: Agent) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(agent.variable()) {
        return Some(absolute(PathBuf::from(path)));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = std::env::var_os("PATH");
    find_in(
        &places(agent, path.as_ref(), home.as_deref()),
        agent.program(),
    )
}

/// The folders searched for `agent`'s program, in order: the `PATH`'s, then where the
/// agents' own installers, Homebrew, Bun, npm and Volta put programs.
pub fn places(agent: Agent, path: Option<&OsString>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = path
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .collect();
    if let Some(home) = home {
        places.push(home.join(".local/bin"));
        if agent == Agent::Claude {
            // Where Claude Code's older installer put it.
            places.push(home.join(".claude/local"));
        }
    }
    places.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = home {
        places.extend([".bun/bin", ".npm-global/bin", ".volta/bin"].map(|p| home.join(p)));
    }
    places
}

/// `path` from this app's working folder, since programs are started in another.
fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

/// The first file called `program` in `places`.
pub fn find_in(places: &[PathBuf], program: &str) -> Option<PathBuf> {
    places
        .iter()
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// The `PATH` to start a program found at `program` with: its own folder first, so a
/// script that runs `node` or another program installed beside it finds that, then the
/// usual places, then the `PATH` this app was given.
pub fn child_path(program: &Path) -> OsString {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    dirs.extend(places(Agent::Claude, None, home.as_deref()));
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_should_try_the_path_before_the_usual_folders() {
        let path = OsString::from("/a:/b");
        let places = places(Agent::Codex, Some(&path), Some(Path::new("/home/me")));
        assert_eq!(places[0], PathBuf::from("/a"));
        assert_eq!(places[1], PathBuf::from("/b"));
        assert_eq!(places[2], PathBuf::from("/home/me/.local/bin"));
        assert!(places.contains(&PathBuf::from("/opt/homebrew/bin")));
    }

    #[test]
    fn places_should_include_claudes_old_install_only_for_claude() {
        let home = Some(Path::new("/home/me"));
        let old = PathBuf::from("/home/me/.claude/local");
        assert!(places(Agent::Claude, None, home).contains(&old));
        assert!(!places(Agent::Codex, None, home).contains(&old));
    }

    #[test]
    fn find_in_should_give_the_first_folder_holding_the_program() -> std::io::Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        std::fs::write(second.path().join("codex"), "")?;
        let places = [first.path().to_path_buf(), second.path().to_path_buf()];
        assert_eq!(find_in(&places, "codex"), Some(second.path().join("codex")));
        assert_eq!(find_in(&places, "claude"), None);
        Ok(())
    }

    #[test]
    fn absolute_should_read_a_relative_path_from_the_working_folder() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            absolute(PathBuf::from("e2e/claude")),
            here.join("e2e/claude")
        );
    }

    #[test]
    fn child_path_should_put_the_programs_own_folder_first() {
        let path = child_path(Path::new("/somewhere/bin/claude"));
        assert_eq!(
            std::env::split_paths(&path).next(),
            Some(PathBuf::from("/somewhere/bin"))
        );
    }
}
