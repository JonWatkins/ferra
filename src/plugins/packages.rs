//! Plugin packages: git repositories with a `ferra-plugin.toml` at the
//! root, cloned into the data folder (`~/.local/share/ferra/plugins/<name>`).
//!
//! What's installed is kept in two files in the config folder, so dotfiles
//! reproduce a setup:
//!
//! ```toml
//! # plugins.toml: what you asked for
//! [plugins.todos]
//! source = "someone/ferra-todos"
//! tag = "v0.2.0"                  # if you asked for one
//!
//! # plugins.lock: the exact commit of each
//! [plugins.todos]
//! commit = "4f1c…"
//! ```
//!
//! Everything here is plain file and git work with no editor state, so the
//! clone can run on a thread.
//!
//! Installed plugins are git clones with a `ferra-plugin.toml` manifest
//! (`plugins/packages.rs`, which does only file and git work, so it can run on
//! a thread). `PluginPaths` names the config folder (`plugins.toml`, what was
//! asked for; `plugins.lock`, the commit of each) and the data folder holding
//! one clone per plugin name. `main` gives the standard paths to the app; tests
//! give temporary folders.
//!
//! Every job is a `PackageJob` (install, check for updates, update, restore)
//! the editor hands over as a `PackageRequest`, one at a time, and the app gets
//! a `PackageDone` back. `:plugin_update` is two jobs with a popup between:
//! `check_updates` fetches and lists `HEAD..@{upstream}` (skipping tag clones,
//! whose HEAD is detached, and branches that can't fast-forward); on `y`,
//! `apply_update` runs `merge --ff-only` and checks the plugin again, resetting
//! to the old commit if it no longer loads. `:plugin_install` with no source
//! restores what `plugins.toml` lists but isn't cloned: clone, then `reset
//! --hard` to the locked commit (so the branch, and later updates, stay).
//!
//! A plugin can be a folder of a repository (`owner/repo//plugins/zig`,
//! `Source::path`, kept in `plugins.toml` as `path`): the official plugins
//! share the directory's repository. It's cloned blobless and sparse
//! (`--filter=blob:none --sparse`, then `sparse-checkout set`), so only that
//! folder's files are fetched; with git older than 2.25, which has neither
//! (Debian 10's 2.20), the whole repository is cloned instead
//! (`sparse_clone_works`). `PluginPaths::dir` stays the clone, for git, and
//! `PluginPaths::root`/`Source::root` is the plugin's folder, for its manifest,
//! Lua and grammars. `check_updates` lists only the commits that touch the
//! folder (none: up to date). Index entries without a `repo` are folders of the
//! directory's own repository (`IndexEntry::source`), so a fork of the
//! directory works as it is.
//!
//! `:plugin_browse` is a `Browse` job: `fetch_index` keeps a shallow clone of
//! the `plugin-index` source in the data folder (`.index`, which can't be a
//! plugin's name), fetching and resetting it each time and cloning afresh if
//! the option points somewhere new; if the fetch fails, the last copy is read
//! and the picker says so. The index's entries become picker items whose action
//! is `plugin_install <repo>`, so choosing goes through the same confirm popup.
//!
//! A manifest's `[languages.<name>]` tables are `config::FileType`s.
//! `App::load_package` adds them with `Languages::add`, which refuses a name
//! from ferra's default config, lays the pack's settings under the user's
//! config where that already has the language (field by field: the config wins,
//! so `[languages.rust] options = ...` in config.toml just works), and checks
//! per-language options as the config does. That happens before the plugin's
//! Lua runs, and options are refreshed after; since a buffer's language is
//! detected when asked (`Editor::language_of`) and the language servers are
//! matched to open buffers on every update, open files take the new language at
//! once. `main` is optional: a pack with languages needs no Lua. The app keeps
//! the config's languages and puts them back on reload.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

/// The manifest at a plugin's root.
pub const MANIFEST: &str = "ferra-plugin.toml";
const LIST_FILE: &str = "plugins.toml";
const LOCK_FILE: &str = "plugins.lock";

/// Where plugin packages and their records live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPaths {
    /// The config folder: `plugins.toml` and `plugins.lock`.
    pub config: PathBuf,
    /// Where the clones go, one folder per plugin.
    pub data: PathBuf,
}

impl PluginPaths {
    /// The usual places: ferra's config folder, and
    /// `$XDG_DATA_HOME/ferra/plugins` (or `~/.local/share/ferra/plugins`).
    pub fn standard() -> Option<Self> {
        let config = crate::config::config_dir()?;
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })?
            .join("ferra")
            .join("plugins");
        Some(Self { config, data })
    }

    /// Where plugin `name` is cloned.
    pub fn dir(&self, name: &str) -> PathBuf {
        self.data.join(name)
    }
}

/// `ferra-plugin.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// The ferra versions it works with (`">=0.1"`); any if left out.
    #[serde(default)]
    pub ferra: Option<String>,
    /// The Lua file loaded first, relative to the plugin's root: else
    /// `init.lua`, if there is one (a language pack may have no Lua).
    #[serde(default)]
    pub main: Option<String>,
    /// Languages the plugin adds, as in `config.toml`'s `[languages]`.
    #[serde(default)]
    pub languages: BTreeMap<String, crate::config::FileType>,
    /// Tree-sitter grammars it carries, by language.
    #[serde(default)]
    pub grammars: BTreeMap<String, super::grammars::GrammarSpec>,
    /// Colour themes it carries, by id (what `color-theme` names).
    #[serde(default)]
    pub themes: BTreeMap<String, ThemeSpec>,
}

