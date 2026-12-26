# Review and apply local configuration

Run `spil` on the hub machine, from the hub's working directory. **Stop the
hub before editing** if you want to review the changes yourself: its file
watcher can accept a valid edit as soon as you save it. Restart it after
applying or undoing your change.

These commands use local files, even when `SPIL_HUB` is set. The defaults are
`--config-dir spil.d` and `--security-dir spil.private`. Keep the private
directory outside the repository. If you override either path, use the same
flags on every command, for example:

```sh
spil --config-dir ./desk.d --security-dir ./desk.private revision
```

## Validate and plan

For example, create `spil.d/buttons/home.yaml`:

```yaml
id: home
label: Home
actions: [home]
```

```sh
spil validate
spil plan
```

`validate` checks YAML and JSON files under `buttons/`, `pages/` and
`profiles/`, plus `contexts.yaml`, `machines.yaml` and `app-aliases.yaml`.
It checks references between objects without initializing Git, writing
files, resolving assets or contacting the network. A valid asset URL can
still need resolution.

`plan` compares the working configuration with the committed revision. It
prints JSON to stdout. Review `changes` (paths and before/after values),
`assets` and `errors`. A plan with errors exits unsuccessfully. For an
unresolved URL, follow the [asset review instructions](assets-cli.md) and
plan again. Planning does not create a commit.

## Apply a reviewed plan

Copy `base` and `token` from the **same successful plan**. Before the first
commit, `base` is `initial`. Replace the example token below:

```sh
spil apply --base initial --token 'TOKEN_FROM_PLAN' --message 'Add Home navigation button'
spil revision
```

Use a descriptive one-line message. `apply` rereads the working files and
checks the review token and base revision. If the review is stale, run
`spil plan` again and inspect the new diff.

Applying writes canonical YAML and prints the resulting Git revision.
Objects in `buttons/`, `pages/` and `profiles/` are saved as `<id>.yaml`.
Use `notes` for text you want to keep across rewrites. `revision` prints
the current revision alone, including when you have uncommitted edits.

## Undo

Check `spil revision` against the commit you intend to undo. Pass that full
revision, not its parent:

```sh
spil undo --base 'REVISION_TO_UNDO'
```

Undo requires a parent commit and a clean set of managed files. It restores
the previous configuration in a new commit and prints its revision. If the
base has moved, inspect the latest change before trying again.
