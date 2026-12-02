# Sync safety

Status: **experimental**. The UI labels it experimental. Do not describe sync as
dependable, production-ready, or lossless.

## What is implemented

- One Loro CRDT document per note, stored in `.helio/sync/<hash>.loro`.
- State-vector export, snapshot import, and merge; concurrent edits converge
  without conflict copies.
- Shared-folder transport (`state-<replica>.json`) with full snapshots and a
  128 MB peer-file cap.
- Peer paths are sanitized; hidden, internal, absolute, traversal and symlinked
  paths are refused.
- A fresh replica refuses to overwrite local content that is absent from sync
  state. The shell saves dirty editor content before syncing.
- A deleted local file is not reconciled to empty, so deleting on one device no
  longer wipes peers.
- Truncated or invalid peer state aborts the pull with an error; local files are
  left alone.

## Known failures

These are deliberate v1 limits, not silent promises:

1. **Deletion is not propagated.** A note deleted locally stays on peers. It is
   no longer recreated on the device that deleted it, but peers keep their copy
   until tombstones are implemented.
2. **Rename is not propagated.** The old CRDT path remains and the new path
   starts a new document. Peers can end up with both the old and new note.
3. **Attachments are not synced.**
4. **Full snapshots, no relay.** The transport is a folder the user shares
   (iCloud, Dropbox, git, a network drive). There is no account, queue, retry,
   authentication, relay, or end-to-end encryption.
5. **No version history or recovery UI.** Backups are the recovery mechanism.
6. **Concurrent bootstrap is refused, not merged.** Two devices that edit the
   same note before pairing will see an explicit error on the second import.

## Why not fix it in this unit

Deletion and rename need note identity and tombstones, not another merge tweak:

- **Stable note identity** independent of path (a note id in a sidecar or
  frontmatter-adjacent metadata), so a rename is an identity move, not a delete
  plus create.
- **Tombstones** with replica id and logical time, garbage-collected after all
  known peers have observed them.
- **Path mapping** so a peer can apply `old → new` without creating duplicates.
- **Deletion safety**: distinguishing a user delete from an unmounted folder,
  a failed read, a partial restore, or a file removed by an external tool.
- **Interrupted-operation recovery**: tombstones and path moves must be
  idempotent and replayable.
- **Peer identity and acknowledgement**, so a tombstone is not collected while
  an offline device still needs it.

That is an architectural unit, not a patch. It will be designed and tested
separately; until then the honest label is experimental.

## Tests that pin the current behaviour

- `deleting_a_file_locally_does_not_wipe_peers`
- `fresh_replica_refuses_to_clobber_local_content`
- `sync_ignores_paths_outside_the_vault`
- `truncated_peer_state_leaves_local_notes_intact`
- `duplicate_updates_are_idempotent`
- `corrupt_local_sync_state_is_recoverable_from_the_file`
- `a_locally_deleted_note_is_not_resurrected_by_a_pull`
- `rename_is_not_propagated_yet`

## Required design before production sync

1. Stable note IDs and a migration for existing `.loro` state.
2. Tombstones with peer acknowledgements and GC.
3. Rename/move events, not delete+create.
4. Attachment sync with content hashes and size limits.
5. Encrypted relay design with X25519/XChaCha20-Poly1305, device enrollment,
   revocation and recovery; independent review before any E2EE claim.
6. Interrupted-sync tests at every step, plus a two-device delete/rename matrix.
7. A visible sync status: last success, conflicts refused, pending changes,
   and a recovery path.