/// A theme in a theme pack: its name as shown, and its file (the same
/// `"scope" = style` lines as config's `[theme]`, laid over ferra's own).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ThemeSpec {
    pub name: String,
    pub file: String,
    /// `"light"` or `"dark"`, as the picker says.
    #[serde(default)]
    pub kind: Option<String>,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest: Self =
            toml::from_str(text).map_err(|e| format!("{MANIFEST}: {}", e.message()))?;
        check_name(&manifest.name).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if let Some(main) = &manifest.main {
            let inside = Path::new(main)
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
            if main.is_empty() || !inside {
                return Err(format!(
                    "{MANIFEST}: main should be a file inside the plugin, not {main}"
                ));
            }
        }
        for (language, spec) in &manifest.grammars {
            spec.check(language)
                .map_err(|e| format!("{MANIFEST}: {e}"))?;
        }
        for (id, theme) in &manifest.themes {
            let inside = Path::new(&theme.file)
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
            if check_name(id).is_err() || theme.file.is_empty() || !inside {
                return Err(format!(
                    "{MANIFEST}: themes.{id}: an id of lowercase letters, digits and -, and a file inside the plugin"
                ));
            }
        }
        for language in manifest.languages.keys() {
            let ok = !language.is_empty()
                && language.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_')
                });
            if !ok {
                return Err(format!(
                    "{MANIFEST}: invalid language name '{language}' (lowercase letters, digits, - and _)"
                ));
            }
        }
        Ok(manifest)
    }

    /// The Lua file to run for the plugin in `dir`, if it has one. Fails
    /// if `main` names a file that isn't there, or there's nothing to load
    /// at all.
    pub fn main_file(&self, dir: &Path) -> Result<Option<String>, String> {
        match &self.main {
            Some(main) if dir.join(main).is_file() => Ok(Some(main.clone())),
            Some(main) => Err(format!("its main file {main} is missing")),
            None if dir.join("init.lua").is_file() => Ok(Some("init.lua".into())),
            None if !self.languages.is_empty()
                || !self.grammars.is_empty()
                || !self.themes.is_empty() =>
            {
                Ok(None)
            }
            None => Err("it has no init.lua (or main file) and adds no languages or themes".into()),
        }
    }

    /// Reads the manifest of the plugin in `dir`.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dir.join(MANIFEST)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("no {MANIFEST}: not a ferra plugin")
            } else {
                format!("{MANIFEST}: {e}")
            }
        })?;
        Self::parse(&text)
    }

    /// Fails if it doesn't work with ferra `version`.
    pub fn check_ferra(&self, version: &str) -> Result<(), String> {
        let Some(range) = &self.ferra else {
            return Ok(());
        };
        match version_matches(range, version) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!(
                "{} needs ferra {range}, this is {version}",
                self.name
            )),
            Err(e) => Err(format!("{MANIFEST}: ferra = \"{range}\": {e}")),
        }
    }
}

/// Plugin names: lowercase letters, digits and `-`, starting with a
/// letter or digit (they're folder names).
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "invalid plugin name '{name}' (lowercase letters, digits and -)"
        ))
    }
}

/// A version as numbers; missing parts are 0 (`0.1` is `0.1.0`).
fn parse_version(text: &str) -> Result<[u64; 3], String> {
    // Pre-release and build parts (`1.0.0-beta`) are ignored.
    let core = text.split(['-', '+']).next().unwrap_or_default();
    let mut parts = [0; 3];
    let pieces: Vec<&str> = core.split('.').collect();
    if pieces.is_empty() || pieces.len() > 3 {
        return Err(format!("bad version '{text}'"));
    }
    for (slot, piece) in parts.iter_mut().zip(&pieces) {
        *slot = piece
            .trim()
            .parse()
            .map_err(|_| format!("bad version '{text}'"))?;
    }
    Ok(parts)
}

/// Whether `version` is in `range`: comparisons joined by commas
/// (`">=0.1, <0.3"`). `^0.2` (or a bare `0.2`) means compatible versions,
/// as in Cargo: `>=0.2.0, <0.3.0`.
pub fn version_matches(range: &str, version: &str) -> Result<bool, String> {
    let version = parse_version(version)?;
    let mut all = true;
    for part in range.split(',') {
        let part = part.trim();
        let (op, rest) = ["<=", ">=", "<", ">", "=", "^"]
            .iter()
            .find_map(|op| part.strip_prefix(op).map(|rest| (*op, rest)))
            .unwrap_or(("^", part));
        let want = parse_version(rest.trim())?;
        let ok = match op {
            "<=" => version <= want,
            ">=" => version >= want,
            "<" => version < want,
            ">" => version > want,
            "=" => version == want,
            _ => {
                // The first non-zero part (of those written) must match.
                let written = rest.trim().split('.').count();
                let fixed = want
                    .iter()
                    .position(|&n| n != 0)
                    .unwrap_or(written - 1)
                    .min(written - 1);
                version >= want && version[..=fixed] == want[..=fixed]
            }
        };
        all &= ok;
    }
    Ok(all)
}

/// What to install: a git URL (or path) and maybe a tag or branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// As typed (`owner/repo`, a URL or a path), without the `//folder`
    /// or `@tag`.
    pub spec: String,
    pub tag: Option<String>,
    /// The folder in the repository the plugin is in (`plugins/todos`),
    /// if it isn't the repository's root.
    pub path: Option<String>,
}

