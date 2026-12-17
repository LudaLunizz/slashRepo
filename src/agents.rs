//! The coding agents /repo is set up for, in one table that `install` and `uninstall` both walk:
//! how to tell the agent is on this machine, where its /repo file goes (and went before), and how
//! to write it. A new agent is one more row.

use std::path::{Path, PathBuf};

use crate::install::{has, is_ours, put_ours};
use crate::settings::{self, Settings};

const CLAUDE_CMD: &str = include_str!("../commands/repo.md");
const OPENCODE_CMD: &str = include_str!("../commands/opencode/repo.md");
const OPENCODE_PLUGIN: &str = include_str!("../commands/opencode/slashrepo.js");
const GEMINI_CMD: &str = include_str!("../commands/gemini/repo.toml");
const SKILL: &str = include_str!("../skills/repo/SKILL.md");

/// One step of `install`: what it did, or why it failed.
pub type Step = Result<String, String>;

pub struct Agent {
    pub name: &'static str,
    /// on this machine: its config folder is there, or the program is on PATH
    found: fn(&Path) -> bool,
    /// the command or skill file of /repo
    pub file: fn(&Path) -> PathBuf,
    /// where older versions of slashRepo put that file; ours there is taken away
    pub old_file: Option<fn(&Path) -> PathBuf>,
    /// write /repo (Claude Code, Codex, Gemini CLI: and the prompt hook)
    install: fn(&Path, &Path) -> Step,
}

impl Agent {
    pub fn found(&self, h: &Path) -> bool {
        (self.found)(h)
    }

    /// Set /repo up in home `h` for the binary `bin`.
    pub fn install(&self, h: &Path, bin: &Path) -> Step {
        (self.install)(h, bin)
    }
}

pub const AGENTS: [Agent; 6] = [
    // the /repo command + a UserPromptSubmit hook that opens the window (0 tokens)
    Agent {
        name: "Claude Code",
        found: |h| h.join(".claude").is_dir() || has("claude"),
        file: |h| h.join(".claude/commands/repo.md"),
        old_file: None,
        install: claude,
    },
    // the command runs repo-status itself, + a plugin that stops the command before the model
    // sees it (0 tokens). opencode's config is under $XDG_CONFIG_HOME/opencode when that is set,
    // like our repos file
    Agent {
        name: "opencode",
        found: |h| opencode_dir(h).is_dir() || has("opencode"),
        file: |h| opencode_dir(h).join("commands/repo.md"),
        // up to 0.6.1 (opencode reads both `command/` and `commands/`; the second is the current name)
        old_file: Some(|h| opencode_dir(h).join("command/repo.md")),
        install: opencode,
    },
    // the command runs repo-status itself (asks once before it runs a shell command), + a
    // BeforeAgent hook that opens the window for a bare /repo or "repo check" (0 tokens)
    Agent {
        name: "Gemini CLI",
        found: |h| h.join(".gemini/settings.json").is_file() || has("gemini"),
        file: |h| h.join(".gemini/commands/repo.toml"),
        old_file: None,
        install: |h, bin| with_hook(own_file(h, bin, 2, "/repo"), &HOOKS[2], h, bin),
    },
    // a "repo" skill + a UserPromptSubmit hook that opens the window for a bare `$repo` (0 tokens)
    Agent {
        name: "Codex",
        found: |h| codex_dir(h).is_dir() || has("codex"),
        file: |h| h.join(".agents/skills/repo/SKILL.md"),
        old_file: None,
        install: |h, bin| with_hook(own_file(h, bin, 3, "$repo (or pick it in /skills)"), &HOOKS[1], h, bin),
    },
    Agent {
        name: "Antigravity",
        // the IDE (.gemini/antigravity), the shared config, or the CLI on its own (.gemini/antigravity-cli, agy)
        found: |h| {
            [".gemini/antigravity", ".gemini/config", ".gemini/antigravity-cli"].iter().any(|d| h.join(d).is_dir())
                || has("agy")
        },
        file: |h| h.join(".gemini/config/skills/repo/SKILL.md"),
        old_file: None,
        install: |h, bin| own_file(h, bin, 4, "/repo"),
    },
    // Copilot CLI reads the same skill folder as Codex (~/.agents/skills), so one file serves both.
    // Its prompt hook cannot stop a prompt (the output is dropped), so this costs a few tokens.
    Agent {
        name: "Copilot CLI",
        found: |h| copilot_dir(h).is_dir() || has("copilot"),
        file: |h| h.join(".agents/skills/repo/SKILL.md"),
        old_file: None,
        install: |h, bin| {
            own_file(h, bin, 5, "/repo (a skill: a few tokens, Copilot has no hook that can stop a prompt)")
        },
    },
];

/// opencode's plugin that stops /repo before the model sees it.
pub fn opencode_plugin(h: &Path) -> PathBuf {
    opencode_dir(h).join("plugins/slashrepo.js")
}

