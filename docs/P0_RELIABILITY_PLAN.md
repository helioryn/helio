# P0 reliability plan

Branch: `feat/p0-file-operations` · from the approved audit (`33a1ffc`) · no
application code from the audit branch is modified by this plan.

The goal is a trustworthy local-first application. Each unit is implemented,
tested, reported, and stopped for review. No unit combines unrelated refactors.

## Unit 1 — Delete a note safely (this unit)

**Behaviour:** move one watched Markdown note into a recoverable trash, refresh
the index and link graph, confirm before deleting, and offer undo.

**Files**

- `crates/helio-core/src/vault.rs` — trash directory validation, atomic move,
  restore, path/id checks.
- `crates/helio-core/src/index.rs` — `delete_note` / `restore_note` wrappers that
  refresh the index and leave the file safe if refresh fails.
- `crates/helio-core/tests/file_ops_tests.rs` — exact bytes, index/graph
  consistency, collisions, traversal, symlinks, failed-trash, double restore.
- `apps/desktop/src-tauri/src/lib.rs` — `delete_note` / `restore_note` commands.
- `apps/desktop/src/api.ts`, `apps/desktop/src/main.ts`,
  `apps/desktop/src/styles.css` — confirmation dialog, delete action, undo toast,
  in-memory refresh.
- `docs/P0_RELIABILITY_PLAN.md` — this plan.

**Dependencies and decisions**

- Trash lives at `.trash/helio/<id>/<original path>`, not under `.helio/`, so
  rebuilding the disposable index never destroys deleted notes. `.trash` is
  already an ignored directory, so the watcher and index never see it.
- The move is a single `rename` on the same filesystem. If setup or rename fails,
  the original file is untouched. The index refresh happens after the move; a
  failed refresh leaves the note in trash and reports the trash id, never deletes
  or overwrites it.
- Restore refuses if the original path is occupied. It never overwrites.
- Undo is session-level UI over the durable trash: the toast is convenient, the
  trash directory is the recovery path.
- Confirmation is an in-app dialog with Cancel focused, Escape to cancel, and
  Enter to confirm only after the destructive action is explicit.

**Tests**

- Delete preserves bytes exactly (frontmatter, CRLF, Unicode).
- Original gone, trash file present, index count/search/backlinks/ghosts update.
- Restore returns bytes exactly and resolves links again.
- Restore refuses a collision and leaves both notes intact.
- Traversal, absolute/drive paths, hidden/`.helio`, symlinked notes, and a
  symlinked/occupied `.trash` are refused without touching the original.
- Double restore fails safely.
- `cargo fmt`, clippy, core tests, desktop check, frontend build.

## Unit 2 — Rename and move a note

Atomic `rename`, collision refusal, exact byte preservation, index rename
detection (content hash) that keeps note id/links, path case handling, UI rename
dialog and move target, tests for collisions, cross-directory moves, broken
parents, symlinks, and interrupted operations.

## Unit 3 — Backup, verify, restore

Versioned backup archive (notes, attachments, `.helio` state needed for recovery,
manifest with sizes and hashes), checksum verification, restore into a clean
location, refusal to overwrite, interrupted backup/restore tests. No cloud.

## Unit 4 — Sync safety

Label sync Experimental in the UI immediately. Write the deletion/rename design
(tombstones and path identity) before code. Add tests for divergent replicas,
interrupted import, duplicate state, and recovery. If reliable propagation needs
the documented architectural work, leave sync experimental and do not rush it.

## Unit 5 — Engineering quality

Desktop crate clippy/tests in CI without merging it into the workspace, frontend
test harness for delete/rename/undo/restore, and a UI smoke test for
open→edit→save→search. Preserve the 50k performance gate and security tests.

## Non-goals for P0

Tabs, properties, attachments preview, AI, collaboration, relay/E2EE, mobile
shells, marketplace. Those remain in `PRODUCT_ROADMAP.md` after reliability.

**Requested and deferred:** live in-app updates. It belongs to P1 because it
depends on signing/notarization and a release pipeline, and a broken updater is a
data-loss risk of its own. Design constraint when it lands: a signed manifest,
staged rollout, a manual download fallback, no silent downgrade, and no vault
content in the update check.