impl Source {
    /// `owner/repo`, or any git URL or local path, then optionally
    /// `//folder` (a plugin inside the repository) and `@tag`:
    /// `JonWatkins/ferra-plugins//plugins/todos`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        // `@tag` at the end, where it can't be part of a URL's user
        // (`git@host:...`) or a path.
        let (spec, tag) = match text.rsplit_once('@') {
            Some((left, tag))
                if left.contains('/') && !tag.contains(['/', ':']) && !tag.is_empty() =>
            {
                (left, Some(tag.to_string()))
            }
            _ => (text, None),
        };
        // `//folder`, after any `scheme://`.
        let after_scheme = spec.find("://").map_or(0, |i| i + 3);
        let (spec, path) = match spec[after_scheme..].find("//") {
            Some(i) => {
                let at = after_scheme + i;
                (&spec[..at], Some(spec[at + 2..].trim_end_matches('/')))
            }
            None => (spec, None),
        };
        if let Some(path) = path {
            let inside = !path.is_empty()
                && Path::new(path)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)));
            if !inside {
                return Err(format!(
                    "Not a folder in the repository: '{path}' (owner/repo//folder)"
                ));
            }
        }
        if spec.is_empty() || spec.chars().any(char::is_whitespace) || spec.starts_with('-') {
            return Err(format!(
                "Not a plugin to install: '{text}' (owner/repo, or a git URL)"
            ));
        }
        if !is_shorthand(spec) && !looks_like_url_or_path(spec) {
            return Err(format!(
                "Not a plugin to install: '{text}' (owner/repo, or a git URL)"
            ));
        }
        Ok(Self {
            spec: spec.to_string(),
            tag,
            path: path.map(str::to_string),
        })
    }

    /// The plugin's folder in a clone of its repository at `clone`.
    pub fn root(&self, clone: &Path) -> PathBuf {
        match &self.path {
            Some(path) => clone.join(path),
            None => clone.to_path_buf(),
        }
    }

    /// The source a `plugins.toml` entry records.
    pub fn from_wanted(wanted: &Wanted) -> Self {
        Self {
            spec: wanted.source.clone(),
            tag: wanted.tag.clone(),
            path: wanted.path.clone(),
        }
    }

    /// Whether this is the same plugin as `wanted` (repository and folder).
    pub fn same_as(&self, wanted: &Wanted) -> bool {
        self.spec == wanted.source && self.path == wanted.path
    }

    /// What `git clone` is given.
    pub fn url(&self) -> String {
        if is_shorthand(&self.spec) {
            format!("https://github.com/{}.git", self.spec)
        } else if let Some(rest) = self.spec.strip_prefix("~/")
            && let Some(home) = std::env::var_os("HOME")
        {
            PathBuf::from(home).join(rest).display().to_string()
        } else {
            self.spec.clone()
        }
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.spec)?;
        if let Some(path) = &self.path {
            write!(f, "//{path}")?;
        }
        if let Some(tag) = &self.tag {
            write!(f, "@{tag}")?;
        }
        Ok(())
    }
}

/// `owner/repo` on GitHub.
fn is_shorthand(spec: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(spec.split_once('/'), Some((owner, repo)) if part(owner) && part(repo))
}

fn looks_like_url_or_path(spec: &str) -> bool {
    spec.contains("://")
        || spec.starts_with("git@")
        || spec.starts_with('/')
        || spec.starts_with("~/")
        || spec.starts_with("./")
        || spec.starts_with("../")
}