/// /repo + the plugin. The plugin only goes in when /repo is ours: it would stop the user's own /repo.
fn opencode(h: &Path, bin: &Path) -> Step {
    let done = own_file(h, bin, 1, "/repo")?;
    if !std::fs::read_to_string((AGENTS[1].file)(h)).is_ok_and(|t| is_ours(&t)) {
        return Ok(done);
    }
    let plugin = opencode_plugin(h);
    if !put_ours(&plugin, OPENCODE_PLUGIN)? {
        return Ok(format!("{done} (kept your own {}, so /repo costs a few tokens)", plugin.display()));
    }
    Ok(format!("{done} + plugin (0 tokens)"))
}

/// Where an agent keeps the prompt hook: its JSON file, the event that sees the prompt before the
/// model does, and the timeout in that agent's unit. All three run `repo-status hook`, whose
/// `{"decision":"block"}` each of them takes as "drop this prompt".
pub struct HookSpot {
    pub agent: &'static str,
    pub file: fn(&Path) -> PathBuf,
    pub event: &'static str,
    timeout: u64,
}

pub const HOOKS: [HookSpot; 3] = [
    HookSpot { agent: "Claude Code", file: settings::path, event: "UserPromptSubmit", timeout: 5 },
    // a user hook: Codex runs it only after you trust it once in /hooks
    HookSpot { agent: "Codex", file: |h| codex_dir(h).join("hooks.json"), event: "UserPromptSubmit", timeout: 5 },
    // Gemini CLI counts the timeout in milliseconds
    HookSpot { agent: "Gemini CLI", file: |h| h.join(".gemini/settings.json"), event: "BeforeAgent", timeout: 5000 },
];

/// Put our hook in `spot`'s file. The file is read and changed in memory before anything is
/// written, so a broken one changes nothing. Returns the backup made of the old file, if any.
pub fn add_hook(spot: &HookSpot, h: &Path, bin: &Path) -> Result<Option<PathBuf>, String> {
    let mut s = Settings::of((spot.file)(h))?;
    let [command, old] = our_hooks(h, bin);
    // lint-allow(flattened-error): the error is a message string shown to the user as is
    settings::add_hook(&mut s.value, spot.event, &command, &old, spot.timeout)
        .map_err(|e| format!("{}: {e}", s.path().display()))?;
    s.save()
}

/// /repo was written (`done`); now the hook. A hook that cannot be added fails the step but leaves /repo.
fn with_hook(done: Step, spot: &HookSpot, h: &Path, bin: &Path) -> Step {
    let done = done?;
    match add_hook(spot, h, bin) {
        Ok(backup) => {
            let mut said = format!("{done} + prompt hook");
            if spot.agent == "Codex" {
                said += " (trust it once in Codex: /hooks)";
            }
            if let Some(b) = backup {
                said += &format!("  (backup: {})", b.display());
            }
            Ok(said)
        }
        Err(e) => Err(format!("{done} is set up, but the prompt hook is not: {e}")),
    }
}

/// Codex's home: $CODEX_HOME when that is an absolute path, else ~/.codex.
fn codex_dir(h: &Path) -> PathBuf {
    env_dir("CODEX_HOME").unwrap_or_else(|| h.join(".codex"))
}

