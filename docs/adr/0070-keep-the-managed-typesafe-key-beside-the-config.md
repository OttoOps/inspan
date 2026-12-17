---
status: accepted
date: 2026-12-16
---

# Keep the managed TypeSafe key beside the config

## Context

[ADR 0068](0068-keep-the-typesafe-key-in-a-reference-and-pin-its-hosts.md)
keeps `typesafe.apiKey` a `${file:...}` or `${env:...}` reference and leaves
Settings to manage a key file of its own.
[#1216](https://github.com/OttoOps/inspan/issues/1216) asks Settings to set,
replace, test and remove that key, so the service has to decide where the file
lives, how it is written, and which keys it may touch at all.

## Considered options

1. One file, `secrets/typesafe-api-key` in the folder that holds the config
   file the service reads. Settings manages it only while `typesafe.apiKey`
   names that exact path or is unset.
2. A file in the state folder beside `store.db`.
3. The key in `store.db`.

## Decision

Chosen option 1.

- **Where.** The file sits in `secrets/` beside `config.json`, the path the
  service was started with, not the target of a symlinked config, so a config
  kept in a dotfiles repository doesn't pull the key in with it. Under the home
  folder the reference is written as `~/...`, so a shared config doesn't show
  the user's name.
- **How.** On Linux and macOS the folder is mode 0700 and the file 0600, the
  convention `githubApp.privateKeyPath` documents. On Windows inspan sets no
  ACL, as for the store, so the file gets the config folder's access. A new key
  is written to a temporary file in the same folder, synced and renamed over
  the old one, so a call reads the old key or the new one. A `secrets` folder
  that is a link is refused, so a write never lands in a folder elsewhere or
  changes its mode.
- **Which.** The service writes `apiKey` only when no reference is set, and
  changes or deletes only its own file. A reference to an environment variable
  or another file is the user's, so Settings shows its kind and refuses to
  replace or remove it.
- **Order.** Setting a key first renames a file or link at the path aside,
  never a folder, then writes the file and saves the config. When the save
  fails, the old entry goes back, unless the config names the file by then.
  Removing a key saves the config first, so a failed save leaves the key in
  use, then deletes the file. A file that can't be deleted shows in Settings,
  which offers to delete it again. Each change applies the saved `typesafe`
  section to the running config, so the next call uses the key and the host
  the file names. A lock file beside the key, held from the config read to
  the last change, makes a second inspan on the same config wait its turn.

A state-folder file, option 2, would sit apart from the config that names it,
and a backup of the config folder would miss it. Keeping the key in
`store.db`, option 3, would break ADR 0068's rule that the config holds a
reference the user can read and repoint.

## Consequences

Anyone who can read the user's config folder as that user can read the key,
the same exposure as the GitHub App's private key. Moving the config file
moves where Settings looks for its key, so after a move Settings shows an old
reference as a file it doesn't manage, until the user points it at the new
folder or removes it by hand.