/// One entry of `plugins.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    pub source: String,
    /// The plugin's folder in the repository, if not its root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl PluginPaths {
    /// Where plugin `name`'s files are: its clone, or the folder in it
    /// `plugins.toml` names.
    pub fn root(&self, name: &str, wanted: &Wanted) -> PathBuf {
        match &wanted.path {
            Some(path) => self.dir(name).join(path),
            None => self.dir(name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Locked {
    pub commit: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileOf<T> {
    #[serde(default = "BTreeMap::new")]
    plugins: BTreeMap<String, T>,
}

fn read_file<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<BTreeMap<String, T>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str::<FileOf<T>>(&text)
            .map(|f| f.plugins)
            .map_err(|e| format!("{name}: {}", e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

fn write_file<T: Serialize>(
    path: &Path,
    header: &str,
    plugins: BTreeMap<String, T>,
) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let body = toml::to_string(&FileOf { plugins }).map_err(|e| format!("{name}: {e}"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{name}: {e}"))?;
    }
    std::fs::write(path, format!("{header}\n{body}")).map_err(|e| format!("{name}: {e}"))
}

const LIST_HEADER: &str = "# The plugins ferra loads, kept by :plugin_install and :plugin_remove.";
const LOCK_HEADER: &str = "# The exact commit of each plugin. Written by ferra: don't edit.";

/// `plugins.toml`: the plugins asked for, by name.
pub fn wanted(paths: &PluginPaths) -> Result<BTreeMap<String, Wanted>, String> {
    read_file(&paths.config.join(LIST_FILE))
}

/// `plugins.lock`: each plugin's commit, by name.
pub fn locked(paths: &PluginPaths) -> Result<BTreeMap<String, Locked>, String> {
    read_file(&paths.config.join(LOCK_FILE))
}

/// A plugin as installed.
#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub manifest: Manifest,
    pub source: Source,
    pub commit: String,
    /// Grammars that didn't build (the plugin's installed anyway).
    pub warnings: Vec<String>,
}

impl Installed {
    pub fn short_commit(&self) -> &str {
        &self.commit[..self.commit.len().min(7)]
    }
}

/// Adds (or replaces) a plugin in `plugins.toml` and `plugins.lock`.
pub fn record(paths: &PluginPaths, installed: &Installed) -> Result<(), String> {
    let name = installed.manifest.name.clone();
    let mut list = wanted(paths)?;
    let mut lock = locked(paths)?;
    list.insert(
        name.clone(),
        Wanted {
            source: installed.source.spec.clone(),
            path: installed.source.path.clone(),
            tag: installed.source.tag.clone(),
        },
    );
    lock.insert(
        name,
        Locked {
            commit: installed.commit.clone(),
        },
    );
    write_file(&paths.config.join(LIST_FILE), LIST_HEADER, list)?;
    write_file(&paths.config.join(LOCK_FILE), LOCK_HEADER, lock)
}

/// Removes plugin `name`: its clone, and its lines in `plugins.toml` and
/// `plugins.lock`.
pub fn remove(paths: &PluginPaths, name: &str) -> Result<(), String> {
    check_name(name)?;
    let mut list = wanted(paths)?;
    let mut lock = locked(paths)?;
    let dir = paths.dir(name);
    let listed = list.remove(name).is_some();
    lock.remove(name);
    if !listed && !dir.exists() {
        return Err(format!("No plugin named {name} is installed"));
    }
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    write_file(&paths.config.join(LIST_FILE), LIST_HEADER, list)?;
    write_file(&paths.config.join(LOCK_FILE), LOCK_HEADER, lock)
}

/// What `:plugin_list` shows about one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub source: String,
    /// From its manifest, if it's installed and readable.
    pub version: Option<String>,
    pub description: String,
    /// The languages it adds.
    pub languages: Vec<String>,
    /// The colour themes it carries.
    pub themes: Vec<String>,
    pub commit: Option<String>,
    /// Why it can't be loaded (not cloned, a broken manifest).
    pub problem: Option<String>,
}

/// Every plugin in `plugins.toml`, by name.
pub fn list(paths: &PluginPaths) -> Result<Vec<Listed>, String> {
    let lock = locked(paths)?;
    Ok(wanted(paths)?
        .into_iter()
        .map(|(name, wanted)| {
            let source = Source::from_wanted(&wanted);
            let manifest = Manifest::read(&paths.root(&name, &wanted));
            let commit = lock.get(&name).map(|l| l.commit.clone());
            let (version, description, languages, themes, problem) = match manifest {
                Ok(m) => (
                    Some(m.version),
                    m.description,
                    m.languages.into_keys().collect(),
                    m.themes.into_keys().collect(),
                    None,
                ),
                Err(_) if !paths.dir(&name).is_dir() => (
                    None,
                    String::new(),
                    Vec::new(),
                    Vec::new(),
                    Some("not installed".to_string()),
                ),
                Err(e) => (None, String::new(), Vec::new(), Vec::new(), Some(e)),
            };
            Listed {
                name,
                source: source.to_string(),
                version,
                description,
                languages,
                themes,
                commit,
                problem,
            }
        })
        .collect())
}

/// Runs git with no terminal prompts: ferra owns the terminal, so a
/// password or host-key question would hang. It fails instead.
fn git(dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    let output = command.output().map_err(|e| format!("git: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(
            crate::git::error_line(&String::from_utf8_lossy(&output.stderr))
                .unwrap_or_else(|| "git failed".to_string()),
        )
    }
}

/// Clones `source` into the data folder and checks it's a plugin this
/// ferra can load. Blocking: run it on a thread. `installed` are the names
/// already in use.
pub fn install(
    paths: &PluginPaths,
    source: &Source,
    installed: &[String],
) -> Result<Installed, String> {
    in_temp_clone(paths, |temp| {
        let (manifest, commit) = clone_and_check(source, None, temp)?;
        let name = &manifest.name;
        if installed.contains(name) {
            return Err(format!(
                "A plugin named {name} is already installed (:plugin_remove {name} first)"
            ));
        }
        let dir = paths.dir(name);
        if dir.exists() {
            // Its folder's there but plugins.toml doesn't list it (a reset
            // config folder, dotfiles from elsewhere): the same source's
            // clone is taken back as it is; another can't be replaced
            // unasked, and :plugin_remove can't see it.
            if !is_clone_of(&dir, source) {
                return Err(format!(
                    "{} holds another plugin named {name}, not in plugins.toml: \
                     move it away to install this one",
                    dir.display()
                ));
            }
            let _ = std::fs::remove_dir_all(temp);
            let manifest = check_plugin(&source.root(&dir)).map_err(|e| format!("{name}: {e}"))?;
            let commit = git(Some(&dir), &["rev-parse", "HEAD"])?;
            let warnings = super::grammars::build_all(&source.root(&dir), &manifest);
            return Ok(Installed {
                manifest,
                source: source.clone(),
                commit,
                warnings,
            });
        }
        std::fs::rename(temp, &dir).map_err(|e| format!("{name}: {e}"))?;
        let warnings = super::grammars::build_all(&source.root(&paths.dir(name)), &manifest);
        Ok(Installed {
            manifest,
            source: source.clone(),
            commit,
            warnings,
        })
    })
}

/// Whether `dir` is a clone of `source`: its `origin` is the same
/// repository, holding the plugin's folder.
fn is_clone_of(dir: &Path, source: &Source) -> bool {
    git(Some(dir), &["remote", "get-url", "origin"]).is_ok_and(|url| url == source.url())
        && source.root(dir).is_dir()
}

/// The plugins in `plugins.toml` that aren't cloned (dotfiles brought to a
/// new machine, say).
pub fn missing(paths: &PluginPaths) -> Result<Vec<String>, String> {
    Ok(wanted(paths)?
        .into_keys()
        .filter(|name| !paths.dir(name).exists())
        .collect())
}

/// Clones plugin `name` from its `plugins.toml` source, at the commit in
/// `plugins.lock` if there is one. Blocking.
pub fn restore(paths: &PluginPaths, name: &str) -> Result<Installed, String> {
    let wanted = wanted(paths)?
        .remove(name)
        .ok_or_else(|| format!("{name} isn't in plugins.toml"))?;
    let commit = locked(paths)?.remove(name).map(|l| l.commit);
    let source = Source::from_wanted(&wanted);
    in_temp_clone(paths, |temp| {
        let (manifest, commit) = clone_and_check(&source, commit.as_deref(), temp)?;
        if manifest.name != name {
            return Err(format!(
                "{source} is now called {}, not {name}",
                manifest.name
            ));
        }
        if paths.dir(name).exists() {
            return Err(format!("{name} is already installed"));
        }
        std::fs::rename(temp, paths.dir(name)).map_err(|e| format!("{name}: {e}"))?;
        let warnings = super::grammars::build_all(&source.root(&paths.dir(name)), &manifest);
        Ok(Installed {
            manifest,
            source: source.clone(),
            commit,
            warnings,
        })
    })
    .map_err(|e| format!("{name}: {e}"))
}

/// Runs `work` with a fresh folder beside the plugins, under a name that
/// can't be a plugin's, removing it if `work` fails (on success `work`
/// has renamed it into place, or removed it).
fn in_temp_clone<T>(
    paths: &PluginPaths,
    work: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    std::fs::create_dir_all(&paths.data).map_err(|e| format!("{}: {e}", paths.data.display()))?;
    let temp = paths
        .data
        .join(format!(".installing-{}", std::process::id()));
    if temp.exists() {
        let _ = std::fs::remove_dir_all(&temp);
    }
    let result = work(&temp);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&temp);
    }
    result
}

/// Clones `source` into `temp` (at `commit`, if given) and checks the
/// plugin there. Returns its manifest and commit.
fn clone_and_check(
    source: &Source,
    commit: Option<&str>,
    temp: &Path,
) -> Result<(Manifest, String), String> {
    let url = source.url();
    let temp_arg = temp.to_string_lossy();
    let mut args = vec!["clone", "--quiet"];
    let sparse = source.path.is_some() && sparse_clone_works();
    if sparse {
        // Only the plugin's folder is checked out, and file contents are
        // fetched only for it: a repository of hundreds of plugins stays
        // a small download.
        args.extend(["--filter=blob:none", "--sparse"]);
    }
    if let Some(tag) = &source.tag {
        args.extend(["--branch", tag]);
    }
    args.extend(["--", &url, &temp_arg]);
    git(None, &args).map_err(|e| format!("Couldn't clone {url}: {e}"))?;
    if let Some(path) = &source.path {
        if sparse {
            git(Some(temp), &["sparse-checkout", "set", "--", path])
                .map_err(|e| format!("Couldn't check out {path}: {e}"))?;
        }
        if !temp.join(path).is_dir() {
            return Err(format!("{url} has no folder {path}"));
        }
    }
    if let Some(commit) = commit {
        // `reset` rather than `checkout`, so the branch (and updating) stays.
        git(Some(temp), &["reset", "--quiet", "--hard", commit])
            .map_err(|e| format!("Couldn't go to commit {commit}: {e}"))?;
    }
    let manifest = check_plugin(&source.root(temp)).map_err(|e| format!("{source}: {e}"))?;
    let commit = git(Some(temp), &["rev-parse", "HEAD"])?;
    Ok((manifest, commit))
}

/// Whether this git can clone just a folder: `clone --sparse` and
/// `sparse-checkout` came in git 2.25. Asked once.
fn sparse_clone_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(|| {
        git(None, &["--version"])
            .ok()
            .and_then(|v| git_version(&v))
            .is_some_and(|version| version >= (2, 25))
    })
}

/// `(major, minor)` from `git --version`'s `git version 2.39.3 (Apple
/// Git-146)`.
fn git_version(text: &str) -> Option<(u32, u32)> {
    let number = text
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    let mut parts = number.split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??))
}

