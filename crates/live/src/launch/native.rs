//! ROS installed on this computer: every distribution under `/opt/ros`, ROS in conda
//! environments (RoboStack, as on a Mac), and the environment Disrupt itself was
//! started in when a person ran it from a shell with a workspace sourced.
//!
//! Which ROS an install is comes from what `ros_environment` writes into it
//! (`ROS_DISTRO`, `ROS_VERSION`), so a conda environment named `robot` is known as ROS 2
//! Humble; an install without those files is known by its folder's name.

use std::path::{Path, PathBuf};

/// ROS 1 distributions by name, for an install whose files do not say.
pub(crate) const ROS1_DISTROS: [&str; 6] =
    ["noetic", "melodic", "lunar", "kinetic", "jade", "indigo"];
/// ROS 2 distributions, newest first: the order installs are preferred in.
pub(crate) const ROS2_DISTROS: [&str; 8] = [
    "rolling", "kilted", "jazzy", "iron", "humble", "galactic", "foxy", "eloquent",
];

/// Which ROS an install is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosVersion {
    /// ROS 1, launched with `roslaunch`.
    One,
    /// ROS 2, launched with `ros2 launch`.
    Two,
}

impl RosVersion {
    /// The version a distribution of this name is: ROS 1 for those ROS 1 had.
    pub fn of(distro: &str) -> Self {
        if ROS1_DISTROS.contains(&distro) {
            RosVersion::One
        } else {
            RosVersion::Two
        }
    }

    fn number(self) -> u8 {
        match self {
            RosVersion::One => 1,
            RosVersion::Two => 2,
        }
    }
}

/// How a bridge runs under an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    /// Its `setup.bash` is sourced first.
    File(PathBuf),
    /// The environment Disrupt was started in has it sourced already.
    Sourced,
}

/// A ROS on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosInstall {
    /// Its distribution, such as `jazzy` or `noetic`.
    pub distro: String,
    /// ROS 1 or ROS 2.
    pub version: RosVersion,
    /// The folder it is installed in, such as `/opt/ros/jazzy` or a conda environment;
    /// for the environment Disrupt was started in, its first prefix.
    pub root: PathBuf,
    /// How a bridge runs under it.
    pub setup: Setup,
    /// Whether it is a conda environment, whose programs are in its `bin`.
    pub conda: bool,
    /// The prefixes whose `share` holds its packages: the root, or every workspace of
    /// the environment Disrupt was started in.
    pub prefixes: Vec<PathBuf>,
}

impl RosInstall {
    /// Whether the package `name` is installed in it.
    pub fn has(&self, name: &str) -> bool {
        self.prefixes
            .iter()
            .any(|prefix| prefix.join("share").join(name).is_dir())
    }

    /// How a person names it: `ROS 2 Jazzy`.
    pub fn title(&self) -> String {
        format!(
            "ROS {} {}",
            self.version.number(),
            capitalised(&self.distro)
        )
    }

    /// Where it is, as said under its title.
    pub fn place(&self) -> String {
        match self.setup {
            Setup::Sourced => match self.prefixes.len() {
                1 => format!(
                    "The environment Disrupt was started in, {}",
                    self.root.display()
                ),
                n => format!("The environment Disrupt was started in, {n} workspaces"),
            },
            Setup::File(_) if self.conda => format!("Conda environment, {}", self.root.display()),
            Setup::File(_) => self.root.display().to_string(),
        }
    }

    /// The command that installs `package` into it, when one is known.
    pub fn install(&self, package: &str, linux: bool) -> Option<String> {
        let name = format!("ros-{}-{}", self.distro, package.replace('_', "-"));
        if self.conda {
            Some(format!(
                "conda install -p {} -c robostack-staging {name}",
                self.root.display()
            ))
        } else if linux {
            Some(format!("sudo apt install {name}"))
        } else {
            None
        }
    }
}

