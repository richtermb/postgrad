# AGENTS.md

Guidance for contributors and coding agents working in this repository.

## What this is

postgrad is a personal macOS app that helps its user retain what they read.
The user shakes the mouse for about two seconds over what they are reading.
postgrad saves a screenshot plus hints (app, window title, URL, window text),
and the user's own local agent CLI (`claude` or `codex`, auto-detected) writes
Markdown notes and flashcards into a vault (default `~/postgrad`). The app
shows a graph of the notes and runs spaced-repetition reviews.

## Layout

- `apps/postgrad`: the Tauri 2 desktop app. React, TypeScript and Vite
  frontend; Rust shell in `src-tauri`.
- `crates/postgrad-core`: platform-independent Rust. Shake detection, vault,
  notes graph, flashcards and scheduling, agent runner.
- `crates/postgrad-a11y`: the macOS focused-window reader (app, title, URL,
  document path, text). Derived from screenpipe.

Vault layout: `inbox/` (raw captures), `concepts/` (one note per concept,
linked with `[[wikilinks]]`, with flashcards and, in its `sources`
frontmatter, what it was learned from), `.trash/` (notes the agent removed:
it marks a note `trash: true` and the app moves it there). Vaults made by
earlier versions also have `sources/` (one note per capture); those notes
stay readable until the user reorganizes.

The vault is also opened in Obsidian, which resolves `[[links]]` by file name
only. So a note's file name is its title (`concepts/Hugo Chávez.md`; the rule
is `vault::note_file_name`) and a link is written with the target's file name.
`migrate::migrate` enforces both without an agent, when a vault is opened and
after every agent run: it renames notes, rewrites links, and moves the empty
notes Obsidian creates for unresolved links to `.trash/`. What it did is
logged in `.postgrad/migration.log`.

## Tooling

- Rust: `cargo`. The toolchain version and targets are pinned in
  `rust-toolchain.toml`.
- JavaScript and TypeScript: `bun`. Never use npm or pnpm.

## Verifying Rust changes

Run these from the repository root. They work on Linux:

```sh
cargo fmt --all --check
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets
```

The macOS code is behind `cfg(target_os = "macos")`, so the commands above do
not compile it on Linux. To type-check it without a Mac or Xcode:

```sh
scripts/typecheck-macos.sh
```

The script sets `DOCS_RS=1`, which lets the Apple-framework dependencies skip
the build steps that need the macOS SDK, and substitutes a stub C compiler for
the bundled SQLite build. This is a type-check only: it does not link or run
anything.

Runtime behaviour on macOS (the shake gesture, the screenshot, the
Accessibility read, permission prompts) can be verified only on a Mac or in
macOS CI. Do not report macOS behaviour as verified from a Linux run.

## Privacy principle

Capture happens only on an explicit user gesture: the mouse shake or the
"Capture now" button. Never add background recording, periodic capture, or
anything that reads the screen without that gesture. postgrad has no account
and no cloud service of its own. The only data that leaves the machine is what
the user's own agent CLI sends to its provider.

## Provenance and license

`crates/postgrad-a11y` is derived from screenpipe
(https://github.com/screenpipe/screenpipe) and remains under the license in
`LICENSE.md`. Do not edit `LICENSE.md` or `NOTICE`.

Every file derived from screenpipe keeps this header as its first line (use
`#` instead of `//` in TOML):

```
// postgrad — derived from screenpipe (https://github.com/screenpipe/screenpipe); see LICENSE.md
```

Keep the header when you edit such a file, and add it to any new file that
copies or adapts screenpipe code. Do not add it to files written from scratch
for postgrad.