/// Reads and checks the plugin in `dir`: its manifest, that it works with
/// this ferra, and that its main file is there.
fn check_plugin(dir: &Path) -> Result<Manifest, String> {
    let manifest = Manifest::read(dir)?;
    manifest.check_ferra(env!("CARGO_PKG_VERSION"))?;
    manifest.main_file(dir)?;
    Ok(manifest)
}

/// New commits for one plugin, found by `check_updates`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub name: String,
    /// Its folder in the repository, if not the root.
    pub path: Option<String>,
    /// The commit it's at, and the one it would move to.
    pub from: String,
    pub to: String,
    /// `abc1234 Subject`, newest first.
    pub commits: Vec<String>,
}

/// What `check_updates` found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checked {
    pub incoming: Vec<Incoming>,
    /// Plugins already at their newest commit.
    pub current: Vec<String>,
    /// Plugins that can't be updated, and why (`name: pinned to v1`).
    pub skipped: Vec<String>,
}

/// Fetches plugins `names` (all of `plugins.toml` if empty) and lists the
/// commits each would gain. Changes nothing but the clones' remote
/// branches. Blocking.
pub fn check_updates(paths: &PluginPaths, names: &[String]) -> Result<Checked, String> {
    let wanted = wanted(paths)?;
    let names: Vec<String> = if names.is_empty() {
        wanted.keys().cloned().collect()
    } else {
        for name in names {
            if !wanted.contains_key(name) {
                return Err(format!("No plugin named {name} is installed"));
            }
        }
        names.to_vec()
    };
    let mut checked = Checked::default();
    for name in names {
        let dir = paths.dir(&name);
        if !dir.is_dir() {
            checked.skipped.push(format!(
                "{name}: not installed (:plugin_install restores it)"
            ));
            continue;
        }
        let dir = Some(dir.as_path());
        // A tag clones as a detached HEAD: there's nothing to follow.
        if git(dir, &["symbolic-ref", "--quiet", "HEAD"]).is_err() {
            let at = wanted[&name].tag.as_deref().unwrap_or("a commit");
            checked.skipped.push(format!("{name}: pinned to {at}"));
            continue;
        }
        if let Err(e) = git(dir, &["fetch", "--quiet"]) {
            checked
                .skipped
                .push(format!("{name}: couldn't fetch ({e})"));
            continue;
        }
        let Ok(to) = git(dir, &["rev-parse", "@{upstream}"]) else {
            checked
                .skipped
                .push(format!("{name}: its branch follows nothing"));
            continue;
        };
        let from = git(dir, &["rev-parse", "HEAD"])?;
        if from == to {
            checked.current.push(name);
            continue;
        }
        if git(dir, &["merge-base", "--is-ancestor", &from, &to]).is_err() {
            checked.skipped.push(format!(
                "{name}: has commits of its own, so it can't fast-forward"
            ));
            continue;
        }
        // A plugin in a folder only gains the commits that touch it.
        let range = format!("{from}..{to}");
        let mut args = vec!["log", "--format=%h %s", &range];
        let path = wanted[&name].path.clone();
        if let Some(path) = &path {
            args.extend(["--", path]);
        }
        let log = git(dir, &args)?;
        if log.is_empty() {
            checked.current.push(name);
            continue;
        }
        checked.incoming.push(Incoming {
            name,
            path,
            from,
            to,
            commits: log.lines().map(str::to_string).collect(),
        });
    }
    Ok(checked)
}