pub(crate) fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The folders installs are looked for in, each the folder of one install or of many:
/// `/opt/ros`, and each conda's folder of environments in `home`.
pub fn usual_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/opt/ros")];
    if let Some(home) = home {
        for conda in [
            "miniforge3",
            "mambaforge",
            "miniconda3",
            "anaconda3",
            "micromamba",
            ".local/share/mamba",
            "opt/miniconda3",
        ] {
            roots.push(home.join(conda).join("envs"));
        }
        roots.push(home.join(".pixi").join("envs"));
    }
    roots
}

/// What an install's files say it is: (distro, version), from `ros_environment`'s
/// hooks (ROS 2's under `share`, ROS 1's under `etc/catkin/profile.d`).
fn said(dir: &Path) -> (Option<String>, Option<RosVersion>) {
    let hooks = [
        dir.join("share/ros_environment/environment"),
        dir.join("etc/catkin/profile.d"),
    ];
    let mut distro = None;
    let mut version = None;
    for folder in hooks {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            if name.contains("ros_distro") && distro.is_none() {
                distro = value_after(&text, "ROS_DISTRO");
            } else if name.contains("ros_version") && version.is_none() {
                version = value_after(&text, "ROS_VERSION").and_then(|v| match v.as_str() {
                    "1" => Some(RosVersion::One),
                    "2" => Some(RosVersion::Two),
                    _ => None,
                });
            }
        }
    }
    (distro, version)
}

/// The word after `name` and `=` or `;` in a hook (`export ROS_DISTRO=jazzy`,
/// `set;ROS_DISTRO;jazzy`).
fn value_after(text: &str, name: &str) -> Option<String> {
    let at = text.find(name)? + name.len();
    let rest = text[at..].trim_start_matches(['=', ';', '"', '\'', ' ']);
    let word: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    (!word.is_empty() && !word.starts_with('@')).then_some(word)
}

/// The install in `dir`, if it is one: a `setup.bash` beside ROS's own files.
fn install_in(dir: &Path) -> Option<RosInstall> {
    let setup = dir.join("setup.bash");
    if !setup.is_file() {
        return None;
    }
    // Any folder of installs holds only ROS (`/opt/ros`); a conda environment is ROS
    // only when ROS's own files are in it.
    let conda = dir.join("conda-meta").is_dir();
    let marked = dir.join("share/ros_environment").is_dir()
        || dir.join("etc/catkin/profile.d").is_dir()
        || dir.join("_setup_util.py").is_file();
    if conda && !marked {
        return None;
    }
    let (said_distro, said_version) = said(dir);
    let folder = dir.file_name()?.to_str()?.to_owned();
    let distro = said_distro.unwrap_or(folder);
    let version = said_version.unwrap_or_else(|| {
        if dir.join("_setup_util.py").is_file() || dir.join("share/catkin").is_dir() {
            RosVersion::One
        } else {
            RosVersion::of(&distro)
        }
    });
    Some(RosInstall {
        distro,
        version,
        root: dir.to_owned(),
        setup: Setup::File(setup),
        conda,
        prefixes: vec![dir.to_owned()],
    })
}

/// What Disrupt's own environment has sourced, if anything: `ROS_DISTRO` with the
/// prefixes of `AMENT_PREFIX_PATH` (ROS 2) or `CMAKE_PREFIX_PATH` (ROS 1).
pub fn sourced(
    ros_distro: Option<&str>,
    ament: Option<&std::ffi::OsStr>,
    cmake: Option<&std::ffi::OsStr>,
) -> Option<RosInstall> {
    let distro = ros_distro?.trim();
    if distro.is_empty() {
        return None;
    }
    let version = RosVersion::of(distro);
    let listed = match version {
        RosVersion::Two => ament,
        RosVersion::One => cmake,
    }?;
    let prefixes: Vec<PathBuf> = std::env::split_paths(listed)
        .filter(|p| p.is_dir())
        .collect();
    let root = prefixes.first()?.clone();
    Some(RosInstall {
        distro: distro.to_owned(),
        version,
        root,
        setup: Setup::Sourced,
        conda: false,
        prefixes,
    })
}

