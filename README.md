# Codex Tabs

Keep a code review running in one tab while you fix a failing test in another. Codex Tabs brings your [Codex CLI](https://github.com/openai/codex) sessions and conversation history into one lightweight Mac workspace.

**macOS 14+** · **Rust core** · **MIT license**

![Codex Tabs showing three project tabs, a terminal and a sidebar of recent sessions, using fictional example conversations](docs/workspace.png)

[Install](#install) · [Keyboard shortcuts](#keyboard-shortcuts) · [Setup & troubleshooting](docs/setup.md)

## Install

You’ll need the Xcode Command Line Tools, Rust 1.74 or newer with Cargo, and a working Codex CLI login. On a new Mac, start with the [setup guide](docs/setup.md). Clone this repository using GitHub’s **Code** menu, then run these commands from its parent folder.

```sh
cd codextabs-macos
./build.sh
open "dist/Codex Tabs.app"
```

The build produces a locally signed app for your Mac’s architecture. To keep it, drag **Codex Tabs.app** from **dist** into **Applications**. Rust and the Command Line Tools are build dependencies. Keep the Codex CLI installed for everyday use.

## Your first session

1. Choose **Open Project…** and select a folder. The terminal runs your installed Codex CLI there.
2. Press **⌘T** for another session in the same project, or **⌘O** to work in a different folder.
3. Click a title in **History** to resume it. **Browse all** opens the CLI’s cross-project session picker. Closing a running tab asks for confirmation.

### Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| New session in the active project | ⌘T |
| Open a project folder | ⌘O |
| Browse history across projects | ⌘R |
| Previous / next tab | ⌘⇧[ / ⌘⇧] |
| Close the selected session | ⌘W |

## How it works

One system WebKit view draws the workspace. Each open tab has its own Codex process and pseudoterminal. Terminal output wakes the Rust host as it arrives, and each tab keeps up to 500 lines of scrollback. Saved conversations come from Codex’s own history.

| Component | Responsibility |
| --- | --- |
| [Rust session manager](src/main.rs) | Launch, select, resize and close sessions |
| [PTY implementation](src/pty.rs) | Route keyboard input and bound queued terminal output |
| [History reader](src/history.rs) | Read recent session metadata from the local SQLite index |
| [macOS window](platform/window.m) and [interface](ui/) | Host WebKit, render the tabs and display terminals with xterm.js |

The app launches Codex under your macOS account and uses the CLI’s configured permissions. Recent titles are visible across projects. See [privacy and voice notes](docs/setup.md#privacy-and-voice) before sharing your screen or diagnostic logs.

## License

The application is published under the [MIT License](LICENSE). The bundled terminal components and libc retain their [xterm.js](ui/xterm-LICENSE), [FitAddon](ui/fit-LICENSE) and [libc](libc-LICENSE) notices. Codex Tabs is an independent project. OpenAI distributes the Codex CLI separately.