/// Moves a plugin to the commit `check_updates` found, going back if the
/// new version isn't one this ferra can load, and builds its grammars.
/// Returns the new manifest and grammars that didn't build; the caller
/// records the commit. Blocking.
pub fn apply_update(
    paths: &PluginPaths,
    incoming: &Incoming,
) -> Result<(Manifest, Vec<String>), String> {
    let name = &incoming.name;
    let dir = paths.dir(name);
    let dir = Some(dir.as_path());
    git(dir, &["merge", "--quiet", "--ff-only", &incoming.to])
        .map_err(|e| format!("{name}: {e}"))?;
    let root = match &incoming.path {
        Some(path) => paths.dir(name).join(path),
        None => paths.dir(name),
    };
    match check_plugin(&root) {
        Ok(manifest) if manifest.name == *name => {
            let warnings = super::grammars::build_all(&root, &manifest);
            Ok((manifest, warnings))
        }
        result => {
            let _ = git(dir, &["reset", "--quiet", "--hard", &incoming.from]);
            let why = match result {
                Ok(manifest) => format!("it's now called {}", manifest.name),
                Err(e) => e,
            };
            Err(format!("{name}: kept the old version: {why}"))
        }
    }
}

/// Sets plugin `name`'s commit in `plugins.lock`.
pub fn lock(paths: &PluginPaths, name: &str, commit: &str) -> Result<(), String> {
    let mut lock = locked(paths)?;
    lock.insert(
        name.to_string(),
        Locked {
            commit: commit.to_string(),
        },
    );
    write_file(&paths.config.join(LOCK_FILE), LOCK_HEADER, lock)
}

/// One plugin in the directory's `index.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexEntry {
    pub name: String,
    /// `owner/repo` on GitHub (or a git URL); without one, the plugin is
    /// in the directory's own repository, in `path`.
    #[serde(default)]
    pub repo: Option<String>,
    /// The plugin's folder in its repository, if not the root.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// A language pack.
    #[serde(default)]
    pub language: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexFile {
    version: u32,
    #[serde(default)]
    plugin: Vec<IndexEntry>,
}

/// Reads a directory's `index.toml`.
pub fn parse_index(text: &str) -> Result<Vec<IndexEntry>, String> {
    let file: IndexFile =
        toml::from_str(text).map_err(|e| format!("index.toml: {}", e.message().trim()))?;
    if let Some(entry) = file
        .plugin
        .iter()
        .find(|e| e.repo.is_none() && e.path.is_none())
    {
        return Err(format!(
            "index.toml: {} needs a repo, or a path in the directory",
            entry.name
        ));
    }
    if file.version != 1 {
        return Err(format!(
            "index.toml is version {}, this ferra reads version 1 (a newer ferra may be needed)",
            file.version
        ));
    }
    Ok(file.plugin)
}

impl IndexEntry {
    /// What to install, for a directory at `directory` (its entries
    /// without a `repo` are in it).
    pub fn source(&self, directory: &Source) -> String {
        let repo = self.repo.as_deref().unwrap_or(&directory.spec);
        match &self.path {
            Some(path) => format!("{repo}//{path}"),
            None => repo.to_string(),
        }
    }
}

/// The directory's plugins, as `:plugin_browse` lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub entries: Vec<IndexEntry>,
    /// Why this is the copy from last time (the fetch failed), if it is.
    pub stale: Option<String>,
}

/// Fetches the plugin directory at `source` (a shallow clone kept in the
/// data folder, brought up to date each time) and reads its index. If
/// fetching fails, the last copy is used. Blocking.
pub fn fetch_index(paths: &PluginPaths, source: &Source) -> Result<Index, String> {
    // A name that can't be a plugin's.
    let dir = paths.data.join(".index");
    let url = source.url();
    let same_source = git(Some(&dir), &["remote", "get-url", "origin"]).is_ok_and(|u| u == url);
    let mut stale = None;
    if same_source {
        let branch = source.tag.as_deref().unwrap_or("HEAD");
        let fetched = git(
            Some(&dir),
            &["fetch", "--quiet", "--depth", "1", "origin", branch],
        )
        .and_then(|_| git(Some(&dir), &["reset", "--quiet", "--hard", "FETCH_HEAD"]));
        if let Err(e) = fetched {
            stale = Some(e);
        }
    } else {
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::create_dir_all(&paths.data)
            .map_err(|e| format!("{}: {e}", paths.data.display()))?;
        let dir_arg = dir.to_string_lossy();
        let mut args = vec!["clone", "--quiet", "--depth", "1"];
        if let Some(tag) = &source.tag {
            args.extend(["--branch", tag]);
        }
        args.extend(["--", &url, &dir_arg]);
        if let Err(e) = git(None, &args) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("Couldn't get the plugin directory {url}: {e}"));
        }
    }
    let text = std::fs::read_to_string(dir.join("index.toml")).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("{url} has no index.toml: not a plugin directory")
        } else {
            format!("index.toml: {e}")
        }
    })?;
    let entries = parse_index(&text)?;
    if stale.is_none() {
        // When it was last brought up to date (see `cached_index`).
        let _ = std::fs::write(dir.join(".git").join(FETCHED_STAMP), "");
    }
    Ok(Index { entries, stale })
}