/// Every ROS installed under `roots` (each an install, or a folder of them), with the
/// environment Disrupt was started in when it adds a workspace to them, preferred
/// first: the one `ROS_DISTRO` names, then ROS 2 before ROS 1, newest first.
pub fn find_ros(
    roots: &[PathBuf],
    ros_distro: Option<&str>,
    started_in: Option<RosInstall>,
) -> Vec<RosInstall> {
    let mut found: Vec<RosInstall> = Vec::new();
    for root in roots {
        if let Some(install) = install_in(root) {
            found.push(install);
            continue;
        }
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        dirs.sort();
        found.extend(dirs.iter().filter_map(|dir| install_in(dir)));
    }
    found.dedup_by(|a, b| a.root == b.root);
    // Only a workspace more than an install already found is worth a line of its own.
    if let Some(env) = started_in
        && !(env.prefixes.len() == 1 && found.iter().any(|i| i.root == env.prefixes[0]))
    {
        found.push(env);
    }
    let rank = |install: &RosInstall| {
        let named = Some(install.distro.as_str()) != ros_distro;
        let order = match install.version {
            RosVersion::Two => ROS2_DISTROS
                .iter()
                .position(|d| *d == install.distro)
                .unwrap_or(ROS2_DISTROS.len()),
            RosVersion::One => {
                ROS2_DISTROS.len()
                    + 1
                    + ROS1_DISTROS
                        .iter()
                        .position(|d| *d == install.distro)
                        .unwrap_or(ROS1_DISTROS.len())
            }
        };
        // The environment Disrupt was started in comes before the plain install.
        let plain = install.setup != Setup::Sourced;
        (named, order, plain, install.root.clone())
    };
    found.sort_by_key(rank);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An install as `/opt/ros/<distro>` looks, with `packages` in its `share`.
    pub(crate) fn install(root: &Path, distro: &str, packages: &[&str]) -> PathBuf {
        let dir = root.join(distro);
        std::fs::create_dir_all(dir.join("share/ros_environment")).expect("made");
        std::fs::write(dir.join("setup.bash"), "").expect("written");
        for package in packages {
            std::fs::create_dir_all(dir.join("share").join(package)).expect("made");
        }
        dir
    }

    #[test]
    fn find_ros_should_take_each_folder_with_a_setup_file() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "jazzy", &[]);
        std::fs::create_dir_all(root.path().join("empty")).expect("made");
        let found = find_ros(&[root.path().to_owned()], None, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title(), "ROS 2 Jazzy");
        assert_eq!(
            found[0].setup,
            Setup::File(root.path().join("jazzy/setup.bash"))
        );
    }

    #[test]
    fn find_ros_should_know_ros_1_by_its_setup_utility_whatever_its_name() {
        let root = tempfile::tempdir().expect("made");
        let dir = install(root.path(), "custom", &[]);
        std::fs::write(dir.join("_setup_util.py"), "").expect("written");
        let found = find_ros(&[root.path().to_owned()], None, None);
        assert_eq!(found[0].version, RosVersion::One);
    }

    #[test]
    fn find_ros_should_know_a_conda_environment_by_what_ros_environment_wrote() {
        let envs = tempfile::tempdir().expect("made");
        let dir = envs.path().join("robot");
        std::fs::create_dir_all(dir.join("conda-meta")).expect("made");
        std::fs::create_dir_all(dir.join("share/ros_environment/environment")).expect("made");
        std::fs::write(
            dir.join("share/ros_environment/environment/1.ros_distro.sh"),
            "export ROS_DISTRO=humble\n",
        )
        .expect("written");
        std::fs::write(
            dir.join("share/ros_environment/environment/1.ros_version.dsv"),
            "set;ROS_VERSION;2\n",
        )
        .expect("written");
        std::fs::write(dir.join("setup.bash"), "").expect("written");
        let found = find_ros(&[envs.path().to_owned()], None, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title(), "ROS 2 Humble");
        assert!(found[0].conda);
        assert_eq!(
            found[0].install("foxglove_bridge", false).as_deref(),
            Some(
                format!(
                    "conda install -p {} -c robostack-staging ros-humble-foxglove-bridge",
                    dir.display()
                )
                .as_str()
            )
        );
    }

    #[test]
    fn find_ros_should_pass_over_a_folder_with_a_setup_file_that_is_not_ros() {
        let envs = tempfile::tempdir().expect("made");
        let dir = envs.path().join("science");
        std::fs::create_dir_all(dir.join("conda-meta")).expect("made");
        std::fs::write(dir.join("setup.bash"), "").expect("written");
        assert!(find_ros(&[envs.path().to_owned()], None, None).is_empty());
    }

    #[test]
    fn find_ros_should_prefer_the_distro_ros_distro_names_then_ros_2_newest_first() {
        let root = tempfile::tempdir().expect("made");
        for distro in ["noetic", "humble", "jazzy"] {
            install(root.path(), distro, &[]);
        }
        let roots = [root.path().to_owned()];
        let distros = |named: Option<&str>| -> Vec<String> {
            find_ros(&roots, named, None)
                .into_iter()
                .map(|i| i.distro)
                .collect()
        };
        assert_eq!(distros(None), ["jazzy", "humble", "noetic"]);
        assert_eq!(distros(Some("noetic")), ["noetic", "jazzy", "humble"]);
        assert_eq!(find_ros(&roots, None, None)[2].version, RosVersion::One);
    }

    #[test]
    fn find_ros_should_find_nothing_where_there_is_no_folder() {
        assert!(find_ros(&[PathBuf::from("/nowhere/at/all")], None, None).is_empty());
    }

    #[test]
    fn sourced_should_take_the_workspaces_disrupt_was_started_with() {
        let root = tempfile::tempdir().expect("made");
        let base = install(root.path(), "jazzy", &[]);
        let workspace = root.path().join("ws/install");
        std::fs::create_dir_all(workspace.join("share/foxglove_bridge")).expect("made");
        let listed = std::env::join_paths([&workspace, &base]).expect("joined");
        let env = sourced(Some("jazzy"), Some(&listed), None).expect("sourced");
        assert_eq!(env.setup, Setup::Sourced);
        assert!(env.has("foxglove_bridge"));
        assert_eq!(
            env.place(),
            "The environment Disrupt was started in, 2 workspaces"
        );
        // Beside the plain install, which lacks the bridge, it comes first.
        let found = find_ros(&[root.path().to_owned()], Some("jazzy"), Some(env));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].setup, Setup::Sourced);
    }

    #[test]
    fn sourced_should_add_nothing_when_it_is_only_an_install_already_found() {
        let root = tempfile::tempdir().expect("made");
        let base = install(root.path(), "jazzy", &[]);
        let env = sourced(Some("jazzy"), Some(base.as_os_str()), None);
        let found = find_ros(&[root.path().to_owned()], None, env);
        assert_eq!(found.len(), 1);
        assert!(sourced(None, Some(base.as_os_str()), None).is_none());
    }

    #[test]
    fn install_should_name_the_apt_package_on_linux_and_nothing_elsewhere() {
        let root = tempfile::tempdir().expect("made");
        install(root.path(), "noetic", &[]);
        let noetic = &find_ros(&[root.path().to_owned()], None, None)[0];
        assert_eq!(
            noetic.install("rosbridge_server", true).as_deref(),
            Some("sudo apt install ros-noetic-rosbridge-server")
        );
        assert_eq!(noetic.install("rosbridge_server", false), None);
    }

    #[test]
    fn value_after_should_read_each_way_a_hook_writes_it() {
        assert_eq!(
            value_after("export ROS_DISTRO=jazzy\n", "ROS_DISTRO").as_deref(),
            Some("jazzy")
        );
        assert_eq!(
            value_after("set;ROS_DISTRO;humble", "ROS_DISTRO").as_deref(),
            Some("humble")
        );
        assert_eq!(
            value_after("export ROS_DISTRO=\"noetic\"", "ROS_DISTRO").as_deref(),
            Some("noetic")
        );
        assert_eq!(value_after("ROS_DISTRO=@ROS_DISTRO@", "ROS_DISTRO"), None);
    }
}
