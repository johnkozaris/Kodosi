# Kodosi

Read the [product decisions](docs/PRODUCT.md) first. For UI changes, read the client's
`PRODUCT.md` and `DESIGN.md`. For Ghostty, start with its [provenance](third_party/ghostty/PROVENANCE.md).
Kodosi ships the manuals and workspace templates in `runtime/skills/` to customers.

A Kodosi session has a terminal. A provider owns a conversation. A device session is a sign-in.

## Product boundaries

- Keep shared behavior in `runtime/` and standalone libraries independent of Kodosi.
- Keep full terminal control without sandboxing or permission tiers. Trust participants and their
  agents. Ask the owner in the app before giving anyone new access. Preserve end-to-end encryption,
  identity continuity, bounded resource use and ordered terminal state.
- Leave execution, permissions, settings and conversation storage to the provider. Use disposable
  data for validation. Never reset live databases or touch real provider data or working files.
- Devices update together. Avoid speculative support for old builds. Preserve user data,
  supported upgrade paths and external contracts. Verify changes with a real consumer and add
  a new EF Core migration for live database changes.

## Working here

- Keep dependencies local to the project. Use a fresh worktree from `origin/main` unless your own
  is clean, merged and idle with no unpublished work. Keep at most four idle worktrees per machine.
  Leave other people's worktrees alone. Stop simulators, emulators and containers you start.
- Run the [affected checks](docs/DEVELOPMENT.md#commands) and exercise the real workflow in
  the target app. Use the affected provider or device when its behavior matters.
- Keep focused tests that reproduce a fault or protect a concrete failure boundary such as
  data loss, consent, identity, sharing or protocol behavior. Remove duplication only after
  checking what would go undetected. Prefer observable events or virtual clocks to sleeps.
  Use deadlines to bound hangs.
- Translate new [user-facing text](docs/DEVELOPMENT.md#texts-and-languages) and update translated
  guides with the originals. Keep design rationale in the relevant document and implementation
  details in code.
