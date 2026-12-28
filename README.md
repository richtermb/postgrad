# postgrad

postgrad is a personal macOS app that helps you retain what you read.

When something on screen is worth keeping (a Wikipedia article, a PDF, a
paper), shake the mouse for about two seconds. postgrad saves a screenshot and
a few hints about what you were looking at, and your own local agent CLI turns
that into Markdown notes and flashcards. The app then shows a graph of
everything you have learned and schedules spaced-repetition reviews so the
material sticks.

This project is under development. Nothing here has been released.

![The graph view with a note open](docs/screenshots/graph.png)

| Review | Inbox |
| --- | --- |
| ![A flashcard review](docs/screenshots/review.png) | ![The capture inbox](docs/screenshots/inbox.png) |

The screenshots show built-in sample data.

## How it works

1. **Capture.** Shake the mouse for about two seconds over what you are
   reading, or press "Capture now" in the app. postgrad saves a screenshot
   plus hints: the app name, the window title, the URL, and the window's text
   when it is available.
2. **Notes.** postgrad hands the capture to your local agent CLI: Claude Code
   (`claude`) or OpenAI Codex (`codex`), whichever it detects. The screenshot
   and hints tell the agent what the topic is; the agent writes thorough notes
   about it.
3. **Vault.** The notes go into a vault of plain Markdown files, by default
   `~/postgrad`:
   - `inbox/` holds the raw captures.
   - `concepts/` holds one note per concept, linked to other notes with
     `[[wikilinks]]`, each with flashcards and a record of where you read
     about it.
   - `.trash/` holds notes the agent removed, so you can get them back.
4. **Graph and review.** The app shows an Obsidian-like graph of the notes and
   runs spaced-repetition reviews of the flashcards, using FSRS-style
   scheduling.

5. **Tutor.** For anything flashcards are too shallow for, start a tutoring
   session on a note or a topic. Your local agent acts as a Socratic tutor
   inside the app: a short diagnostic, then one question at a time, with a
   skill map of levels 0 to 5 per subskill that only rises on demonstrated
   understanding. The tutor reads your vault and never edits it.

6. **Graph chat.** On the graph, open the chat to manage the vault in plain
   language: merge duplicates, retitle, split, relink or delete notes. Deleted
   notes go to `.trash/` inside the vault.

The vault is plain Markdown and also opens in Obsidian: a note's file name is
its title, so `[[links]]` resolve there too.

![A tutoring session with its skill map](docs/screenshots/tutor.png)

![Merging two notes through the graph chat](docs/screenshots/graph-chat.png)

## Privacy

- Nothing is recorded in the background. A capture happens only when you make
  the shake gesture or press "Capture now".
- There is no account and postgrad has no cloud service of its own.
- The only thing that leaves your machine is what your own agent CLI sends to
  its provider when it writes the notes.

## Requirements

- macOS
- Rust (the version is pinned in `rust-toolchain.toml`)
- [bun](https://bun.sh)
- Xcode command line tools
- Claude Code or Codex, installed and signed in

macOS permissions:

- **Screen Recording** (required): used to take the screenshot.
- **Accessibility** (optional): improves the title, URL and text hints.

## Building

On a Mac, from the repository root:

```sh
cd apps/postgrad
bun install
bun run tauri dev
```

That runs the app in development mode. To build a standalone app bundle
(`postgrad.app` and a `.dmg`, under `target/release/bundle/`):

```sh
cd apps/postgrad
bun install
bun run tauri build
```

The build is unsigned. The interface can also be run on its own in a browser,
against built-in sample data, with `bun run dev` (http://localhost:1420).

### First run

1. Open postgrad and go to Settings. Grant **Screen Recording** when asked,
   then quit and reopen postgrad (macOS applies that permission on restart).
   Granting **Accessibility** is optional and adds the window title, URL and
   text to each capture.
2. Check that Settings shows a detected agent (`claude` or `codex`).
3. Open something to read, and shake the mouse side to side for about two
   seconds. You should hear a sound and see the capture appear in the Inbox;
   the agent then writes the notes, and they appear in the graph.

Closing the window keeps postgrad running in the menu bar so it can keep
listening for the shake. Quit from the menu bar icon.

### Status

The Rust and frontend test suites pass, and the macOS code type-checks, but as
of this writing the app has not been run on a Mac. The tutor has been run for
two turns against the real `claude` CLI; the capture-to-notes run has only
been tested against stand-in scripts, and `codex` has not been run at all.

## Repository layout

| Path | Contents |
| --- | --- |
| `apps/postgrad` | The Tauri 2 desktop app: a React, TypeScript and Vite frontend, with the Rust shell in `src-tauri`. |
| `crates/postgrad-core` | Platform-independent Rust: shake detection, the vault, the notes graph, flashcards and scheduling, and the agent runner. |
| `crates/postgrad-a11y` | The macOS focused-window reader (app, title, URL, document path, text). Derived from screenpipe. |

See `AGENTS.md` for contributor and agent guidance.

## License and attribution

`crates/postgrad-a11y` is derived from the accessibility crate of
[screenpipe](https://github.com/screenpipe/screenpipe), copyright (c)
2024-2026 Negentropy Labs, Inc. (dba Screenpipe). It remains under the
Screenpipe Commercial License, which is reproduced unchanged in
[LICENSE.md](LICENSE.md). Files derived from screenpipe carry a header that
says so.

In summary, and with `LICENSE.md` as the authoritative text: that license
permits using, copying, modifying and running the code at no charge for
personal, non-commercial use, for non-profit, educational or research use, and
for evaluation, development and testing for up to seven days. Any commercial
use requires a commercial license from Negentropy Labs, and the licensor
retains ownership of the licensed work, including modifications to it.

The tutor prompt is adapted from the socratic-tutor skill in
[Jane Street's agent_skills](https://github.com/janestreet/agent_skills),
copyright (c) 2026 Jane Street Group, LLC, under the MIT License.

postgrad is an independent project. It is not affiliated with or endorsed by
Negentropy Labs or screenpipe. See [NOTICE](NOTICE) for the short form of this
statement.
