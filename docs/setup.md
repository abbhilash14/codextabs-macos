# Set up Codex Tabs

## Prepare your Mac

| Check | What you should see |
| --- | --- |
| `sw_vers -productVersion` | macOS 14 or newer |
| `xcode-select -p` | A path to the Command Line Tools or Xcode |
| `rustc --version` and `cargo --version` | Rust 1.74 or newer, and Cargo |
| `command -v codex` and `codex --version` | An executable path and CLI version |

If the developer tools are missing, run `xcode-select --install` and finish the installer. Install the stable Rust toolchain using [rustup](https://rustup.rs/). Open a fresh Terminal after installation so Cargo is on your PATH.

Follow the [official Codex CLI installation and sign-in instructions](https://developers.openai.com/codex/cli/). Launch `codex` once in Terminal and confirm you can start a session. The desktop app uses that installation and account.

## Build and update

From the repository root, run `./build.sh`. Cargo uses the committed dependency lockfile, then the script packages and checks the signature of `dist/Codex Tabs.app`. Apple Silicon has been tested. The build targets the architecture of the local Mac.

For updates, finish any running sessions, then run `git pull --ff-only` and `./build.sh` again. If you installed the app in Applications, replace that copy and reopen it. Conversation history stays in the CLI’s data directory.

## Troubleshooting

**“Couldn’t find the Codex CLI.”** A Finder-launched app can have a different PATH from your shell. The launcher checks its PATH, then `~/.local/bin`, `/opt/homebrew/bin` and `/usr/local/bin`, among other system paths. If Terminal finds Codex through a version manager, make a working CLI installation available to Finder. For an npm-based install, its Node runtime must also be on the app’s PATH.

**The History sidebar is empty.** Choose **Browse all** or press **⌘R**. This uses `codex resume --all` and also works when the sidebar cannot read a compatible local SQLite index. If you use `CODEX_HOME` or `CODEX_SQLITE_HOME`, check whether Finder sees the same environment as your shell.

**A build fails during linking.** Confirm `xcrun --find clang` succeeds and that the active developer tools match your macOS installation. After upgrading macOS, the Command Line Tools may also need updating.

## Privacy and voice

The sidebar reads a small set of titles and project metadata from Codex’s local index. The app remembers the last project folder in macOS preferences. The bundled interface blocks web connections, while the Codex CLI makes its own service requests.

The app runs with the permissions of your macOS account. Tabs share that account and the same Codex configuration. Use the CLI’s permissions and approval controls to choose what an agent can access.

When you start voice, macOS may request microphone access. Review the app under **System Settings → Privacy & Security → Microphone**. Codex diagnostic logs can contain encoded microphone audio. Avoid attaching raw log databases or session transcripts to public issues.

[Back to the README](../README.md)