/// Touched in the directory's clone each time it's fetched.
const FETCHED_STAMP: &str = "ferra-fetched";

/// The copy of the plugin directory from the last fetch, if there is one
/// for `source`, and how long ago it was fetched.
pub fn cached_index(
    paths: &PluginPaths,
    source: &Source,
) -> Option<(Vec<IndexEntry>, std::time::Duration)> {
    let dir = paths.data.join(".index");
    let url = git(Some(&dir), &["remote", "get-url", "origin"]).ok()?;
    if url != source.url() {
        return None;
    }
    let entries = parse_index(&std::fs::read_to_string(dir.join("index.toml")).ok()?).ok()?;
    let age = std::fs::metadata(dir.join(".git").join(FETCHED_STAMP))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .unwrap_or(std::time::Duration::MAX);
    Some((entries, age))
}

/// A language pack in the plugin directory for a file ferra doesn't know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The pack's name.
    pub name: String,
    /// What to install (`owner/repo//languages/zig`).
    pub source: String,
    pub description: String,
    /// The language it gives the file.
    pub language: String,
}

/// The directory's language pack for a file at `path` whose first line is
/// `first_line`, if one of its packs (kept in the directory, so their
/// manifests are in the copy) recognises it. `skip` are packs not to
/// suggest (installed, declined).
pub fn suggest(
    paths: &PluginPaths,
    directory: &Source,
    entries: &[IndexEntry],
    path: &Path,
    first_line: &str,
    skip: &[String],
) -> Option<Suggestion> {
    let copy = paths.data.join(".index");
    entries.iter().find_map(|entry| {
        let folder = entry.path.as_ref()?;
        if !entry.language || entry.repo.is_some() || skip.contains(&entry.name) {
            return None;
        }
        let manifest = Manifest::read(&copy.join(folder)).ok()?;
        let languages = crate::config::Languages::from_map(manifest.languages);
        let language = languages.detect(Some(path), first_line)?.to_string();
        Some(Suggestion {
            name: entry.name.clone(),
            source: entry.source(directory),
            description: entry.description.clone(),
            language,
        })
    })
}

/// The plugin directory's entry called `name`, from the last fetch.
pub fn find_in_index(paths: &PluginPaths, directory: &Source, name: &str) -> Option<IndexEntry> {
    let (entries, _) = cached_index(paths, directory)?;
    entries.into_iter().find(|e| e.name == name)
}

/// A name no plugin can have (they start with a letter or digit).
const DECLINED_FILE: &str = ".declined";