/// Copilot CLI's home: $COPILOT_HOME when that is an absolute path, else ~/.copilot.
fn copilot_dir(h: &Path) -> PathBuf {
    env_dir("COPILOT_HOME").unwrap_or_else(|| h.join(".copilot"))
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// opencode's config folder ($XDG_CONFIG_HOME/opencode, default ~/.config/opencode).
fn opencode_dir(h: &Path) -> PathBuf {
    crate::config::config_home(h).join("opencode")
}

/// The command `install` puts in the Claude Code hook.
pub fn hook_command(bin: &Path) -> String {
    format!("{} hook", shell_path(bin))
}

/// The 0.4.x shell hook, replaced by `repo-status hook`.
pub fn old_hook(h: &Path) -> PathBuf {
    h.join(".local/bin/repo-status-hook")
}

/// The hook commands that are ours: the current one and the 0.4.x script.
pub fn our_hooks(h: &Path, bin: &Path) -> [String; 2] {
    [hook_command(bin), old_hook(h).to_string_lossy().into_owned()]
}

/// The text of the file of `AGENTS[i]`. On Windows opencode, Gemini CLI, Codex and Antigravity run
/// `repo-status open` (starts the window, prints one line).
fn text(i: usize, bin: &Path) -> String {
    if !cfg!(windows) {
        return [CLAUDE_CMD, OPENCODE_CMD, GEMINI_CMD, SKILL, SKILL, SKILL][i].into();
    }
    let call = format!("{} open", shell_path(bin));
    let reply = "The line above comes from this command. Reply with exactly that one line and nothing else. Do not run anything.";
    match i {
        0 => CLAUDE_CMD.replace("~/.local/bin/repo-status", "repo-status.exe"),
        1 => format!(
            "---\ndescription: Open the Repo Status window (releases, CI, PRs, issues)\n---\n!`{call}`\n{reply}\n"
        ),
        2 => format!(
            "description = \"Open the Repo Status window (releases, CI, PRs, issues)\"\nprompt = \"\"\"\n!{{{call}}}\n{reply}\n\"\"\"\n"
        ),
        _ => {
            // PowerShell (Codex's shell on Windows): single quotes, nothing expands inside
            let ps = format!("& '{}' open", bin.to_string_lossy().replace('\'', "''"));
            SKILL.replace(
                "setsid -f ~/.local/bin/repo-status >/dev/null 2>&1 </dev/null",
                &format!("{call}\n\nIn PowerShell:\n\n    {ps}"),
            )
        }
    }
}

/// An agent whose /repo is one file of ours: written, or left alone when the user has their own.
/// An older copy of ours in the agent's old place goes, so /repo is not listed twice; a file of the
/// user's own there stays.
fn own_file(h: &Path, bin: &Path, i: usize, done: &str) -> Step {
    let a = &AGENTS[i];
    let path = (a.file)(h);
    if !put_ours(&path, &text(i, bin))? {
        return Ok(format!("kept your own {} (it does not call repo-status), so no /repo here", path.display()));
    }
    let Some(old) = a.old_file.map(|f| f(h)) else { return Ok(done.into()) };
    match std::fs::read_to_string(&old) {
        Ok(t) if is_ours(&t) => {
            // lint-allow(flattened-error): the error is a message string shown to the user as is
            std::fs::remove_file(&old).map_err(|e| format!("{}: {e}", old.display()))?;
            Ok(format!("{done} (moved from {})", old.display()))
        }
        _ => Ok(done.into()),
    }
}

/// /repo + the prompt hook. The hook goes in first: a broken settings.json changes nothing at all.
fn claude(h: &Path, bin: &Path) -> Step {
    let backup = add_hook(&HOOKS[0], h, bin)?;
    let file = (AGENTS[0].file)(h);
    let mut said = String::from("/repo");
    if !put_ours(&file, &text(0, bin))? {
        said =
            format!("kept your own {} (it does not call repo-status); the hook still opens the window", file.display());
    }
    if let Some(backup) = backup {
        said += &format!("  (settings backup: {})", backup.display());
    }
    // the shell hook of 0.4.x is replaced by `repo-status hook`
    if std::fs::read_to_string(old_hook(h)).is_ok_and(|t| t.contains("Repo Status")) {
        // lint-allow(drop-call-result): the 0.4.x hook may already be gone, so there is nothing to report
        let _ = std::fs::remove_file(old_hook(h));
    }
    Ok(said)
}

/// The binary as the agents' shells should call it. Unix: quoted for sh when needed. Windows:
/// forward slashes, in double quotes when needed: the same text then works in Git Bash (Claude
/// Code's hook shell) and cmd.
pub fn shell_path(bin: &Path) -> String {
    let b = bin.to_string_lossy();
    if cfg!(windows) {
        let b = b.replace('\\', "/");
        if b.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-+:".contains(&c)) {
            b
        } else {
            format!("\"{}\"", b.replace('$', "\\$").replace('`', "\\`"))
        }
    } else {
        sh_quote(&b)
    }
}

/// Quote for sh when needed (the hook command is run by a shell).
fn sh_quote(s: &str) -> String {
    if s.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b)) {
        s.into()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rows_are_distinct_and_texts_call_us() {
        let h = Path::new("/h");
        let bin = Path::new("/h/.local/bin/repo-status");
        let files: Vec<PathBuf> = AGENTS.iter().map(|a| (a.file)(h)).collect();
        for (i, f) in files.iter().enumerate() {
            // opencode follows XDG_CONFIG_HOME, which may lie outside the home
            assert!(f.starts_with(h) || f.starts_with(crate::config::config_home(h)), "{}", f.display());
            // Copilot CLI shares Codex's skill on purpose (same text, so one file serves both)
            let shared = AGENTS[i].name == "Copilot CLI" && *f == files[3] && text(i, bin) == text(3, bin);
            assert!(shared || !files[..i].contains(f), "two agents share {}", f.display());
            assert!(is_ours(&text(i, bin)), "{}'s file must call repo-status", AGENTS[i].name);
        }
        assert_eq!(AGENTS[0].name, "Claude Code", "claude() writes AGENTS[0]'s file");
        assert_eq!(sh_quote("/home/a b/x"), "'/home/a b/x'");
        // the old hook is a joined path: `\` before `.local` on Windows
        let old = h.join(".local/bin/repo-status-hook").to_string_lossy().into_owned();
        assert_eq!(our_hooks(h, bin), [format!("{} hook", shell_path(bin)), old]);
    }
}
