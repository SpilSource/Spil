# Install and share Git templates

Open **Templates** in HTTPS Admin. Enter
`github:SpilSource/Spil@main#templates/example` and choose **Inspect template**.
The [example](../templates/example/) toggles the simulated microphone. To
use the camera, set `toggle_key` to `camera` and `active_state` to
`mock.camera`. See [typed inputs](template-inputs.md) for all seven kinds.

Choose **Plan template**, check the commit, inputs, layout, actions and
parameters, and approve each new or changed action individually. **Apply
template** creates one Git revision. Open `/?deck=layout` and select
`tpl.example.desk`. A PC still requires its own local approval for each
new or changed shell or input command.

## Links and updates

- **Linked** is the default. `templates.yaml` records the source and input
  values. `spil.lock` records the commit and the exact namespaced upstream
  objects. The deck runs entirely from local files, including after restart.
- Use **Check update** to inspect and review a new commit. Changes to
  separate fields merge. Lists, including actions, replace as units.
  Edit labels locally or add a [profile](profile-merge.md) extending
  `tpl.example.desk`. If local and upstream edits disagree, or a deletion
  would break an override, resolve the conflict before retrying.
- **Eject** removes the subscription and pin offline. It keeps the local
  IDs, edits and placements. **Ejected** installs a new detached copy.
  Use the editor's undo to restore a previous snapshot.
- **Export profile** shows a flattened template and suggests inputs.
  Save each file under its displayed path, review the defaults, then commit
  the directory to your own Git repository. See [export](template-export.md).

## Local CLI

Run on the hub in the directory containing `spil.d` and `spil.private`.
Use `--config-dir` and `--security-dir` for non-default paths.

```sh
src=github:SpilSource/Spil@main#templates/example
spil templates inspect "$src"
# Set sha to the full commit printed by inspect.
spil templates plan "$src" --name example --commit "$sha"
# Set base and token to plan.base and plan.token from that review.
# The unmodified example has one new effect, at index zero.
spil templates apply "$src" --name example --commit "$sha" \
  --base "$base" --token "$token" --approve 0
spil templates export tpl.example.desk --name studio ./studio-template
```

For custom values pass `--inputs inputs.json` on both plan and apply, e.g.
`{"toggle_key":"camera","active_state":"mock.camera"}`. Repeat `--approve`
for each zero-based index marked `changed` in `effects`. Keep the same
source, commit, name, inputs and `--mode linked|ejected|eject` across both
commands. For `eject` use the saved source, inputs and commit. A moved
branch or stale revision requires a new plan.

## Git access

Use `github:owner/repo`, `https://host.example/group/repo.git`,
`ssh://git@host.example/group/repo.git` or `git@host.example:group/repo.git`.
Append `@branch`, `@tag` or `@` and a full SHA-1 commit ID, then optional
`#directory/subdirectory`. Without a ref the hub requests HEAD. If a
branch and tag share a name, specify a full commit.

HTTPS uses public repositories with valid certificates. SSH needs OpenSSH
on the hub and an already verified host key under the host name in
`known_hosts`. It runs non-interactively with SSH config disabled and no
forwarding. Private addresses, redirects, embedded passwords and local
repository paths are rejected. Only the fixed Git upload-pack operation
is requested. No checkout, filters, submodules or repository hooks run.

Use a small repository supporting shallow Git fetch. The limit covers
the whole tip, even with `#subpath`: 32 MiB transfer, 32,768 objects,
128 MiB expansion budget, 30 seconds for the network. The importer reads
only `template.yaml`, optional `contexts.yaml` and direct `.yaml` files
under `buttons/`, `pages/` and `profiles/`, up to 1 MiB per document,
16 MiB total. The combined lock must fit one managed document.