/// Language packs the user said not to suggest again.
pub fn declined(paths: &PluginPaths) -> Vec<String> {
    std::fs::read_to_string(paths.data.join(DECLINED_FILE))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Remembers not to suggest pack `name` again.
pub fn decline(paths: &PluginPaths, name: &str) -> Result<(), String> {
    let mut names = declined(paths);
    if !names.iter().any(|n| n == name) {
        names.push(name.to_string());
    }
    std::fs::create_dir_all(&paths.data).map_err(|e| e.to_string())?;
    std::fs::write(paths.data.join(DECLINED_FILE), names.join("\n") + "\n")
        .map_err(|e| format!("{DECLINED_FILE}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_versions() {
        assert_eq!(git_version("git version 2.20.1"), Some((2, 20)));
        assert_eq!(
            git_version("git version 2.39.3 (Apple Git-146)"),
            Some((2, 39))
        );
        assert_eq!(git_version("git version 2.45.windows.1"), Some((2, 45)));
        assert_eq!(git_version("something else"), None);
    }

    #[test]
    fn sources() {
        let s = Source::parse("owner/repo").unwrap();
        assert_eq!((s.spec.as_str(), s.tag.as_deref()), ("owner/repo", None));
        assert_eq!(s.url(), "https://github.com/owner/repo.git");

        let s = Source::parse("owner/repo@v1.2").unwrap();
        assert_eq!(s.tag.as_deref(), Some("v1.2"));
        assert_eq!(s.to_string(), "owner/repo@v1.2");

        let s = Source::parse("git@github.com:o/r.git").unwrap();
        assert_eq!(
            (s.spec.as_str(), s.tag.as_deref()),
            ("git@github.com:o/r.git", None)
        );
        let s = Source::parse("git@github.com:o/r.git@main").unwrap();
        assert_eq!(s.tag.as_deref(), Some("main"));
        let s = Source::parse("https://example.com/a/b").unwrap();
        assert_eq!(s.url(), "https://example.com/a/b");
        let s = Source::parse("o/plugins//plugins/todos@v1").unwrap();
        assert_eq!(
            (s.spec.as_str(), s.path.as_deref(), s.tag.as_deref()),
            ("o/plugins", Some("plugins/todos"), Some("v1"))
        );
        assert_eq!(s.to_string(), "o/plugins//plugins/todos@v1");
        assert_eq!(s.root(Path::new("/c")), Path::new("/c/plugins/todos"));
        let s = Source::parse("https://example.com/a/b//x").unwrap();
        assert_eq!(
            (s.spec.as_str(), s.path.as_deref()),
            ("https://example.com/a/b", Some("x"))
        );
        assert!(Source::parse("o/r//../x").is_err());
        assert!(Source::parse("o/r//").is_err());
        let s = Source::parse("/tmp/x@y/repo").unwrap();
        assert_eq!((s.spec.as_str(), s.tag.as_deref()), ("/tmp/x@y/repo", None));

        for bad in ["", "repo", "a b/c", "-x/y", "owner/", "--upload-pack=x/y"] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn indexes() {
        let entries = parse_index(
            "version = 1\n[[plugin]]\nname = \"todos\"\nrepo = \"o/todos\"\ntags = [\"a\"]",
        )
        .unwrap();
        assert_eq!(entries[0].repo.as_deref(), Some("o/todos"));
        let own =
            parse_index("version = 1\n[[plugin]]\nname = \"zig\"\npath = \"plugins/zig\"").unwrap();
        let directory = Source::parse("JonWatkins/ferra-plugins").unwrap();
        assert_eq!(
            own[0].source(&directory),
            "JonWatkins/ferra-plugins//plugins/zig"
        );
        assert!(parse_index("version = 1\n[[plugin]]\nname = \"x\"").is_err());
        assert_eq!(entries[0].tags, ["a"]);
        assert!(!entries[0].language);
        assert!(parse_index("version = 1").unwrap().is_empty());
        assert!(
            parse_index("version = 2")
                .unwrap_err()
                .contains("version 2")
        );
        assert!(parse_index("version = 1\n[[plugin]]\nname = \"x\"").is_err());
    }

    #[test]
    fn version_ranges() {
        let m = |range, version| version_matches(range, version).unwrap();
        assert!(m(">=0.1", "0.1.0"));
        assert!(m(">=0.1, <0.3", "0.2.5"));
        assert!(!m(">=0.1, <0.3", "0.3.0"));
        assert!(m("^0.1", "0.1.9"));
        assert!(!m("^0.1", "0.2.0"));
        assert!(m("0.1", "0.1.3"));
        assert!(m("^1.2", "1.9.0"));
        assert!(!m("^1.2", "2.0.0"));
        assert!(!m("^1.2", "1.1.0"));
        assert!(m("=0.1.0", "0.1.0"));
        assert!(m(">0.1", "0.1.1"));
        assert!(version_matches(">=x", "0.1.0").is_err());
    }

    #[test]
    fn manifests() {
        let m = Manifest::parse("name = \"todos\"\nversion = \"0.1.0\"").unwrap();
        assert_eq!(m.main, None);
        assert!(
            m.main_file(Path::new("/nowhere")).is_err(),
            "nothing to load"
        );

        let m = Manifest::parse(
            "name = \"zig\"\nversion = \"1\"\n[languages.zig]\nextensions = [\"zig\"]\ncomment = \"//\"\nlanguage-server = { command = \"zls\" }",
        )
        .unwrap();
        assert_eq!(
            m.main_file(Path::new("/nowhere")),
            Ok(None),
            "a pure language pack"
        );
        assert_eq!(m.languages["zig"].comment.as_deref(), Some("//"));
        assert!(Manifest::parse("name = \"z\"\nversion = \"1\"\n[languages.Zig]").is_err());
        assert!(
            Manifest::parse("name = \"z\"\nversion = \"1\"\n[languages.zig]\nnope = 1").is_err()
        );
        assert!(m.check_ferra("0.1.0").is_ok());

        let m = Manifest::parse("name = \"t\"\nversion = \"1\"\nferra = \">=9\"").unwrap();
        assert_eq!(
            m.check_ferra("0.1.0").unwrap_err(),
            "t needs ferra >=9, this is 0.1.0"
        );

        for bad in [
            "name = \"Todos\"\nversion = \"1\"",
            "name = \"../x\"\nversion = \"1\"",
            "name = \"t\"\nversion = \"1\"\nmain = \"../x.lua\"",
            "name = \"t\"\nversion = \"1\"\nmain = \"/etc/x.lua\"",
            "name = \"t\"\nversion = \"1\"\nextra = 1",
            "name = \"t\"",
        ] {
            assert!(Manifest::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn records_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let paths = PluginPaths {
            config: dir.path().join("config"),
            data: dir.path().join("data"),
        };
        let installed = Installed {
            manifest: Manifest::parse("name = \"todos\"\nversion = \"0.1.0\"").unwrap(),
            source: Source::parse("o/todos@v1").unwrap(),
            commit: "0123456789abcdef".into(),
            warnings: Vec::new(),
        };
        std::fs::create_dir_all(paths.dir("todos")).unwrap();
        record(&paths, &installed).unwrap();
        let text = std::fs::read_to_string(paths.config.join("plugins.toml")).unwrap();
        assert!(
            text.contains("[plugins.todos]\nsource = \"o/todos\"\ntag = \"v1\""),
            "{text}"
        );
        assert_eq!(locked(&paths).unwrap()["todos"].commit, "0123456789abcdef");

        let listed = list(&paths).unwrap();
        assert_eq!(listed[0].source, "o/todos@v1");
        assert_eq!(
            listed[0].problem.as_deref(),
            Some("no ferra-plugin.toml: not a ferra plugin")
        );

        remove(&paths, "todos").unwrap();
        assert!(wanted(&paths).unwrap().is_empty());
        assert!(!paths.dir("todos").exists());
        assert!(remove(&paths, "todos").is_err());
    }
}
